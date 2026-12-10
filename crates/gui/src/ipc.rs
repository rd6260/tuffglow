//! Talks to the daemon from background threads.
//!
//! One connection subscribes to status updates; another sends commands one at
//! a time. Commands queued while one is in flight are coalesced, so dragging
//! across the color picker never builds a backlog in front of the firmware.

use std::sync::mpsc;
use std::time::Duration;
use tuffglow_core::client::{Client, ClientError};
use tuffglow_core::helper;
use tuffglow_core::protocol::{Request, Status};

const RETRY: Duration = Duration::from_millis(1500);

#[derive(Debug)]
pub enum Event {
    Status(Status),
    Disconnected(String),
    Error(String),
}

/// Work for the command thread, done in order.
#[derive(Debug, Clone, PartialEq)]
pub enum Job {
    Request(Request),
    /// Start the ambient helper's user service.
    StartHelper,
    /// Stop it, as a backstop: it exits by itself when ambient mode ends.
    StopHelper,
}

#[derive(Clone)]
pub struct Commands {
    sender: mpsc::Sender<Job>,
}

impl Commands {
    pub fn new(sender: mpsc::Sender<Job>) -> Commands {
        Commands { sender }
    }

    pub fn send(&self, request: Request) {
        let _ = self.sender.send(Job::Request(request));
    }

    /// Queued after earlier requests, so the daemon already has ambient mode
    /// on when the service checks it.
    pub fn start_helper(&self) {
        let _ = self.sender.send(Job::StartHelper);
    }

    pub fn stop_helper(&self) {
        let _ = self.sender.send(Job::StopHelper);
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

fn run_commands(commands: mpsc::Receiver<Job>, events: async_channel::Sender<Event>) {
    let mut client: Option<Client> = None;
    while let Ok(first) = commands.recv() {
        let mut batch = vec![first];
        batch.extend(commands.try_iter());
        for job in coalesce(batch) {
            let request = match job {
                Job::Request(request) => request,
                Job::StartHelper => {
                    if let Err(message) = helper::start()
                        && events.send_blocking(Event::Error(message)).is_err()
                    {
                        return;
                    }
                    continue;
                }
                Job::StopHelper => {
                    let _ = helper::stop();
                    continue;
                }
            };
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
fn coalesce(batch: Vec<Job>) -> Vec<Job> {
    let mut out: Vec<Job> = Vec::with_capacity(batch.len());
    for job in batch {
        if let (
            Some(Job::Request(Request::SetLighting {
                preview: previous_preview,
                ..
            })),
            Job::Request(Request::SetLighting { lighting, preview }),
        ) = (out.last(), &job)
        {
            let merged = Request::SetLighting {
                lighting: *lighting,
                preview: *previous_preview && *preview,
            };
            *out.last_mut().expect("checked above") = Job::Request(merged);
            continue;
        }
        out.push(job);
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
        let set = |r, preview| Job::Request(Request::SetLighting { lighting: lighting(r), preview });
        let batch = vec![
            set(1, true),
            set(2, false),
            set(3, true),
            Job::Request(Request::SetBrightness { brightness: Brightness::Low }),
            set(4, true),
            Job::StartHelper,
            set(5, true),
            set(6, true),
        ];
        assert_eq!(
            coalesce(batch),
            vec![
                set(3, false),
                Job::Request(Request::SetBrightness { brightness: Brightness::Low }),
                set(4, true),
                Job::StartHelper,
                set(6, true),
            ]
        );
    }
}
