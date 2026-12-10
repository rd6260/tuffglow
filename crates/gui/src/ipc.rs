//! Talks to the daemon from background threads.
//!
//! One connection subscribes to status updates; another sends commands one at
//! a time. Commands queued while one is in flight are coalesced, so dragging
//! across the color picker never builds a backlog in front of the firmware.

use std::sync::mpsc;
use std::time::Duration;
use tuffglow_core::client::{Client, ClientError};
use tuffglow_core::protocol::{Request, Status};

const RETRY: Duration = Duration::from_millis(1500);

#[derive(Debug)]
pub enum Event {
    Status(Status),
    Disconnected(String),
    Error(String),
}

#[derive(Clone)]
pub struct Commands {
    sender: mpsc::Sender<Request>,
}

impl Commands {
    pub fn new(sender: mpsc::Sender<Request>) -> Commands {
        Commands { sender }
    }

    pub fn send(&self, request: Request) {
        let _ = self.sender.send(request);
    }
}

/// Starts the background threads. Events arrive on the returned receiver.
pub fn start() -> (Commands, async_channel::Receiver<Event>) {
    let (events, receiver) = async_channel::unbounded();

    let subscription_events = events.clone();
    std::thread::Builder::new()
        .name("tuffglow-subscribe".into())
        .spawn(move || subscribe_forever(subscription_events))
        .expect("spawning a thread");

    let (sender, commands) = mpsc::channel();
    std::thread::Builder::new()
        .name("tuffglow-commands".into())
        .spawn(move || run_commands(commands, events))
        .expect("spawning a thread");

    (Commands::new(sender), receiver)
}

fn subscribe_forever(events: async_channel::Sender<Event>) {
    loop {
        let error = match Client::connect().and_then(Client::subscribe) {
            Ok(subscription) => {
                let mut error = "the daemon stopped".to_owned();
                for status in subscription {
                    match status {
                        Ok(status) => {
                            if events.send_blocking(Event::Status(status)).is_err() {
                                return;
                            }
                        }
                        Err(err) => {
                            error = err.to_string();
                            break;
                        }
                    }
                }
                error
            }
            Err(err) => describe(&err),
        };
        if events.send_blocking(Event::Disconnected(error)).is_err() {
            return;
        }
        std::thread::sleep(RETRY);
    }
}

fn run_commands(commands: mpsc::Receiver<Request>, events: async_channel::Sender<Event>) {
    let mut client: Option<Client> = None;
    while let Ok(first) = commands.recv() {
        let mut batch = vec![first];
        batch.extend(commands.try_iter());
        for request in coalesce(batch) {
            let result = match &mut client {
                Some(connected) => connected.request(&request),
                None => Client::connect().and_then(|mut connected| {
                    let result = connected.request(&request);
                    client = Some(connected);
                    result
                }),
            };
            if let Err(err) = result {
                if matches!(err, ClientError::Io(_) | ClientError::Protocol(_)) {
                    client = None;
                }
                let message = match err {
                    ClientError::Daemon(message) => message,
                    other => describe(&other),
                };
                if events.send_blocking(Event::Error(message)).is_err() {
                    return;
                }
            }
        }
    }
}

/// Collapses runs of lighting changes into the last one. If any change in the
/// run was a commit, the result is committed too.
fn coalesce(batch: Vec<Request>) -> Vec<Request> {
    let mut out: Vec<Request> = Vec::with_capacity(batch.len());
    for request in batch {
        if let (
            Some(Request::SetLighting {
                preview: previous_preview,
                ..
            }),
            Request::SetLighting { lighting, preview },
        ) = (out.last(), &request)
        {
            let merged = Request::SetLighting {
                lighting: *lighting,
                preview: *previous_preview && *preview,
            };
            *out.last_mut().expect("checked above") = merged;
            continue;
        }
        out.push(request);
    }
    out
}

/// A short explanation of why the daemon can't be reached.
fn describe(err: &ClientError) -> String {
    match err {
        ClientError::NotRunning(_) => NOT_RUNNING.to_owned(),
        other => other.to_string(),
    }
}

pub const NOT_RUNNING: &str = "tuffglowd isn't running";

#[cfg(test)]
mod tests {
    use super::*;
    use tuffglow_core::{Brightness, Effect, Lighting, Rgb, Speed};

    fn lighting(r: u8) -> Lighting {
        Lighting {
            effect: Effect::Static,
            color: Rgb::new(r, 0, 0),
            speed: Speed::Medium,
        }
    }

    #[test]
    fn coalesces_lighting_runs() {
        let batch = vec![
            Request::SetLighting { lighting: lighting(1), preview: true },
            Request::SetLighting { lighting: lighting(2), preview: false },
            Request::SetLighting { lighting: lighting(3), preview: true },
            Request::SetBrightness { brightness: Brightness::Low },
            Request::SetLighting { lighting: lighting(4), preview: true },
            Request::SetLighting { lighting: lighting(5), preview: true },
        ];
        assert_eq!(
            coalesce(batch),
            vec![
                Request::SetLighting { lighting: lighting(3), preview: false },
                Request::SetBrightness { brightness: Brightness::Low },
                Request::SetLighting { lighting: lighting(5), preview: true },
            ]
        );
    }
}
