//! The IPC protocol: newline-delimited JSON over a unix stream socket.
//!
//! A client writes one [`Request`] per line and reads one [`Message`] per line
//! in reply. After a [`Request::Subscribe`], the daemon instead sends a
//! [`Message::Status`] right away and another one every time the state changes,
//! until the client disconnects.

use crate::{Ambient, Brightness, Lighting, Monitor, PowerStates, Rgb, State};
use serde::{Deserialize, Serialize};
use std::io::{self, BufRead, Read};
use std::path::PathBuf;

/// Where the system daemon listens (systemd creates `/run/tuffglow`).
pub const SYSTEM_SOCKET: &str = "/run/tuffglow/tuffglow.sock";

/// Environment variable that overrides the socket path for every component.
pub const SOCKET_ENV: &str = "TUFFGLOW_SOCKET";

/// Longest line either side accepts, so a bad peer cannot exhaust memory.
pub const MAX_LINE: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "request", rename_all = "snake_case")]
pub enum Request {
    /// Reply with the current status.
    Status,
    /// Change effect, color and speed. A preview is applied to the hardware
    /// without saving it to firmware or disk (used while dragging a color).
    SetLighting {
        lighting: Lighting,
        #[serde(default)]
        preview: bool,
    },
    SetBrightness { brightness: Brightness },
    /// Turn the backlight on at the last lit brightness, or off. Leaving `on`
    /// out toggles.
    SetLights {
        #[serde(default)]
        on: Option<bool>,
    },
    SetPower { power: PowerStates },
    /// Turn ambient mode on or off. `monitor` picks the monitor to follow;
    /// leaving it out keeps the current choice. Any `set_lighting` also turns
    /// ambient mode off.
    SetAmbient {
        enabled: bool,
        #[serde(default)]
        monitor: Option<String>,
    },
    /// Turn this connection into a stream of status updates.
    Subscribe,
    /// Sent by the ambient helper to register itself, and again whenever the
    /// monitors change. The helper counts as running until this connection
    /// closes.
    AmbientHelper { monitors: Vec<Monitor> },
    /// A color from the ambient helper. Applied without saving, and only
    /// while ambient mode is on.
    AmbientColor { color: Rgb },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Message {
    Status(Status),
    Error { message: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Status {
    /// Daemon version.
    pub version: String,
    /// Laptop model as reported by DMI, e.g. "ASUS TUF Gaming A15 FA506ICB".
    pub model: String,
    /// Whether the daemon can change the power states (it needs root).
    pub power_control: bool,
    pub state: State,
    #[serde(default)]
    pub ambient: AmbientStatus,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct AmbientStatus {
    #[serde(flatten)]
    pub settings: Ambient,
    /// Monitors reported by the helper the last time it ran.
    pub monitors: Vec<Monitor>,
    /// Whether the helper is connected.
    pub helper_running: bool,
    /// The color the helper last applied, while ambient mode is on.
    pub color: Option<Rgb>,
}

/// Socket paths a client tries, most specific first.
pub fn socket_candidates() -> Vec<PathBuf> {
    if let Some(path) = std::env::var_os(SOCKET_ENV) {
        return vec![PathBuf::from(path)];
    }
    let mut paths = vec![PathBuf::from(SYSTEM_SOCKET)];
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
        paths.push(PathBuf::from(runtime).join("tuffglow.sock"));
    }
    paths
}

/// Reads one line of at most [`MAX_LINE`] bytes. Returns `None` at end of stream.
pub fn read_line(reader: &mut impl BufRead) -> io::Result<Option<String>> {
    let mut line = String::new();
    let read = reader.by_ref().take(MAX_LINE).read_line(&mut line)?;
    if read == 0 {
        return Ok(None);
    }
    if !line.ends_with('\n') {
        if read as u64 >= MAX_LINE {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "line too long"));
        }
        // The peer closed the stream mid-line.
        return Ok(None);
    }
    line.pop();
    Ok(Some(line))
}

/// Serializes a value as one protocol line, including the newline.
pub fn to_line(value: &impl Serialize) -> String {
    let mut line = serde_json::to_string(value).expect("protocol types always serialize");
    line.push('\n');
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Effect, Rgb, Speed};

    #[test]
    fn request_wire_format() {
        let request = Request::SetLighting {
            lighting: Lighting {
                effect: Effect::Breathing,
                color: Rgb::new(0, 255, 0),
                speed: Speed::Fast,
            },
            preview: false,
        };
        let line = to_line(&request);
        assert_eq!(
            line,
            "{\"request\":\"set_lighting\",\"lighting\":{\"effect\":\"breathing\",\"color\":\"#00ff00\",\"speed\":\"fast\"},\"preview\":false}\n"
        );
        assert_eq!(serde_json::from_str::<Request>(&line).unwrap(), request);
        // `preview` is optional for hand-written requests.
        let short = r#"{"request":"set_lighting","lighting":{"effect":"static","color":"red","speed":"slow"}}"#;
        assert!(matches!(
            serde_json::from_str::<Request>(short).unwrap(),
            Request::SetLighting { preview: false, .. }
        ));
    }

    #[test]
    fn reads_bounded_lines() {
        let mut input = io::Cursor::new(b"one\ntwo".to_vec());
        assert_eq!(read_line(&mut input).unwrap().as_deref(), Some("one"));
        assert_eq!(read_line(&mut input).unwrap(), None);
        let long = vec![b'x'; MAX_LINE as usize + 10];
        assert!(read_line(&mut io::Cursor::new(long)).is_err());
    }
}
