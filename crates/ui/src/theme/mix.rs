//! Colors worked out from other colors: shades, mixtures, and text that can be read.
//!
//! Lightness is changed in OKLab, where equal steps look equal and a color keeps its hue.
//! Everything is 0xRRGGBBAA, as in [`super::Palette`].

/// What WCAG asks of normal text.
pub const READABLE: f32 = 4.5;

pub const WHITE: u32 = 0xffff_ffff;
pub const BLACK: u32 = 0x0000_00ff;

/// A color as lightness, 0 to 1, and two axes for its hue and strength.
#[derive(Debug, Clone, Copy)]
pub struct Lab {
    pub l: f32,
    pub a: f32,
    pub b: f32,
}

fn channels(hex: u32) -> [f32; 3] {
    [hex >> 24, hex >> 16, hex >> 8].map(|c| (c & 0xff) as f32 / 255.)
}

fn linear(c: f32) -> f32 {
    if c <= 0.040_45 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn curved(c: f32) -> f32 {
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1. / 2.4) - 0.055 }
}

fn pack(channels: [f32; 3]) -> u32 {
    let [r, g, b] = channels.map(|c| (c.clamp(0., 1.) * 255.).round() as u32);
    r << 24 | g << 16 | b << 8 | 0xff
}

impl Lab {
    pub fn of(hex: u32) -> Self {
        let [r, g, b] = channels(hex).map(linear);
        let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
        let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
        let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
        Self {
            l: 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
            a: 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
            b: 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
        }
    }

    fn linear_rgb(self) -> [f32; 3] {
        let l = (self.l + 0.396_337_78 * self.a + 0.215_803_76 * self.b).powi(3);
        let m = (self.l - 0.105_561_346 * self.a - 0.063_854_17 * self.b).powi(3);
        let s = (self.l - 0.089_484_18 * self.a - 1.291_485_5 * self.b).powi(3);
        [
            4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
            -1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s,
            -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
        ]
    }

    /// The closest color a screen can show: as light as asked, and as strong as it can be.
    pub fn hex(self) -> u32 {
        let l = self.l.clamp(0., 1.);
        let mut strength = 1.;
        loop {
            let rgb = Self { l, a: self.a * strength, b: self.b * strength }.linear_rgb();
            if strength < 0.02 || rgb.iter().all(|c| (-0.001..=1.001).contains(c)) {
                return pack(rgb.map(|c| curved(c.clamp(0., 1.))));
            }
            strength *= 0.96;
        }
    }
}

pub fn with_alpha(hex: u32, alpha: u8) -> u32 {
    hex & 0xffff_ff00 | u32::from(alpha)
}

/// What a color that lets something through looks like on top of another.
pub fn over(top: u32, below: u32) -> u32 {
    let share = (top & 0xff) as f32 / 255.;
    let (top, below) = (channels(top), channels(below));
    pack([0, 1, 2].map(|i| top[i] * share + below[i] * (1. - share)))
}

/// `share` of the way from one color to another.
pub fn mix(from: u32, to: u32, share: f32) -> u32 {
    let (from, to) = (Lab::of(from), Lab::of(to));
    let at = |from: f32, to: f32| from + (to - from) * share;
    Lab { l: at(from.l, to.l), a: at(from.a, to.a), b: at(from.b, to.b) }.hex()
}

/// Lighter, or darker with a number below zero.
pub fn lighter(hex: u32, by: f32) -> u32 {
    let lab = Lab::of(hex);
    Lab { l: lab.l + by, ..lab }.hex()
}

fn luminance(hex: u32) -> f32 {
    let [r, g, b] = channels(hex).map(linear);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// From 1 to 21, as WCAG counts it. Both colors have to be solid: see [`over`].
pub fn contrast(one: u32, other: u32) -> f32 {
    let (one, other) = (luminance(one) + 0.05, luminance(other) + 0.05);
    one.max(other) / one.min(other)
}

/// The same color, made lighter or darker only as far as it takes to stand out from everything
/// it is drawn on.
pub fn readable(hex: u32, on: &[u32], least: f32) -> u32 {
    let clear = |hex: u32| on.iter().all(|&below| contrast(hex, below) >= least);
    // Away from what is below: in most cases that is only a small step.
    let dark = on.iter().map(|&below| Lab::of(below).l).sum::<f32>() < 0.62 * on.len() as f32;
    let step = if dark { 0.01 } else { -0.01 };
    let shades = (0..=100).map(|n| if n == 0 { hex } else { lighter(hex, step * n as f32) });
    shades.into_iter().find(|&shade| clear(shade)).unwrap_or(if dark { WHITE } else { BLACK })
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn a_color_survives_the_way_there_and_back() {
        for hex in [WHITE, BLACK, 0x1f88_3dff, 0x0969_daff, 0xff79_c6ff, 0x2828_28ff, 0xffff_00ff] {
            let back = Lab::of(hex).hex();
            let far = channels(hex).iter().zip(channels(back)).map(|(a, b)| (a - b).abs()).fold(0., f32::max);
            assert!(far < 0.006, "{hex:08x} became {back:08x}");
        }
    }

    #[test]
    fn contrast_is_what_wcag_says() {
        assert!((contrast(WHITE, BLACK) - 21.).abs() < 0.01);
        assert!((contrast(WHITE, WHITE) - 1.).abs() < 0.01);
        // From WebAIM's checker.
        assert!((contrast(0x7676_76ff, WHITE) - 4.54).abs() < 0.01);
    }

    #[test]
    fn text_changes_only_as_much_as_it_has_to() {
        assert_eq!(readable(0x1a7f_37ff, &[WHITE], READABLE), 0x1a7f_37ff);
        let comment = readable(0x6272_a4ff, &[0x282a_36ff], READABLE);
        assert!(contrast(comment, 0x282a_36ff) >= READABLE && contrast(comment, 0x282a_36ff) < 4.8);
        assert!(contrast(readable(0xffff_00ff, &[WHITE], READABLE), WHITE) >= READABLE);
    }

    #[test]
    fn see_through_colors_take_on_what_is_below() {
        assert_eq!(over(0xffff_ff80, BLACK), 0x8080_80ff);
        assert_eq!(over(0x1234_56ff, WHITE), 0x1234_56ff);
        assert_eq!(over(0x1234_5600, WHITE), WHITE);
    }
}
