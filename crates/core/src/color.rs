use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// An 8-bit RGB color. Serialized as `"#rrggbb"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

/// Named colors accepted by the CLI, also shown as swatches in the GUI.
pub const NAMED: &[(&str, Rgb)] = &[
    ("red", Rgb::new(0xff, 0x00, 0x00)),
    ("orange", Rgb::new(0xff, 0x55, 0x00)),
    ("amber", Rgb::new(0xff, 0xaa, 0x00)),
    ("yellow", Rgb::new(0xff, 0xee, 0x00)),
    ("lime", Rgb::new(0x88, 0xff, 0x00)),
    ("green", Rgb::new(0x00, 0xff, 0x22)),
    ("teal", Rgb::new(0x00, 0xff, 0xaa)),
    ("cyan", Rgb::new(0x00, 0xdd, 0xff)),
    ("blue", Rgb::new(0x00, 0x44, 0xff)),
    ("violet", Rgb::new(0x77, 0x00, 0xff)),
    ("magenta", Rgb::new(0xff, 0x00, 0xcc)),
    ("pink", Rgb::new(0xff, 0x22, 0x77)),
    ("white", Rgb::new(0xff, 0xff, 0xff)),
];

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Rgb {
        Rgb { r, g, b }
    }

    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    pub fn to_u32(self) -> u32 {
        (self.r as u32) << 16 | (self.g as u32) << 8 | self.b as u32
    }

    /// The name of this color if it is one of [`NAMED`].
    pub fn name(self) -> Option<&'static str> {
        NAMED.iter().find(|(_, c)| *c == self).map(|(n, _)| *n)
    }

    /// Hue in degrees [0, 360), saturation and value in [0, 1].
    pub fn to_hsv(self) -> (f32, f32, f32) {
        let r = self.r as f32 / 255.0;
        let g = self.g as f32 / 255.0;
        let b = self.b as f32 / 255.0;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let delta = max - min;
        let hue = if delta == 0.0 {
            0.0
        } else if max == r {
            60.0 * ((g - b) / delta).rem_euclid(6.0)
        } else if max == g {
            60.0 * ((b - r) / delta + 2.0)
        } else {
            60.0 * ((r - g) / delta + 4.0)
        };
        let saturation = if max == 0.0 { 0.0 } else { delta / max };
        (hue, saturation, max)
    }

    pub fn from_hsv(hue: f32, saturation: f32, value: f32) -> Rgb {
        let h = hue.rem_euclid(360.0) / 60.0;
        let s = saturation.clamp(0.0, 1.0);
        let v = value.clamp(0.0, 1.0);
        let c = v * s;
        let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
        let (r, g, b) = match h as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = v - c;
        let to_u8 = |channel: f32| ((channel + m) * 255.0).round().clamp(0.0, 255.0) as u8;
        Rgb::new(to_u8(r), to_u8(g), to_u8(b))
    }
}

impl fmt::Display for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl FromStr for Rgb {
    type Err = String;

    /// Accepts `#rrggbb`, `rrggbb`, `#rgb`, `rgb`, `r,g,b` and the names in [`NAMED`].
    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let s = input.trim();
        if let Some((_, color)) = NAMED.iter().find(|(n, _)| n.eq_ignore_ascii_case(s)) {
            return Ok(*color);
        }
        if s.contains(',') {
            let parts: Vec<_> = s.split(',').map(|p| p.trim().parse::<u8>()).collect();
            if let [Ok(r), Ok(g), Ok(b)] = parts[..] {
                return Ok(Rgb::new(r, g, b));
            }
            return Err(format!("invalid color '{input}': expected r,g,b with values 0-255"));
        }
        let hex = s.strip_prefix('#').unwrap_or(s);
        let invalid = || {
            format!("invalid color '{input}': use #rrggbb, #rgb, r,g,b or a name like red or cyan")
        };
        if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(invalid());
        }
        let channel = |digits: &str| u8::from_str_radix(digits, 16).map_err(|_| invalid());
        match hex.len() {
            6 => Ok(Rgb::new(
                channel(&hex[0..2])?,
                channel(&hex[2..4])?,
                channel(&hex[4..6])?,
            )),
            3 => {
                let expand = |i: usize| channel(&hex[i..i + 1]).map(|v| v * 17);
                Ok(Rgb::new(expand(0)?, expand(1)?, expand(2)?))
            }
            _ => Err(invalid()),
        }
    }
}

impl TryFrom<String> for Rgb {
    type Error = String;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl From<Rgb> for String {
    fn from(value: Rgb) -> Self {
        value.to_hex()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_formats() {
        assert_eq!("#ff8000".parse::<Rgb>().unwrap(), Rgb::new(255, 128, 0));
        assert_eq!("FF8000".parse::<Rgb>().unwrap(), Rgb::new(255, 128, 0));
        assert_eq!("#f80".parse::<Rgb>().unwrap(), Rgb::new(255, 136, 0));
        assert_eq!("10, 20,30".parse::<Rgb>().unwrap(), Rgb::new(10, 20, 30));
        assert_eq!("Cyan".parse::<Rgb>().unwrap(), Rgb::new(0, 0xdd, 0xff));
        assert!("#ff80".parse::<Rgb>().is_err());
        assert!("zzzzzz".parse::<Rgb>().is_err());
        assert!("300,0,0".parse::<Rgb>().is_err());
    }

    #[test]
    fn hsv_round_trips() {
        for (_, color) in NAMED {
            let (h, s, v) = color.to_hsv();
            assert_eq!(Rgb::from_hsv(h, s, v), *color);
        }
        let color = Rgb::new(12, 200, 99);
        let (h, s, v) = color.to_hsv();
        assert_eq!(Rgb::from_hsv(h, s, v), color);
    }

    #[test]
    fn serde_as_hex_string() {
        let json = serde_json::to_string(&Rgb::new(1, 2, 3)).unwrap();
        assert_eq!(json, "\"#010203\"");
        assert_eq!(serde_json::from_str::<Rgb>(&json).unwrap(), Rgb::new(1, 2, 3));
    }
}
