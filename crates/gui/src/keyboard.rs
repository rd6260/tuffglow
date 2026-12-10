//! A drawing of the TUF A15 keyboard lit the way the hardware is, including
//! the effect's animation.

use gpui::{BoxShadow, Div, FontWeight, Hsla, ParentElement, Styled, div, hsla, px, rgb};
use tuffglow_core::{Brightness, Effect, Lighting, Rgb};

/// One key: position and size in key units, and its legend.
struct Key {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    label: &'static str,
}

const ROW_Y: [f32; 6] = [0.0, 0.8, 1.8, 2.8, 3.8, 4.8];
const FN_ROW_HEIGHT: f32 = 0.65;
const NUMPAD_X: f32 = 15.4;
pub const WIDTH_UNITS: f32 = 19.4;
pub const HEIGHT_UNITS: f32 = 5.8;

fn layout() -> Vec<Key> {
    let mut keys = Vec::with_capacity(110);
    let mut row = |y: f32, h: f32, start: f32, items: &[(&'static str, f32)]| {
        let mut x = start;
        for (label, w) in items {
            keys.push(Key { x, y, w: *w, h, label });
            x += w;
        }
    };
    let ones = |labels: &[&'static str]| labels.iter().map(|l| (*l, 1.0)).collect::<Vec<_>>();

    let mut function_row = ones(&["esc"]);
    function_row.extend(ones(&[
        "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "del", "prt",
    ]));
    row(ROW_Y[0], FN_ROW_HEIGHT, 0.0, &function_row);
    row(ROW_Y[0], FN_ROW_HEIGHT, NUMPAD_X, &ones(&["", "", "", ""]));

    let mut numbers = ones(&["`", "1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "-", "="]);
    numbers.push(("⌫", 2.0));
    row(ROW_Y[1], 1.0, 0.0, &numbers);

    let mut top = vec![("tab", 1.5)];
    top.extend(ones(&["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P", "[", "]"]));
    top.push(("\\", 1.5));
    row(ROW_Y[2], 1.0, 0.0, &top);

    let mut home = vec![("caps", 1.75)];
    home.extend(ones(&["A", "S", "D", "F", "G", "H", "J", "K", "L", ";", "'"]));
    home.push(("enter", 2.25));
    row(ROW_Y[3], 1.0, 0.0, &home);

    let mut bottom = vec![("shift", 2.25)];
    bottom.extend(ones(&["Z", "X", "C", "V", "B", "N", "M", ",", ".", "/"]));
    bottom.extend([("shift", 1.75), ("↑", 1.0)]);
    row(ROW_Y[4], 1.0, 0.0, &bottom);

    row(
        ROW_Y[5],
        1.0,
        0.0,
        &[
            ("ctrl", 1.25),
            ("fn", 1.0),
            ("⊞", 1.0),
            ("alt", 1.0),
            ("", 5.75),
            ("alt", 1.0),
            ("ctrl", 1.0),
            ("←", 1.0),
            ("↓", 1.0),
            ("→", 1.0),
        ],
    );

    // Numeric keypad, with its tall + and enter keys.
    let n = NUMPAD_X;
    row(ROW_Y[1], 1.0, n, &ones(&["num", "/", "*", "-"]));
    row(ROW_Y[2], 1.0, n, &ones(&["7", "8", "9"]));
    row(ROW_Y[3], 1.0, n, &ones(&["4", "5", "6"]));
    row(ROW_Y[4], 1.0, n, &ones(&["1", "2", "3"]));
    row(ROW_Y[5], 1.0, n, &[("0", 2.0), (".", 1.0)]);
    keys.push(Key { x: n + 3.0, y: ROW_Y[2], w: 1.0, h: 2.0, label: "+" });
    keys.push(Key { x: n + 3.0, y: ROW_Y[4], w: 1.0, h: 2.0, label: "⏎" });
    keys
}

/// How brightly each brightness step lights the preview.
pub fn brightness_factor(brightness: Brightness) -> f32 {
    match brightness {
        Brightness::Off => 0.0,
        Brightness::Low => 0.42,
        Brightness::Medium => 0.7,
        Brightness::High => 1.0,
    }
}

pub fn to_hsla(color: Rgb) -> Hsla {
    rgb(color.to_u32()).into()
}

/// The color and intensity (0..=1) the keyboard shows `t` seconds into the
/// effect.
pub fn frame(lighting: &Lighting, t: f32) -> (Hsla, f32) {
    let period = lighting.speed.period_secs();
    let color = to_hsla(lighting.color);
    match lighting.effect {
        Effect::Static => (color, 1.0),
        Effect::Breathing => {
            let phase = (t / period).fract();
            let wave = 0.5 - 0.5 * (phase * std::f32::consts::TAU).cos();
            (color, 0.04 + 0.96 * wave)
        }
        Effect::ColorCycle => {
            let hue = (t / (period * 3.0)).fract();
            (hsla(hue, 1.0, 0.5, 1.0), 1.0)
        }
        Effect::Strobe => {
            let phase = (t / (period * 0.3)).fract();
            (color, if phase < 0.45 { 1.0 } else { 0.0 })
        }
    }
}

/// Renders the keyboard deck. `unit` is the key pitch in pixels.
pub fn render(color: Hsla, intensity: f32, unit: f32) -> Div {
    let gap = unit * 0.17;
    let size = |units: f32| px(units * unit - gap);
    let off = hsla(0.0, 0.0, 0.32, 1.0);
    let lit = intensity > 0.01;

    // Legends glow in the key color; a little white keeps them readable.
    let legend = if lit {
        mix(off, color.blend(hsla(0.0, 0.0, 1.0, 0.25)), intensity)
    } else {
        off
    };
    let keycap = hsla(240.0 / 360.0, 0.05, 0.085, 1.0);

    let keys = layout().into_iter().map(move |key| {
        let mut cap = div()
            .absolute()
            .left(px(key.x * unit))
            .top(px(key.y * unit))
            .w(size(key.w))
            .h(size(key.h))
            .rounded(px(unit * 0.16))
            .bg(keycap)
            .border_1()
            .border_color(if lit {
                color.opacity(0.22 + 0.5 * intensity)
            } else {
                hsla(0.0, 0.0, 1.0, 0.06)
            })
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(if key.label.chars().count() > 2 {
                unit * 0.3
            } else {
                unit * 0.4
            }))
            .font_weight(FontWeight::MEDIUM)
            .text_color(legend)
            .child(key.label);
        if lit {
            cap = cap.shadow(vec![
                BoxShadow::new(px(0.), px(0.), color.opacity(0.55 * intensity))
                    .blur_radius(px(unit * 0.35)),
            ]);
        }
        cap
    });

    let mut deck = div()
        .relative()
        .w(px(WIDTH_UNITS * unit - gap))
        .h(px(HEIGHT_UNITS * unit - gap))
        .children(keys);
    if lit {
        // Light spilling out from under the keycaps.
        deck = deck.child(
            div()
                .absolute()
                .inset_0()
                .rounded(px(unit * 0.3))
                .shadow(vec![
                    BoxShadow::new(px(0.), px(unit * 0.3), color.opacity(0.22 * intensity))
                        .blur_radius(px(unit * 2.5)),
                ]),
        );
    }
    deck
}

fn mix(a: Hsla, b: Hsla, amount: f32) -> Hsla {
    let a = a.to_rgb();
    let b = b.to_rgb();
    let t = amount.clamp(0.0, 1.0);
    gpui::Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: 1.0,
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_line_up() {
        let keys = layout();
        for y in ROW_Y {
            let right = keys
                .iter()
                .filter(|k| k.y == y && k.x < NUMPAD_X)
                .map(|k| k.x + k.w)
                .fold(0.0, f32::max);
            assert!((right - 15.0).abs() < 1e-4, "row at {y} ends at {right}");
        }
        let numpad_right = keys.iter().map(|k| k.x + k.w).fold(0.0, f32::max);
        assert!((numpad_right - WIDTH_UNITS).abs() < 1e-4);
    }
}
