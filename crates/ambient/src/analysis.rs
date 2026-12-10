//! Picking the keyboard color for a screenful of pixels, and gliding between
//! colors.

use tuffglow_core::Rgb;

const HUE_BINS: usize = 24;
/// Pixels darker than this don't vote for a hue.
const MIN_VALUE: f32 = 0.12;
/// Pixels less saturated than this count as gray.
const MIN_SATURATION: f32 = 0.22;
/// Below this share of colorful pixels the screen counts as gray.
const MIN_COLORFUL_SHARE: f32 = 0.02;

/// The most prominent color among `pixels`, tuned for keyboard LEDs.
///
/// Every colorful pixel votes for its hue, weighted by how vivid it is, so a
/// bright red window on a dark desktop wins over a larger dull background.
/// A mostly gray screen gives a soft white that follows its brightness.
pub fn prominent(pixels: impl IntoIterator<Item = Rgb>) -> Rgb {
    let mut weight = [0f32; HUE_BINS];
    let mut sum = [[0f32; 3]; HUE_BINS];
    let mut count = 0usize;
    let mut colorful = 0usize;
    let mut total_value = 0f32;

    for pixel in pixels {
        count += 1;
        let (hue, saturation, value) = pixel.to_hsv();
        total_value += value;
        if value < MIN_VALUE || saturation < MIN_SATURATION {
            continue;
        }
        colorful += 1;
        let bin = ((hue / 360.0) * HUE_BINS as f32) as usize % HUE_BINS;
        let vote = saturation * saturation * value;
        weight[bin] += vote;
        for (total, channel) in sum[bin].iter_mut().zip([pixel.r, pixel.g, pixel.b]) {
            *total += vote * channel as f32;
        }
    }
    if count == 0 {
        return Rgb::new(0, 0, 0);
    }

    if (colorful as f32) < MIN_COLORFUL_SHARE * count as f32 {
        // Mostly gray: a neutral white, dimmer for dark screens.
        let level = (total_value / count as f32).clamp(0.0, 1.0);
        return Rgb::from_hsv(0.0, 0.0, 0.25 + 0.6 * level);
    }

    // The strongest hue, counting its neighbors so a color sitting on the
    // border between two bins isn't split in half.
    let around = |bin: usize| [(bin + HUE_BINS - 1) % HUE_BINS, bin, (bin + 1) % HUE_BINS];
    let best = (0..HUE_BINS)
        .max_by(|&a, &b| {
            let total = |bin| around(bin).iter().map(|&i| weight[i]).sum::<f32>();
            total(a).total_cmp(&total(b))
        })
        .expect("there are bins");
    let mut mixed = [0f32; 3];
    let mut votes = 0f32;
    for i in around(best) {
        votes += weight[i];
        for (total, channel) in mixed.iter_mut().zip(sum[i]) {
            *total += channel;
        }
    }
    let average = Rgb::new(
        (mixed[0] / votes).round() as u8,
        (mixed[1] / votes).round() as u8,
        (mixed[2] / votes).round() as u8,
    );
    for_leds(average)
}

/// LEDs wash colors out, so push saturation and brightness up.
fn for_leds(color: Rgb) -> Rgb {
    let (hue, saturation, value) = color.to_hsv();
    Rgb::from_hsv(
        hue,
        (saturation * 1.25 + 0.05).min(1.0),
        (0.45 + value * 0.7).min(1.0),
    )
}

/// Ignores new targets this close to the current one (largest channel
/// difference), so noise on a still screen doesn't keep the keyboard busy.
const DEAD_ZONE: u8 = 10;

/// Eases the keyboard toward a target color, one step per frame.
pub struct Glide {
    current: [f32; 3],
    target: Option<Rgb>,
    shown: Option<Rgb>,
}

impl Glide {
    /// Share of the remaining distance covered each frame. At 30 frames per
    /// second, about 90% of a change happens within a third of a second.
    const STEP: f32 = 0.2;

    pub fn new() -> Glide {
        Glide {
            current: [0.0; 3],
            target: None,
            shown: None,
        }
    }

    /// Moves toward `target`, unless it's within the dead zone of the target
    /// already being approached. Returns the color to show if it differs
    /// from the last one shown.
    pub fn step(&mut self, target: Rgb) -> Option<Rgb> {
        let target = match self.target {
            Some(current) if distance(current, target) < DEAD_ZONE => current,
            _ => target,
        };
        self.target = Some(target);
        let goal = [target.r as f32, target.g as f32, target.b as f32];
        if self.shown.is_none() {
            // First color: no fade in from black.
            self.current = goal;
        }
        for (current, goal) in self.current.iter_mut().zip(goal) {
            *current += (goal - *current) * Glide::STEP;
            if (goal - *current).abs() < 0.5 {
                *current = goal;
            }
        }
        let color = Rgb::new(
            self.current[0].round() as u8,
            self.current[1].round() as u8,
            self.current[2].round() as u8,
        );
        if self.shown == Some(color) {
            return None;
        }
        self.shown = Some(color);
        Some(color)
    }
}

fn distance(a: Rgb, b: Rgb) -> u8 {
    a.r.abs_diff(b.r).max(a.g.abs_diff(b.g)).max(a.b.abs_diff(b.b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(parts: &[(Rgb, usize)]) -> Vec<Rgb> {
        parts
            .iter()
            .flat_map(|(color, count)| std::iter::repeat_n(*color, *count))
            .collect()
    }

    fn hue(color: Rgb) -> f32 {
        color.to_hsv().0
    }

    #[test]
    fn vivid_window_beats_dull_background() {
        let pixels = screen(&[
            (Rgb::new(40, 44, 52), 7000),   // dark editor background
            (Rgb::new(90, 100, 110), 1500), // gray UI chrome
            (Rgb::new(230, 30, 40), 1500),  // a red image
        ]);
        let color = prominent(pixels);
        assert!(hue(color) < 10.0 || hue(color) > 350.0, "{color} isn't red");
    }

    #[test]
    fn largest_of_two_colors_wins() {
        let pixels = screen(&[(Rgb::new(20, 90, 230), 6000), (Rgb::new(250, 160, 0), 3000)]);
        let color = prominent(pixels);
        assert!((200.0..240.0).contains(&hue(color)), "{color} isn't blue");
    }

    #[test]
    fn hues_on_a_bin_border_are_not_split() {
        // 14.9° and 15.1° land in different bins but are the same color.
        let a = Rgb::from_hsv(14.9, 0.9, 0.9);
        let b = Rgb::from_hsv(15.1, 0.9, 0.9);
        let pixels = screen(&[(a, 2000), (b, 2000), (Rgb::new(0, 200, 0), 3000)]);
        let color = prominent(pixels);
        assert!((5.0..25.0).contains(&hue(color)), "{color} isn't orange");
    }

    #[test]
    fn gray_screens_give_soft_white() {
        let dark = prominent(screen(&[(Rgb::new(20, 20, 22), 1000)]));
        let light = prominent(screen(&[(Rgb::new(235, 235, 235), 1000)]));
        assert_eq!(dark.to_hsv().1, 0.0);
        assert!(dark.r < light.r, "{dark} should be dimmer than {light}");
        assert_eq!(prominent(Vec::new()), Rgb::new(0, 0, 0));
    }

    #[test]
    fn colors_are_boosted_for_leds() {
        let color = prominent(screen(&[(Rgb::new(120, 60, 60), 100)]));
        let (_, saturation, value) = color.to_hsv();
        assert!(saturation > 0.6 && value > 0.75, "{color} wasn't boosted");
    }

    #[test]
    fn glide_eases_and_settles() {
        let mut glide = Glide::new();
        assert_eq!(glide.step(Rgb::new(0, 0, 0)), Some(Rgb::new(0, 0, 0)));
        let first = glide.step(Rgb::new(200, 0, 0)).unwrap();
        assert!(first.r > 0 && first.r < 100, "jumped to {first}");
        let mut last = first;
        for _ in 0..60 {
            if let Some(color) = glide.step(Rgb::new(200, 0, 0)) {
                assert!(color.r >= last.r);
                last = color;
            }
        }
        assert_eq!(last, Rgb::new(200, 0, 0));
        assert_eq!(glide.step(Rgb::new(200, 0, 0)), None, "nothing to send once settled");
    }

    #[test]
    fn glide_ignores_noise() {
        let mut glide = Glide::new();
        glide.step(Rgb::new(2, 176, 214));
        for jitter in [Rgb::new(4, 176, 214), Rgb::new(1, 177, 213), Rgb::new(3, 175, 215)] {
            assert_eq!(glide.step(jitter), None, "{jitter} is noise");
        }
        assert!(glide.step(Rgb::new(2, 120, 214)).is_some(), "a real change still shows");
    }
}
