//! tuffglow-ambient: while ambient mode is on, keeps the keyboard in the most
//! prominent color of a monitor. Runs as a systemd user service in the
//! graphical session, started when ambient mode is turned on; exits by itself
//! when it's turned off. While the backlight is off it stops capturing and
//! waits.

mod analysis;
mod capture;

use analysis::Glide;
use capture::Screen;
use std::process::ExitCode;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tuffglow_core::client::{Client, ClientError};
use tuffglow_core::protocol::{Request, Status};
use tuffglow_core::{Ambient, Brightness, Rgb};

/// Keyboard updates per second while gliding between colors.
const FRAME_RATE: u32 = 30;
/// Screen captures per second.
const CAPTURE_RATE: u32 = 10;
/// Wait after a failed capture, e.g. while the monitor is asleep.
const CAPTURE_RETRY: Duration = Duration::from_secs(1);
/// How often a paused helper checks for monitor changes.
const PAUSED_WAKE: Duration = Duration::from_secs(1);
/// Grid of pixels sampled from each capture.
const SAMPLE_COLUMNS: u32 = 96;
const SAMPLE_ROWS: u32 = 54;

fn main() -> ExitCode {
    if std::env::args().nth(1).is_some_and(|arg| arg == "--version" || arg == "-V") {
        println!("tuffglow-ambient {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("tuffglow-ambient: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let mut daemon = Client::connect().map_err(|err| err.to_string())?;
    let status = daemon.status().map_err(|err| err.to_string())?;
    if !status.ambient.settings.enabled {
        eprintln!("ambient mode is off; nothing to do");
        return Ok(());
    }

    let mut screen = Screen::connect()?;
    let mut monitors = screen.monitors();
    if monitors.is_empty() {
        return Err("the compositor reports no monitors".to_owned());
    }
    daemon
        .request(&Request::AmbientHelper {
            monitors: monitors.clone(),
        })
        .map_err(|err| err.to_string())?;

    let mut lit = status.state.brightness != Brightness::Off;
    if !lit {
        eprintln!("the backlight is off; paused");
    }
    let updates = follow(status.ambient.settings.clone(), lit)?;
    let mut settings = status.ambient.settings;
    let mut following = String::new();
    let mut glide = Glide::new();
    let mut target: Option<Rgb> = None;
    let frame = Duration::from_secs(1) / FRAME_RATE;
    let capture_every = Duration::from_secs(1) / CAPTURE_RATE;
    let mut next_capture = Instant::now();
    let mut failing = false;

    loop {
        let started = Instant::now();

        // Changes made elsewhere: another monitor, ambient turned off, or the
        // backlight switched off or on. While paused, this is where the
        // helper waits.
        let pending: Vec<Update> = if lit {
            updates.try_iter().collect()
        } else {
            match updates.recv_timeout(PAUSED_WAKE) {
                Ok(update) => std::iter::once(update).chain(updates.try_iter()).collect(),
                Err(mpsc::RecvTimeoutError::Timeout) => Vec::new(),
                Err(mpsc::RecvTimeoutError::Disconnected) => vec![Update::Gone],
            }
        };
        for update in pending {
            match update {
                Update::Settings(ambient) if ambient.enabled => settings = ambient,
                Update::Settings(_) => {
                    eprintln!("ambient mode turned off; exiting");
                    return Ok(());
                }
                Update::Lit(now) if now != lit => {
                    lit = now;
                    if lit {
                        eprintln!("the backlight is on; resuming");
                        // Capture right away and jump to the screen's color
                        // instead of gliding from the one shown before.
                        glide = Glide::new();
                        target = None;
                        next_capture = Instant::now();
                    } else {
                        eprintln!("the backlight is off; paused");
                    }
                }
                Update::Lit(_) => {}
                Update::Gone => return Err("the daemon went away".to_owned()),
            }
        }

        // Still dispatched while paused, so monitor changes are kept up with.
        screen.poll()?;
        if screen.take_monitors_changed() {
            monitors = screen.monitors();
            daemon
                .request(&Request::AmbientHelper {
                    monitors: monitors.clone(),
                })
                .map_err(|err| err.to_string())?;
        }

        if !lit {
            continue;
        }

        if Instant::now() >= next_capture {
            let monitor = settings
                .resolve(&monitors)
                .map(|monitor| monitor.name.clone())
                .ok_or("no monitor to follow")?;
            if monitor != following {
                eprintln!("following {monitor}");
                following = monitor.clone();
            }
            match screen.capture(&monitor) {
                Ok(frame) => {
                    target = Some(analysis::prominent(frame.samples(SAMPLE_COLUMNS, SAMPLE_ROWS)));
                    if failing {
                        eprintln!("capturing {monitor} again");
                        failing = false;
                    }
                    next_capture = Instant::now() + capture_every;
                }
                Err(err) => {
                    if !failing {
                        eprintln!("capturing {monitor}: {err}; retrying");
                        failing = true;
                    }
                    next_capture = Instant::now() + CAPTURE_RETRY;
                }
            }
        }

        if let Some(color) = target.and_then(|target| glide.step(target)) {
            match daemon.request(&Request::AmbientColor { color }) {
                Ok(_) => {}
                // Turned off between the last update and now.
                Err(ClientError::Daemon(message)) if message.contains("ambient mode is off") => {
                    eprintln!("ambient mode turned off; exiting");
                    return Ok(());
                }
                // Switched off just now; the update pausing the helper follows.
                Err(ClientError::Daemon(message)) if message.contains("backlight is off") => {}
                Err(err) => return Err(err.to_string()),
            }
        }

        if let Some(rest) = frame.checked_sub(started.elapsed()) {
            std::thread::sleep(rest);
        }
    }
}

/// What changed in the daemon's status that the helper cares about.
enum Update {
    Settings(Ambient),
    /// Whether the backlight is on.
    Lit(bool),
    Gone,
}

/// Follows the daemon's status on a separate connection, reporting changes
/// to the ambient settings and the backlight being switched off or on (by
/// the app, the CLI or the Fn keys).
fn follow(settings: Ambient, lit: bool) -> Result<mpsc::Receiver<Update>, String> {
    let subscription = Client::connect()
        .and_then(Client::subscribe)
        .map_err(|err| err.to_string())?;
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let (mut settings, mut lit) = (settings, lit);
        for status in subscription {
            let Ok(Status { ambient, state, .. }) = status else {
                break;
            };
            let mut updates = Vec::new();
            if ambient.settings != settings {
                settings = ambient.settings.clone();
                updates.push(Update::Settings(ambient.settings));
            }
            let now_lit = state.brightness != Brightness::Off;
            if now_lit != lit {
                lit = now_lit;
                updates.push(Update::Lit(lit));
            }
            for update in updates {
                if sender.send(update).is_err() {
                    return;
                }
            }
        }
        let _ = sender.send(Update::Gone);
    });
    Ok(receiver)
}
