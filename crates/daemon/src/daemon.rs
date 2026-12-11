//! Daemon state: the hardware, what was last applied to it, ambient mode, and
//! the clients subscribed to changes.

use crate::hardware::Keyboard;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;
use tuffglow_core::protocol::{AmbientStatus, Request, Status};
use tuffglow_core::{Ambient, Brightness, Effect, Lighting, PowerStates, Speed, State};

/// Updates a slow subscriber may fall behind before it is dropped.
const SUBSCRIBER_BACKLOG: usize = 64;

/// Identifies a client connection, so the daemon knows which one is the
/// ambient helper.
pub type ConnectionId = u64;

/// What is kept on disk. The current brightness is not: the hardware reports
/// it. Only the last lit level is, so turning the lights on can restore it.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    lighting: Lighting,
    power: PowerStates,
    #[serde(default)]
    ambient: Ambient,
    #[serde(default = "lit_default")]
    last_lit: Brightness,
}

fn lit_default() -> Brightness {
    Brightness::High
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
    /// The last brightness above Off, restored when the lights come back on.
    last_lit: Brightness,
    ambient: AmbientStatus,
    /// The connection of the running ambient helper.
    helper: Option<ConnectionId>,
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
        // are applied without saving them again. In ambient mode the helper
        // takes over once it connects.
        keyboard.set_lighting(&saved.lighting, first_start)?;
        if first_start && power_control {
            keyboard.set_power(&saved.power, true)?;
        }
        if !power_control {
            log::warn("not running as root: power states can't be changed");
        }

        let daemon = Daemon {
            keyboard,
            state_file,
            model,
            power_control,
            inner: Mutex::new(Inner {
                state: State {
                    lighting: saved.lighting,
                    power: saved.power,
                    brightness: Default::default(),
                },
                last_lit: saved.last_lit,
                ambient: AmbientStatus {
                    settings: saved.ambient,
                    ..AmbientStatus::default()
                },
                helper: None,
                subscribers: Vec::new(),
            }),
        };
        let brightness = daemon.keyboard.brightness()?;
        let mut inner = daemon.lock();
        inner.state.brightness = brightness;
        let remembered = remember_lit(&mut inner);
        if first_start || remembered {
            daemon.save(&inner)?;
        }
        drop(inner);
        Ok(daemon)
    }

    pub fn handle(&self, connection: ConnectionId, request: Request) -> io::Result<Status> {
        self.change(|inner| match request {
            Request::Status | Request::Subscribe => Ok(()),
            Request::SetLighting { lighting, preview } => {
                self.keyboard.set_lighting(&lighting, !preview)?;
                inner.state.lighting = lighting;
                // Choosing a lighting setting ends ambient mode.
                let was_ambient = inner.ambient.settings.enabled;
                inner.ambient.settings.enabled = false;
                inner.ambient.color = None;
                if !preview || was_ambient {
                    self.save(inner)?;
                }
                Ok(())
            }
            Request::SetBrightness { brightness } => {
                self.keyboard.set_brightness(brightness)?;
                inner.state.brightness = brightness;
                if remember_lit(inner) {
                    self.save(inner)?;
                }
                Ok(())
            }
            Request::SetLights { on } => {
                let lit = inner.state.brightness != Brightness::Off;
                let target = if on.unwrap_or(!lit) { inner.last_lit } else { Brightness::Off };
                self.keyboard.set_brightness(target)?;
                inner.state.brightness = target;
                Ok(())
            }
            Request::SetPower { power } => {
                if !self.power_control {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "changing power states needs tuffglowd to run as root",
                    ));
                }
                self.keyboard.set_power(&power, true)?;
                inner.state.power = power;
                self.save(inner)
            }
            Request::SetAmbient { enabled, monitor } => {
                let was_enabled = inner.ambient.settings.enabled;
                if was_enabled && !enabled {
                    // Back to the lighting the firmware has saved.
                    self.keyboard.set_lighting(&inner.state.lighting, false)?;
                    inner.ambient.color = None;
                }
                inner.ambient.settings.enabled = enabled;
                if monitor.is_some() {
                    inner.ambient.settings.monitor = monitor;
                }
                self.save(inner)
            }
            Request::AmbientHelper { monitors } => {
                if inner.helper.is_some_and(|helper| helper != connection) {
                    log::warn("a second ambient helper connected; it replaces the first");
                }
                inner.helper = Some(connection);
                inner.ambient.helper_running = true;
                inner.ambient.monitors = monitors;
                Ok(())
            }
            Request::AmbientColor { color } => {
                if inner.helper != Some(connection) {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "only the ambient helper sends ambient colors",
                    ));
                }
                if !inner.ambient.settings.enabled {
                    return Err(io::Error::other("ambient mode is off"));
                }
                if inner.state.brightness == Brightness::Off {
                    // The helper pauses itself; this catches a color sent
                    // just as the lights went off.
                    return Err(io::Error::other("the keyboard backlight is off"));
                }
                let lighting = Lighting {
                    effect: Effect::Static,
                    color,
                    speed: Speed::Medium,
                };
                // Never saved: this changes many times a second.
                self.keyboard.set_lighting(&lighting, false)?;
                inner.ambient.color = Some(color);
                Ok(())
            }
        })
    }

    /// Forgets a connection that closed.
    pub fn disconnected(&self, connection: ConnectionId) {
        let _ = self.change(|inner| {
            if inner.helper == Some(connection) {
                inner.helper = None;
                inner.ambient.helper_running = false;
                inner.ambient.color = None;
            }
            Ok(())
        });
    }

    /// Registers a subscriber. Its first update is the current status.
    pub fn subscribe(&self) -> Receiver<Status> {
        let (sender, receiver) = mpsc::sync_channel(SUBSCRIBER_BACKLOG);
        let mut inner = self.lock();
        let _ = sender.try_send(self.status_of(&inner));
        inner.subscribers.push(sender);
        receiver
    }

    /// Follows brightness changes made outside the daemon, such as the Fn keys.
    pub fn watch_brightness(&self) -> ! {
        let mut watcher = self.keyboard.brightness_watcher();
        loop {
            watcher.wait(Duration::from_secs(1));
            match self.keyboard.brightness() {
                Ok(brightness) => {
                    let _ = self.change(|inner| {
                        inner.state.brightness = brightness;
                        if remember_lit(inner) {
                            self.save(inner)?;
                        }
                        Ok(())
                    });
                }
                Err(err) => {
                    log::warn(format!("reading brightness: {err}"));
                    std::thread::sleep(Duration::from_secs(5));
                }
            }
        }
    }

    /// Runs `apply` on the state and tells subscribers if the status changed.
    fn change(&self, apply: impl FnOnce(&mut Inner) -> io::Result<()>) -> io::Result<Status> {
        let mut inner = self.lock();
        let before = self.status_of(&inner);
        apply(&mut inner)?;
        let after = self.status_of(&inner);
        if after != before {
            inner
                .subscribers
                .retain(|sender| sender.try_send(after.clone()).is_ok());
        }
        Ok(after)
    }

    fn save(&self, inner: &Inner) -> io::Result<()> {
        let saved = Saved {
            lighting: inner.state.lighting,
            power: inner.state.power,
            ambient: inner.ambient.settings.clone(),
            last_lit: inner.last_lit,
        };
        if let Some(dir) = self.state_file.parent() {
            fs::create_dir_all(dir)?;
        }
        let temp = self.state_file.with_extension("json.tmp");
        fs::write(&temp, serde_json::to_string_pretty(&saved)? + "\n")?;
        fs::rename(&temp, &self.state_file)
    }

    fn status_of(&self, inner: &Inner) -> Status {
        Status {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            model: self.model.clone(),
            power_control: self.power_control,
            state: inner.state,
            ambient: inner.ambient.clone(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        // A panic while holding the lock leaves the state consistent: every
        // change is applied after the hardware accepted it.
        self.inner.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Notes the current brightness as the one to restore, if it is lit. Returns
/// whether that changed what is remembered.
fn remember_lit(inner: &mut Inner) -> bool {
    let brightness = inner.state.brightness;
    let changed = brightness != Brightness::Off && brightness != inner.last_lit;
    if changed {
        inner.last_lit = brightness;
    }
    changed
}

pub mod log {
    pub fn info(message: impl std::fmt::Display) {
        eprintln!("{message}");
    }

    pub fn warn(message: impl std::fmt::Display) {
        eprintln!("warning: {message}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tuffglow_core::{Monitor, Rgb};

    struct Fixture {
        dir: PathBuf,
        daemon: Daemon,
    }

    impl Fixture {
        fn new(name: &str) -> Fixture {
            let dir = std::env::temp_dir().join(format!("tuffglowd-test-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join("led")).unwrap();
            for file in ["kbd_rgb_mode", "kbd_rgb_state"] {
                fs::write(dir.join("led").join(file), "").unwrap();
            }
            fs::write(dir.join("led/brightness"), "2\n").unwrap();
            let keyboard = Keyboard::open(&dir.join("led")).unwrap();
            let daemon = Daemon::start(keyboard, dir.join("state.json"), "Test".into()).unwrap();
            Fixture { dir, daemon }
        }

        fn mode(&self) -> String {
            fs::read_to_string(self.dir.join("led/kbd_rgb_mode")).unwrap()
        }

        fn saved(&self) -> Saved {
            serde_json::from_str(&fs::read_to_string(self.dir.join("state.json")).unwrap()).unwrap()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    const HELPER: ConnectionId = 7;
    const OTHER: ConnectionId = 8;

    fn monitors() -> Vec<Monitor> {
        vec![
            Monitor { name: "eDP-1".into(), model: String::new() },
            Monitor { name: "HDMI-A-1".into(), model: "LG".into() },
        ]
    }

    #[test]
    fn ambient_colors_need_the_helper_and_ambient_mode() {
        let f = Fixture::new("colors");
        let color = Request::AmbientColor { color: Rgb::new(1, 2, 3) };

        f.daemon.handle(HELPER, Request::AmbientHelper { monitors: monitors() }).unwrap();
        assert!(f.daemon.handle(HELPER, color.clone()).is_err(), "ambient mode is off");

        let status = f
            .daemon
            .handle(OTHER, Request::SetAmbient { enabled: true, monitor: Some("HDMI-A-1".into()) })
            .unwrap();
        assert!(status.ambient.helper_running);
        assert_eq!(status.ambient.monitors, monitors());
        assert!(f.daemon.handle(OTHER, color.clone()).is_err(), "not the helper");

        let status = f.daemon.handle(HELPER, color).unwrap();
        assert_eq!(status.ambient.color, Some(Rgb::new(1, 2, 3)));
        assert_eq!(f.mode(), "0 0 1 2 3 1", "applied without saving");
        assert!(f.saved().ambient.enabled);
        assert_eq!(f.saved().ambient.monitor.as_deref(), Some("HDMI-A-1"));
    }

    #[test]
    fn no_ambient_colors_while_the_lights_are_off() {
        let f = Fixture::new("dark");
        f.daemon.handle(HELPER, Request::AmbientHelper { monitors: monitors() }).unwrap();
        f.daemon.handle(OTHER, Request::SetAmbient { enabled: true, monitor: None }).unwrap();
        f.daemon.handle(OTHER, Request::SetBrightness { brightness: Brightness::Off }).unwrap();
        let before = f.mode();
        let refused = f.daemon.handle(HELPER, Request::AmbientColor { color: Rgb::new(9, 9, 9) });
        assert!(refused.unwrap_err().to_string().contains("backlight is off"));
        assert_eq!(f.mode(), before, "nothing written");

        f.daemon.handle(OTHER, Request::SetBrightness { brightness: Brightness::Low }).unwrap();
        f.daemon.handle(HELPER, Request::AmbientColor { color: Rgb::new(9, 9, 9) }).unwrap();
        assert_eq!(f.mode(), "0 0 9 9 9 1");
    }

    #[test]
    fn leaving_ambient_mode_restores_the_lighting() {
        let f = Fixture::new("restore");
        let red = Lighting::default();
        f.daemon.handle(HELPER, Request::AmbientHelper { monitors: monitors() }).unwrap();
        f.daemon.handle(OTHER, Request::SetAmbient { enabled: true, monitor: None }).unwrap();
        f.daemon.handle(HELPER, Request::AmbientColor { color: Rgb::new(0, 0, 255) }).unwrap();

        let status = f.daemon.handle(OTHER, Request::SetAmbient { enabled: false, monitor: None }).unwrap();
        assert_eq!(f.mode(), "0 0 255 0 0 1", "saved lighting reapplied");
        assert_eq!(status.ambient.color, None);
        assert_eq!(status.state.lighting, red);
        assert!(!f.saved().ambient.enabled);
    }

    #[test]
    fn choosing_lighting_ends_ambient_mode() {
        let f = Fixture::new("lighting");
        f.daemon.handle(OTHER, Request::SetAmbient { enabled: true, monitor: None }).unwrap();
        let lighting = Lighting { effect: Effect::Breathing, ..Lighting::default() };
        let status = f.daemon.handle(OTHER, Request::SetLighting { lighting, preview: false }).unwrap();
        assert!(!status.ambient.settings.enabled);
        assert!(!f.saved().ambient.enabled);
    }

    #[test]
    fn toggling_restores_the_last_lit_brightness() {
        let f = Fixture::new("toggle");
        let toggle = Request::SetLights { on: None };
        // The fixture starts at Medium.
        assert_eq!(f.daemon.handle(OTHER, toggle.clone()).unwrap().state.brightness, Brightness::Off);
        assert_eq!(f.daemon.handle(OTHER, toggle.clone()).unwrap().state.brightness, Brightness::Medium);

        f.daemon.handle(OTHER, Request::SetBrightness { brightness: Brightness::Low }).unwrap();
        f.daemon.handle(OTHER, toggle.clone()).unwrap();
        assert_eq!(f.saved().last_lit, Brightness::Low, "kept on disk");
        let status = f.daemon.handle(OTHER, Request::SetLights { on: Some(true) }).unwrap();
        assert_eq!(status.state.brightness, Brightness::Low);
        let status = f.daemon.handle(OTHER, Request::SetLights { on: Some(true) }).unwrap();
        assert_eq!(status.state.brightness, Brightness::Low, "on while lit changes nothing");
    }

    #[test]
    fn helper_disconnecting_is_noticed() {
        let f = Fixture::new("disconnect");
        let updates = f.daemon.subscribe();
        f.daemon.handle(HELPER, Request::AmbientHelper { monitors: monitors() }).unwrap();
        f.daemon.disconnected(OTHER);
        f.daemon.disconnected(HELPER);
        let statuses: Vec<Status> = updates.try_iter().collect();
        assert_eq!(statuses.len(), 3, "initial, helper connected, helper gone");
        assert!(statuses[1].ambient.helper_running);
        assert!(!statuses[2].ambient.helper_running);
        // The last known monitors stay, so clients can offer the choice.
        assert_eq!(statuses[2].ambient.monitors, monitors());
    }
}
