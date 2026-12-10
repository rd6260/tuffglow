//! tuffglowd: owns the ASUS TUF keyboard backlight and serves clients over a
//! unix socket. Meant to run as root from systemd.

mod daemon;
mod hardware;
mod server;

use clap::Parser;
use daemon::{Daemon, log};
use hardware::Keyboard;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use tuffglow_core::protocol;

#[derive(Parser)]
#[command(name = "tuffglowd", version, about = "Keyboard RGB daemon for ASUS TUF laptops")]
struct Args {
    /// Socket to listen on [default: /run/tuffglow/tuffglow.sock as root,
    /// $XDG_RUNTIME_DIR/tuffglow.sock otherwise]
    #[arg(long, env = protocol::SOCKET_ENV)]
    socket: Option<PathBuf>,

    /// Permissions of the socket, in octal. The default lets every local user
    /// change the keyboard lighting.
    #[arg(long, default_value = "666", value_parser = parse_mode)]
    socket_mode: u32,

    /// Where to keep the lighting settings [default: /var/lib/tuffglow/state.json
    /// as root, $XDG_STATE_HOME/tuffglow/state.json otherwise]
    #[arg(long)]
    state: Option<PathBuf>,

    /// The keyboard backlight LED directory.
    #[arg(long, default_value = hardware::DEFAULT_LED_DIR, hide = true)]
    led_dir: PathBuf,
}

fn parse_mode(value: &str) -> Result<u32, String> {
    u32::from_str_radix(value, 8)
        .ok()
        .filter(|mode| *mode <= 0o777)
        .ok_or_else(|| format!("'{value}' is not an octal permission mode like 660"))
}

fn main() -> ExitCode {
    let args = Args::parse();
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("tuffglowd: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: Args) -> Result<(), Box<dyn std::error::Error>> {
    // SAFETY: geteuid has no preconditions.
    let root = unsafe { libc::geteuid() } == 0;
    let socket = args.socket.unwrap_or_else(|| default_socket(root));
    let state = args.state.unwrap_or_else(|| default_state(root));

    let keyboard = Keyboard::open(&args.led_dir)?;
    let model = hardware::model_name();
    let daemon = Arc::new(Daemon::start(keyboard, state.clone(), model.clone())?);
    let listener = server::bind(&socket, args.socket_mode)?;

    log::info(format!(
        "tuffglowd {} on {model}: listening on {}, state in {}",
        env!("CARGO_PKG_VERSION"),
        socket.display(),
        state.display()
    ));

    let watcher = daemon.clone();
    std::thread::spawn(move || watcher.watch_brightness());
    server::serve(listener, daemon)?;
    Ok(())
}

fn default_socket(root: bool) -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(runtime) if !root => PathBuf::from(runtime).join("tuffglow.sock"),
        _ => PathBuf::from(protocol::SYSTEM_SOCKET),
    }
}

fn default_state(root: bool) -> PathBuf {
    if root {
        return PathBuf::from("/var/lib/tuffglow/state.json");
    }
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("tuffglow/state.json")
}
