//! Daemon state: the hardware, what was last applied to it, and the clients
//! subscribed to changes.

use crate::hardware::Keyboard;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;
use tuffglow_core::protocol::{Request, Status};
use tuffglow_core::{Lighting, PowerStates, State};

/// Updates a slow subscriber may fall behind before it is dropped.
const SUBSCRIBER_BACKLOG: usize = 64;

/// What is kept on disk. Brightness is not: the hardware reports it.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    lighting: Lighting,
    power: PowerStates,
}

pub struct Daemon {
    keyboard: Keyboard,
    state_file: PathBuf,
    model: String,
    power_control: bool,
    inner: Mutex<Inner>,
}

struct Inner {
    state: State,
    subscribers: Vec<SyncSender<Status>>,
}

impl Daemon {
    /// Loads the saved state and brings the hardware in line with it. The
    /// keyboard mode cannot be read back, so on first start the defaults are
    /// applied to make what clients show match the keyboard.
    pub fn start(keyboard: Keyboard, state_file: PathBuf, model: String) -> io::Result<Daemon> {
        let power_control = keyboard.can_set_power();
        let saved = match fs::read_to_string(&state_file) {
            Ok(text) => match serde_json::from_str::<Saved>(&text) {
                Ok(saved) => Some(saved),
                Err(err) => {
                    log::warn(format!("ignoring unreadable {}: {err}", state_file.display()));
                    None
                }
            },
            Err(err) if err.kind() == io::ErrorKind::NotFound => None,
            Err(err) => return Err(err),
        };
        let first_start = saved.is_none();
        let saved = saved.unwrap_or_default();

        // On later starts the firmware already holds these settings, so they
        // are applied without saving them again.
        keyboard.set_lighting(&saved.lighting, first_start)?;
        if first_start && power_control {
            keyboard.set_power(&saved.power, true)?;
        }
        if !power_control {
            log::warn("not running as root: power states can't be changed");
        }

        let state = State {
            lighting: saved.lighting,
            power: saved.power,
            brightness: keyboard.brightness()?,
        };
        let daemon = Daemon {
            keyboard,
            state_file,
            model,
            power_control,
            inner: Mutex::new(Inner {
                state,
                subscribers: Vec::new(),
            }),
        };
        if first_start {
            daemon.save(&state)?;
        }
        Ok(daemon)
    }

    pub fn handle(&self, request: Request) -> io::Result<Status> {
        let mut inner = self.lock();
        let mut state = inner.state;
        match request {
            Request::Status | Request::Subscribe => return Ok(self.status_of(state)),
            Request::SetLighting { lighting, preview } => {
                self.keyboard.set_lighting(&lighting, !preview)?;
                state.lighting = lighting;
                if !preview {
                    self.save(&state)?;
                }
            }
            Request::SetBrightness { brightness } => {
                self.keyboard.set_brightness(brightness)?;
                state.brightness = brightness;
            }
            Request::SetPower { power } => {
                if !self.power_control {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "changing power states needs tuffglowd to run as root",
                    ));
                }
                self.keyboard.set_power(&power, true)?;
                state.power = power;
                self.save(&state)?;
            }
        }
        Ok(self.update(&mut inner, state))
    }

    /// Registers a subscriber. Its first update is the current status.
    pub fn subscribe(&self) -> Receiver<Status> {
        let (sender, receiver) = mpsc::sync_channel(SUBSCRIBER_BACKLOG);
        let mut inner = self.lock();
        let _ = sender.try_send(self.status_of(inner.state));
        inner.subscribers.push(sender);
        receiver
    }

    /// Follows brightness changes made outside the daemon, such as the Fn keys.
    pub fn watch_brightness(&self) -> ! {
        let mut watcher = self.keyboard.brightness_watcher();
        loop {
            watcher.wait(Duration::from_secs(1));
            let brightness = match self.keyboard.brightness() {
                Ok(brightness) => brightness,
                Err(err) => {
                    log::warn(format!("reading brightness: {err}"));
                    std::thread::sleep(Duration::from_secs(5));
                    continue;
                }
            };
            let mut inner = self.lock();
            if inner.state.brightness != brightness {
                let state = State {
                    brightness,
                    ..inner.state
                };
                self.update(&mut inner, state);
            }
        }
    }

    fn update(&self, inner: &mut Inner, state: State) -> Status {
        let changed = inner.state != state;
        inner.state = state;
        let status = self.status_of(state);
        if changed {
            inner
                .subscribers
                .retain(|sender| match sender.try_send(status.clone()) {
                    Ok(()) => true,
                    Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => false,
                });
        }
        status
    }

    fn save(&self, state: &State) -> io::Result<()> {
        let saved = Saved {
            lighting: state.lighting,
            power: state.power,
        };
        if let Some(dir) = self.state_file.parent() {
            fs::create_dir_all(dir)?;
        }
        let temp = self.state_file.with_extension("json.tmp");
        fs::write(&temp, serde_json::to_string_pretty(&saved)? + "\n")?;
        fs::rename(&temp, &self.state_file)
    }

    fn status_of(&self, state: State) -> Status {
        Status {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            model: self.model.clone(),
            power_control: self.power_control,
            state,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        // A panic while holding the lock leaves the state consistent: every
        // write replaces it whole.
        self.inner.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

pub mod log {
    pub fn info(message: impl std::fmt::Display) {
        eprintln!("{message}");
    }

    pub fn warn(message: impl std::fmt::Display) {
        eprintln!("warning: {message}");
    }
}

