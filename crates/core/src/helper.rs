//! Starting and stopping the ambient helper, which runs as a systemd user
//! service in the graphical session.
//!
//! The helper only runs while ambient mode is on. Whoever turns ambient mode
//! on starts the unit; the helper exits by itself when it's turned off.

use std::process::{Command, Stdio};

pub const UNIT: &str = "tuffglow-ambient.service";

/// Starts the helper's user service. Returns a message fit for the user if
/// that's not possible.
pub fn start() -> Result<(), String> {
    systemctl("start")
}

/// Stops the helper's user service. The helper normally exits by itself once
/// ambient mode is off; this is a backstop.
pub fn stop() -> Result<(), String> {
    systemctl("stop")
}

fn systemctl(action: &str) -> Result<(), String> {
    let output = Command::new("systemctl")
        .args(["--user", "--no-block", action, UNIT])
        .stdin(Stdio::null())
        .output()
        .map_err(|err| format!("couldn't run systemctl: {err}"))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    if stderr.contains("not found") || stderr.contains("not loaded") {
        Err(format!(
            "the ambient helper isn't installed ({UNIT} not found); reinstall TuffGlow with `sudo make install`"
        ))
    } else {
        Err(format!("couldn't {action} the ambient helper: {}", stderr.trim()))
    }
}
