//! tuffglow: command-line control for the ASUS TUF keyboard lighting.

use clap::{Parser, Subcommand};
use std::process::ExitCode;
use tuffglow_core::client::{Client, ClientError};
use tuffglow_core::protocol::Status;
use tuffglow_core::{Brightness, Effect, PowerStates, Rgb, Speed, color};

#[derive(Parser)]
#[command(
    name = "tuffglow",
    version,
    about = "Control the keyboard lighting of an ASUS TUF laptop",
    after_help = "Colors can be #rrggbb, #rgb, r,g,b or a name: red, orange, amber, yellow, lime,\n\
                  green, teal, cyan, blue, violet, magenta, pink, white.\n\n\
                  Examples:\n  \
                  tuffglow effect breathing --color cyan --speed slow\n  \
                  tuffglow color '#ff5500'\n  \
                  tuffglow brightness up\n  \
                  tuffglow power --sleep off"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Show the current lighting (the default command)
    Status {
        /// Print the status as JSON
        #[arg(long)]
        json: bool,
    },
    /// Switch to an effect: static, breathing, color-cycle or strobe
    Effect {
        effect: Effect,
        /// Color for the effect; keeps the current one if left out
        #[arg(short, long)]
        color: Option<Rgb>,
        /// slow, medium or fast; keeps the current one if left out
        #[arg(short, long)]
        speed: Option<Speed>,
    },
    /// Change the color, keeping the effect
    Color { color: Rgb },
    /// Change the effect speed: slow, medium or fast
    Speed { speed: Speed },
    /// Set the brightness: off, low, medium, high, 0-3, up or down
    Brightness { level: BrightnessArg },
    /// Turn the lights off (same as `brightness off`)
    Off,
    /// Turn the lights back on at full brightness
    On,
    /// Choose when the keyboard is lit; show the current choice if no flag is given
    Power {
        #[arg(long, value_name = "on|off")]
        boot: Option<Switch>,
        #[arg(long, value_name = "on|off")]
        awake: Option<Switch>,
        #[arg(long, value_name = "on|off")]
        sleep: Option<Switch>,
        #[arg(long, value_name = "on|off")]
        shutdown: Option<Switch>,
    },
    /// Print every change as it happens, one line each
    Watch {
        /// Print each change as JSON
        #[arg(long)]
        json: bool,
    },
    /// List the named colors
    Colors,
}

#[derive(Clone, Copy)]
enum BrightnessArg {
    Level(Brightness),
    Up,
    Down,
}

impl std::str::FromStr for BrightnessArg {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "up" | "+" => Ok(BrightnessArg::Up),
            "down" | "-" => Ok(BrightnessArg::Down),
            _ => s.parse().map(BrightnessArg::Level),
        }
    }
}

#[derive(Clone, Copy)]
struct Switch(bool);

impl std::str::FromStr for Switch {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "on" | "true" | "yes" | "1" => Ok(Switch(true)),
            "off" | "false" | "no" | "0" => Ok(Switch(false)),
            other => Err(format!("expected on or off, not '{other}'")),
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli.command.unwrap_or(Command::Status { json: false })) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("tuffglow: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run(command: Command) -> Result<(), ClientError> {
    if let Command::Colors = command {
        for (name, color) in color::NAMED {
            println!("{}{name:<8} {color}", swatch(*color));
        }
        return Ok(());
    }

    let mut client = Client::connect()?;
    match command {
        Command::Status { json } => print_status(&client.status()?, json),
        Command::Effect {
            effect,
            color,
            speed,
        } => {
            let mut lighting = client.status()?.state.lighting;
            lighting.effect = effect;
            lighting.color = color.unwrap_or(lighting.color);
            lighting.speed = speed.unwrap_or(lighting.speed);
            print_status(&client.set_lighting(lighting, false)?, false);
        }
        Command::Color { color } => {
            let mut lighting = client.status()?.state.lighting;
            lighting.color = color;
            let status = client.set_lighting(lighting, false)?;
            if !lighting.effect.uses_color() {
                eprintln!(
                    "note: the color is saved, but {} doesn't use it",
                    lighting.effect.label()
                );
            }
            print_status(&status, false);
        }
        Command::Speed { speed } => {
            let mut lighting = client.status()?.state.lighting;
            lighting.speed = speed;
            let status = client.set_lighting(lighting, false)?;
            if !lighting.effect.uses_speed() {
                eprintln!("note: the speed is saved, but Static doesn't use it");
            }
            print_status(&status, false);
        }
        Command::Brightness { level } => {
            let current = client.status()?.state.brightness;
            let brightness = match level {
                BrightnessArg::Level(level) => level,
                BrightnessArg::Up => current.up(),
                BrightnessArg::Down => current.down(),
            };
            print_status(&client.set_brightness(brightness)?, false);
        }
        Command::Off => print_status(&client.set_brightness(Brightness::Off)?, false),
        Command::On => print_status(&client.set_brightness(Brightness::High)?, false),
        Command::Power {
            boot,
            awake,
            sleep,
            shutdown,
        } => {
            let status = client.status()?;
            if [boot, awake, sleep, shutdown].iter().all(Option::is_none) {
                print_power(&status.state.power);
                return Ok(());
            }
            let current = status.state.power;
            let power = PowerStates {
                boot: boot.map_or(current.boot, |s| s.0),
                awake: awake.map_or(current.awake, |s| s.0),
                sleep: sleep.map_or(current.sleep, |s| s.0),
                shutdown: shutdown.map_or(current.shutdown, |s| s.0),
            };
            print_power(&client.set_power(power)?.state.power);
        }
        Command::Watch { json } => {
            for status in client.subscribe()? {
                print_status(&status?, json);
                if !json {
                    println!();
                }
            }
        }
        Command::Colors => unreachable!("handled before connecting"),
    }
    Ok(())
}

fn print_status(status: &Status, json: bool) {
    if json {
        println!(
            "{}",
            serde_json::to_string(status).expect("status always serializes")
        );
        return;
    }
    let state = &status.state;
    let lighting = &state.lighting;
    let color = match lighting.color.name() {
        Some(name) => format!("{}{} ({name})", swatch(lighting.color), lighting.color),
        None => format!("{}{}", swatch(lighting.color), lighting.color),
    };
    let unused = |used: bool| if used { "" } else { "  (unused by this effect)" };
    println!("{}", bold(&status.model));
    println!("  effect      {}", lighting.effect.label());
    println!("  color       {color}{}", unused(lighting.effect.uses_color()));
    println!(
        "  speed       {}{}",
        lighting.speed.label(),
        unused(lighting.effect.uses_speed())
    );
    println!(
        "  brightness  {} {}",
        meter(state.brightness),
        state.brightness.label()
    );
    let power = &state.power;
    let lit: Vec<_> = [
        ("boot", power.boot),
        ("awake", power.awake),
        ("sleep", power.sleep),
        ("shutdown", power.shutdown),
    ]
    .iter()
    .filter(|(_, on)| *on)
    .map(|(name, _)| *name)
    .collect();
    println!(
        "  lit during  {}",
        if lit.is_empty() { "never".to_owned() } else { lit.join(", ") }
    );
}

fn print_power(power: &PowerStates) {
    let row = |name: &str, on: bool| println!("  {name:<10}{}", if on { "on" } else { "off" });
    row("boot", power.boot);
    row("awake", power.awake);
    row("sleep", power.sleep);
    row("shutdown", power.shutdown);
}

fn color_enabled() -> bool {
    use std::io::IsTerminal;
    std::env::var_os("NO_COLOR").is_none() && std::io::stdout().is_terminal()
}

fn swatch(color: Rgb) -> String {
    if color_enabled() {
        format!("\x1b[38;2;{};{};{}m██\x1b[0m ", color.r, color.g, color.b)
    } else {
        String::new()
    }
}

fn bold(text: &str) -> String {
    if color_enabled() {
        format!("\x1b[1m{text}\x1b[0m")
    } else {
        text.to_owned()
    }
}

fn meter(brightness: Brightness) -> String {
    let level = brightness.level() as usize;
    format!("{}{}", "●".repeat(level), "○".repeat(3 - level))
}
