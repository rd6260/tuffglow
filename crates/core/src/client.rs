//! A blocking client for the daemon socket.

use crate::protocol::{self, Message, Request, Status};
use crate::{Brightness, Lighting, PowerStates};
use std::fmt;
use std::io::{self, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub enum ClientError {
    /// No daemon listens on any of the candidate sockets.
    NotRunning(Vec<PathBuf>),
    /// A socket exists but this user may not connect to it.
    PermissionDenied(PathBuf),
    Io(io::Error),
    /// The daemon sent something that is not a protocol message.
    Protocol(String),
    /// The daemon refused the request.
    Daemon(String),
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ClientError::NotRunning(paths) => {
                let paths: Vec<_> = paths.iter().map(|p| p.display().to_string()).collect();
                write!(
                    f,
                    "the tuffglow daemon is not running (looked for {}); start it with `systemctl enable --now tuffglowd`",
                    paths.join(", ")
                )
            }
            ClientError::PermissionDenied(path) => {
                write!(f, "permission denied connecting to {}", path.display())
            }
            ClientError::Io(err) => write!(f, "connection to the daemon failed: {err}"),
            ClientError::Protocol(msg) => write!(f, "unexpected reply from the daemon: {msg}"),
            ClientError::Daemon(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for ClientError {}

impl From<io::Error> for ClientError {
    fn from(err: io::Error) -> Self {
        ClientError::Io(err)
    }
}

pub struct Client {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
}

impl Client {
    /// Connects to the first socket in [`protocol::socket_candidates`] that answers.
    pub fn connect() -> Result<Client, ClientError> {
        let candidates = protocol::socket_candidates();
        for path in &candidates {
            match Client::connect_to(path) {
                Ok(client) => return Ok(client),
                Err(ClientError::Io(err))
                    if matches!(
                        err.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                    ) => {}
                Err(err) => return Err(err),
            }
        }
        Err(ClientError::NotRunning(candidates))
    }

    pub fn connect_to(path: &Path) -> Result<Client, ClientError> {
        let stream = UnixStream::connect(path).map_err(|err| match err.kind() {
            io::ErrorKind::PermissionDenied => ClientError::PermissionDenied(path.to_owned()),
            _ => ClientError::Io(err),
        })?;
        Ok(Client {
            reader: BufReader::new(stream.try_clone()?),
            writer: stream,
        })
    }

    /// Sends a request and waits for its reply.
    pub fn request(&mut self, request: &Request) -> Result<Status, ClientError> {
        self.writer
            .write_all(protocol::to_line(request).as_bytes())?;
        self.next_status()
    }

    pub fn status(&mut self) -> Result<Status, ClientError> {
        self.request(&Request::Status)
    }

    pub fn set_lighting(&mut self, lighting: Lighting, preview: bool) -> Result<Status, ClientError> {
        self.request(&Request::SetLighting { lighting, preview })
    }

    pub fn set_brightness(&mut self, brightness: Brightness) -> Result<Status, ClientError> {
        self.request(&Request::SetBrightness { brightness })
    }

    /// Turns the backlight on (back to its last lit brightness) or off;
    /// `None` toggles.
    pub fn set_lights(&mut self, on: Option<bool>) -> Result<Status, ClientError> {
        self.request(&Request::SetLights { on })
    }

    pub fn set_power(&mut self, power: PowerStates) -> Result<Status, ClientError> {
        self.request(&Request::SetPower { power })
    }

    pub fn set_ambient(&mut self, enabled: bool, monitor: Option<String>) -> Result<Status, ClientError> {
        self.request(&Request::SetAmbient { enabled, monitor })
    }

    /// Turns the connection into a stream of status updates. The first item is
    /// the current status.
    pub fn subscribe(mut self) -> Result<Subscription, ClientError> {
        self.writer
            .write_all(protocol::to_line(&Request::Subscribe).as_bytes())?;
        Ok(Subscription { client: self })
    }

    fn next_status(&mut self) -> Result<Status, ClientError> {
        let line = protocol::read_line(&mut self.reader)?.ok_or_else(|| {
            ClientError::Io(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the daemon closed the connection",
            ))
        })?;
        match serde_json::from_str::<Message>(&line) {
            Ok(Message::Status(status)) => Ok(status),
            Ok(Message::Error { message }) => Err(ClientError::Daemon(message)),
            Err(err) => Err(ClientError::Protocol(err.to_string())),
        }
    }
}

/// Status updates from a subscribed connection. Ends when the daemon goes away.
pub struct Subscription {
    client: Client,
}

impl Iterator for Subscription {
    type Item = Result<Status, ClientError>;

    fn next(&mut self) -> Option<Self::Item> {
        match self.client.next_status() {
            Err(ClientError::Io(err)) if err.kind() == io::ErrorKind::UnexpectedEof => None,
            other => Some(other),
        }
    }
}
