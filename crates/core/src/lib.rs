//! Shared types for tuffglow: the lighting model of the ASUS TUF keyboard,
//! the IPC protocol spoken over the daemon's unix socket, and a small
//! blocking client used by both the CLI and the GUI.

pub mod client;
pub mod color;
pub mod helper;
pub mod protocol;

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

pub use color::Rgb;

/// Hardware lighting effects supported by the TUF keyboard firmware.
///
/// The discriminants are the mode numbers the `asus-nb-wmi` driver passes to
/// the firmware through `kbd_rgb_mode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    #[default]
    Static,
    Breathing,
    ColorCycle,
    Strobe,
}

impl Effect {
    pub const ALL: [Effect; 4] = [
        Effect::Static,
        Effect::Breathing,
        Effect::ColorCycle,
        Effect::Strobe,
    ];

    /// Mode number understood by the firmware.
    pub fn mode_id(self) -> u8 {
        match self {
            Effect::Static => 0,
            Effect::Breathing => 1,
            Effect::ColorCycle => 2,
            Effect::Strobe => 10,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Effect::Static => "Static",
            Effect::Breathing => "Breathing",
            Effect::ColorCycle => "Color Cycle",
            Effect::Strobe => "Strobe",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Effect::Static => "Solid color",
            Effect::Breathing => "Gentle pulse",
            Effect::ColorCycle => "Rainbow loop",
            Effect::Strobe => "Rapid flash",
        }
    }

    /// Whether the firmware uses the color for this effect.
    pub fn uses_color(self) -> bool {
        !matches!(self, Effect::ColorCycle)
    }

    /// Whether the firmware uses the speed for this effect.
    pub fn uses_speed(self) -> bool {
        !matches!(self, Effect::Static)
    }
}

impl fmt::Display for Effect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Effect::Static => "static",
            Effect::Breathing => "breathing",
            Effect::ColorCycle => "color-cycle",
            Effect::Strobe => "strobe",
        })
    }
}

impl FromStr for Effect {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().replace('_', "-").as_str() {
            "static" | "solid" => Ok(Effect::Static),
            "breathing" | "breathe" | "breath" => Ok(Effect::Breathing),
            "color-cycle" | "colour-cycle" | "cycle" | "rainbow" => Ok(Effect::ColorCycle),
            "strobe" | "strobing" | "flash" => Ok(Effect::Strobe),
            other => Err(format!(
                "unknown effect '{other}' (expected static, breathing, color-cycle or strobe)"
            )),
        }
    }
}

/// Animation speed for the non-static effects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Speed {
    Slow,
    #[default]
    Medium,
    Fast,
}

impl Speed {
    pub const ALL: [Speed; 3] = [Speed::Slow, Speed::Medium, Speed::Fast];

    /// Speed value accepted by the driver (it maps 0/1/2 to firmware values).
    pub fn driver_value(self) -> u8 {
        match self {
            Speed::Slow => 0,
            Speed::Medium => 1,
            Speed::Fast => 2,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Speed::Slow => "Slow",
            Speed::Medium => "Medium",
            Speed::Fast => "Fast",
        }
    }

    /// Length of one animation period, used for previews.
    pub fn period_secs(self) -> f32 {
        match self {
            Speed::Slow => 4.0,
            Speed::Medium => 2.5,
            Speed::Fast => 1.2,
        }
    }
}

impl fmt::Display for Speed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Speed::Slow => "slow",
            Speed::Medium => "medium",
            Speed::Fast => "fast",
        })
    }
}

impl FromStr for Speed {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "slow" | "low" | "0" => Ok(Speed::Slow),
            "medium" | "med" | "normal" | "1" => Ok(Speed::Medium),
            "fast" | "high" | "2" => Ok(Speed::Fast),
            other => Err(format!(
                "unknown speed '{other}' (expected slow, medium or fast)"
            )),
        }
    }
}

/// Keyboard backlight brightness: the hardware has four steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Brightness {
    Off,
    Low,
    Medium,
    #[default]
    High,
}

impl Brightness {
    pub const ALL: [Brightness; 4] = [
        Brightness::Off,
        Brightness::Low,
        Brightness::Medium,
        Brightness::High,
    ];

    pub fn level(self) -> u8 {
        self as u8
    }

    pub fn from_level(level: u8) -> Brightness {
        match level {
            0 => Brightness::Off,
            1 => Brightness::Low,
            2 => Brightness::Medium,
            _ => Brightness::High,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Brightness::Off => "Off",
            Brightness::Low => "Low",
            Brightness::Medium => "Medium",
            Brightness::High => "High",
        }
    }

    pub fn up(self) -> Brightness {
        Brightness::from_level((self.level() + 1).min(3))
    }

    pub fn down(self) -> Brightness {
        Brightness::from_level(self.level().saturating_sub(1))
    }
}

impl fmt::Display for Brightness {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label().to_ascii_lowercase())
    }
}

impl FromStr for Brightness {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "off" | "0" => Ok(Brightness::Off),
            "low" | "1" => Ok(Brightness::Low),
            "medium" | "med" | "2" => Ok(Brightness::Medium),
            "high" | "max" | "3" => Ok(Brightness::High),
            other => Err(format!(
                "unknown brightness '{other}' (expected off, low, medium, high or 0-3)"
            )),
        }
    }
}

/// The effect, color and speed sent together to `kbd_rgb_mode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lighting {
    pub effect: Effect,
    pub color: Rgb,
    pub speed: Speed,
}

impl Default for Lighting {
    fn default() -> Self {
        Lighting {
            effect: Effect::Static,
            color: Rgb::new(0xff, 0x00, 0x00),
            speed: Speed::Medium,
        }
    }
}

/// When the keyboard is lit, written through `kbd_rgb_state`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerStates {
    /// Lit during boot (POST and bootloader).
    pub boot: bool,
    /// Lit while the system is running.
    pub awake: bool,
    /// Lit while the system is suspended.
    pub sleep: bool,
    /// Lit while the system is shut down.
    pub shutdown: bool,
}

impl Default for PowerStates {
    fn default() -> Self {
        PowerStates {
            boot: true,
            awake: true,
            sleep: false,
            shutdown: false,
        }
    }
}

/// Everything about the keyboard lighting that tuffglow controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct State {
    pub lighting: Lighting,
    pub brightness: Brightness,
    pub power: PowerStates,
}

/// A monitor the ambient helper can follow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Monitor {
    /// Connector name, e.g. "eDP-1" or "HDMI-A-1". Stable across reboots.
    pub name: String,
    /// Model reported by the monitor, e.g. "DELL U2723QE". May be empty.
    #[serde(default)]
    pub model: String,
}

impl Monitor {
    /// A short name for menus: "Built-in" for the laptop panel, otherwise
    /// the model, or the connector if the model is unknown.
    pub fn label(&self) -> String {
        if self.name.starts_with("eDP") || self.name.starts_with("LVDS") {
            "Built-in".to_owned()
        } else if self.model.trim().is_empty() {
            self.name.clone()
        } else {
            self.model.trim().to_owned()
        }
    }
}

/// Ambient mode: the keyboard follows the most prominent color on a monitor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Ambient {
    pub enabled: bool,
    /// The monitor to follow. `None`, or one that isn't connected, means the first one.
    pub monitor: Option<String>,
}

impl Ambient {
    /// The monitor ambient mode follows among the connected ones.
    pub fn resolve<'a>(&self, monitors: &'a [Monitor]) -> Option<&'a Monitor> {
        self.monitor
            .as_deref()
            .and_then(|name| monitors.iter().find(|m| m.name == name))
            .or_else(|| monitors.first())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(name: &str, model: &str) -> Monitor {
        Monitor {
            name: name.into(),
            model: model.into(),
        }
    }

    #[test]
    fn monitor_labels() {
        assert_eq!(monitor("eDP-1", "0x0A1C").label(), "Built-in");
        assert_eq!(monitor("DP-1", "DELL U2723QE").label(), "DELL U2723QE");
        assert_eq!(monitor("HDMI-A-1", " ").label(), "HDMI-A-1");
    }

    #[test]
    fn resolves_missing_monitor_to_first() {
        let monitors = [monitor("eDP-1", ""), monitor("HDMI-A-1", "")];
        let ambient = |name: Option<&str>| Ambient {
            enabled: true,
            monitor: name.map(Into::into),
        };
        assert_eq!(ambient(Some("HDMI-A-1")).resolve(&monitors).unwrap().name, "HDMI-A-1");
        assert_eq!(ambient(Some("DP-9")).resolve(&monitors).unwrap().name, "eDP-1");
        assert_eq!(ambient(None).resolve(&monitors).unwrap().name, "eDP-1");
        assert!(ambient(None).resolve(&[]).is_none());
    }
}
