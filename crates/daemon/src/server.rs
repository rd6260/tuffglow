//! The unix socket server: one thread per connection.

use crate::daemon::{ConnectionId, Daemon, log};
use std::fs;
use std::io::{self, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::Arc;
use tuffglow_core::protocol::{self, Message, Request};

/// Binds the socket, replacing a stale one left by a previous run.
pub fn bind(path: &Path, mode: u32) -> io::Result<UnixListener> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    if path.exists() {
        if UnixStream::connect(path).is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                format!("another tuffglowd is already listening on {}", path.display()),
            ));
        }
        fs::remove_file(path)?;
    }
    let listener = UnixListener::bind(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    Ok(listener)
}

pub fn serve(listener: UnixListener, daemon: Arc<Daemon>) -> io::Result<()> {
    let mut next_id: ConnectionId = 0;
    for stream in listener.incoming() {
        let stream = match stream {
            Ok(stream) => stream,
            Err(err) => {
                log::warn(format!("accepting a connection: {err}"));
                continue;
            }
        };
        let daemon = daemon.clone();
        next_id += 1;
        let id = next_id;
        std::thread::spawn(move || {
            let result = handle(id, stream, &daemon);
            daemon.disconnected(id);
            if let Err(err) = result {
                // Clients going away mid-write are routine.
                if !matches!(
                    err.kind(),
                    io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset
                ) {
                    log::warn(format!("client connection: {err}"));
                }
            }
        });
    }
    Ok(())
}

fn handle(id: ConnectionId, stream: UnixStream, daemon: &Daemon) -> io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut writer = stream;
    while let Some(line) = protocol::read_line(&mut reader)? {
        if line.trim().is_empty() {
            continue;
        }
        let request = match serde_json::from_str::<Request>(&line) {
            Ok(request) => request,
            Err(err) => {
                send(&mut writer, &Message::Error {
                    message: format!("invalid request: {err}"),
                })?;
                continue;
            }
        };
        if request == Request::Subscribe {
            for status in daemon.subscribe() {
                send(&mut writer, &Message::Status(status))?;
            }
            return Ok(());
        }
        let reply = match daemon.handle(id, request) {
            Ok(status) => Message::Status(status),
            Err(err) => Message::Error {
                message: err.to_string(),
            },
        };
        send(&mut writer, &reply)?;
    }
    Ok(())
}

fn send(writer: &mut UnixStream, message: &Message) -> io::Result<()> {
    writer.write_all(protocol::to_line(message).as_bytes())
}
