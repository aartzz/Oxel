//! The accent color: what GitHub paints green only because green is its color. Primary
//! buttons and the contribution graph take it. An open pull request, a passed check or an added
//! line keeps its green, because there the green says something.

use super::{
    Palette,
    mix::{BLACK, Lab, READABLE, WHITE, contrast, lighter, readable},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Accent {
    /// The theme's own: GitHub's green, or blue in its themes for color blindness.
    #[default]
    Theme,
    Blue,
    Purple,
    Pink,
    Red,
    Orange,
    Yellow,
    Teal,
    Gray,
    /// One of the user's own, as 0xRRGGBBAA.
    Own(u32),
}

impl Accent {
    /// The ones to choose from.
    pub const ALL: [Self; 9] = [
        Self::Theme,
        Self::Blue,
        Self::Purple,
        Self::Pink,
        Self::Red,
        Self::Orange,
        Self::Yellow,
        Self::Teal,
        Self::Gray,
    ];

    /// As the settings file has it.
    pub fn id(self) -> String {
        match self {
            Self::Theme => "default".into(),
            Self::Own(hex) => format!("#{:06x}", hex >> 8),
            named => named.name().to_lowercase(),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Theme => "The theme's own",
            Self::Blue => "Blue",
            Self::Purple => "Purple",
            Self::Pink => "Pink",
            Self::Red => "Red",
            Self::Orange => "Orange",
            Self::Yellow => "Yellow",
            Self::Teal => "Teal",
            Self::Gray => "Gray",
            Self::Own(_) => "Your own",
        }
    }

    /// Reads a name, or a color such as `#8957e5` or `#85e`.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim().to_lowercase();
        if let Some(digits) = text.strip_prefix('#') {
            if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            let long: String = match digits.len() {
                3 => digits.chars().flat_map(|c| [c, c]).collect(),
                6 => digits.into(),
                _ => return None,
            };
            return u32::from_str_radix(&long, 16).ok().map(|rgb| Self::Own(rgb << 8 | 0xff));
        }
        match &*text {
            "green" => Some(Self::Theme),
            "grey" => Some(Self::Gray),
            name => Self::ALL.into_iter().find(|a| a.id() == name),
        }
    }

    /// The color itself, as this theme has it.
    pub fn color(self, p: &Palette) -> u32 {
        match self {
            Self::Theme => p.button_primary_bg_rest,
            Self::Blue => p.display_blue_bg_emphasis,
            Self::Purple => p.display_purple_bg_emphasis,
            Self::Pink => p.display_pink_bg_emphasis,
            Self::Red => p.display_red_bg_emphasis,
            Self::Orange => p.display_orange_bg_emphasis,
            Self::Yellow => p.display_yellow_bg_emphasis,
            Self::Teal => p.display_teal_bg_emphasis,
            Self::Gray => p.display_gray_bg_emphasis,
            Self::Own(hex) => hex,
        }
    }

    /// A theme with this accent.
    pub fn applied(self, theme: &Palette) -> Palette {
        let mut p = *theme;
        if self != Self::Theme {
            paint(&mut p, self.color(theme));
        }
        p
    }
}

/// Gives a theme's buttons and graph another color.
pub(super) fn paint(p: &mut Palette, accent: u32) {
    // The theme's own choice, else white or black. One of those two always works.
    let text = [p.button_primary_fg_rest, WHITE, BLACK];
    let text = text.into_iter().find(|&text| contrast(text, accent) >= READABLE).unwrap_or(BLACK);
    // GitHub's buttons get lighter in the dark and darker in the light, unless the words would
    // be lost on that or there is no way left to go.
    let toward = if p.dark { 1. } else { -1. };
    let shades = |toward: f32| [0.028, 0.055].map(|by| lighter(accent, by * toward));
    let works = |shades: &[u32; 2]| {
        let moved = (Lab::of(shades[1]).l - Lab::of(accent).l).abs() > 0.03;
        moved && shades.iter().all(|&shade| contrast(text, shade) >= READABLE)
    };
    let [hover, pressed] = Some(shades(toward)).filter(works).unwrap_or_else(|| shades(-toward));
    p.button_primary_bg_rest = accent;
    p.button_primary_bg_hover = hover;
    p.button_primary_bg_active = pressed;
    p.button_primary_fg_rest = text;
    // Only the themes with high contrast have a line around it that can be seen.
    if p.button_primary_border_rest & 0xff == 0xff {
        p.button_primary_border_rest = readable(accent, &[p.bg_default], 7.);
    }
    [
        p.contribution_default_bg_1,
        p.contribution_default_bg_2,
        p.contribution_default_bg_3,
        p.contribution_default_bg_4,
    ] = steps(accent, p);
}

/// Four steps from the page's color to a strong one, as far apart as GitHub's greens. Only the
/// hue comes from the accent, so a very light or dark one works too.
fn steps(accent: u32, p: &Palette) -> [u32; 4] {
    let (page, hue) = (Lab::of(p.bg_default).l, Lab::of(accent));
    let (end, along) = if p.dark { (0.8, [0.23, 0.48, 0.73, 0.97]) } else { (0.44, [0.18, 0.5, 0.68, 1.]) };
    let strength = [0.6, 0.85, 1., 0.9];
    [0, 1, 2, 3].map(|i| {
        let l = page + (end - page) * along[i];
        Lab { l, a: hue.a * strength[i], b: hue.b * strength[i] }.hex()
    })
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::{super::palettes, *};

    /// The named ones, and some that are hard to put text on.
    fn accents() -> impl Iterator<Item = Accent> {
        let own = ["#000", "#fff", "#ffff00", "#0000ff", "#00ff00", "#777777", "#ff6a00", "#1f6feb", "#8957e5"];
        Accent::ALL.into_iter().skip(1).chain(own.map(|hex| Accent::parse(hex).unwrap()))
    }

    #[test]
    fn names_and_colors_are_read() {
        assert_eq!(Accent::parse("Purple"), Some(Accent::Purple));
        assert_eq!(Accent::parse("green"), Some(Accent::Theme));
        assert_eq!(Accent::parse(" #8957E5 "), Some(Accent::Own(0x8957_e5ff)));
        assert_eq!(Accent::parse("#85e"), Some(Accent::Own(0x8855_eeff)));
        for wrong in ["", "#", "#12", "#12345g", "#+12345", "8957e5", "mauve"] {
            assert_eq!(Accent::parse(wrong), None, "{wrong}");
        }
        for accent in accents() {
            assert_eq!(Accent::parse(&accent.id()), Some(accent));
        }
    }

    #[test]
    fn the_default_changes_nothing() {
        for p in palettes() {
            assert_eq!(Accent::default().applied(p), *p);
        }
    }

    #[test]
    fn words_on_a_button_can_be_read() {
        for theme in palettes() {
            for accent in accents() {
                let p = accent.applied(theme);
                for background in [p.button_primary_bg_rest, p.button_primary_bg_hover, p.button_primary_bg_active] {
                    let found = contrast(p.button_primary_fg_rest, background);
                    assert!(found >= READABLE, "{} with {}: {found:.2}", p.id, accent.id());
                }
                assert_ne!(p.button_primary_bg_rest, p.button_primary_bg_active, "{} with {}", p.id, accent.id());
            }
        }
    }

    #[test]
    fn every_step_of_the_graph_stands_out_more() {
        for theme in palettes() {
            for accent in accents() {
                let p = accent.applied(theme);
                let steps = [
                    p.contribution_default_bg_1,
                    p.contribution_default_bg_2,
                    p.contribution_default_bg_3,
                    p.contribution_default_bg_4,
                ];
                let steps = steps.map(|step| contrast(step, p.bg_default));
                assert!(steps.is_sorted_by(|a, b| a * 1.1 < *b), "{} with {}: {steps:?}", p.id, accent.id());
                assert!(steps[0] > 1.08 && steps[3] > 3.5, "{} with {}: {steps:?}", p.id, accent.id());
            }
        }
    }

    #[test]
    fn what_green_says_stays_green() {
        for theme in palettes() {
            let p = Accent::Pink.applied(theme);
            assert_eq!(
                (p.fg_open, p.bg_open_emphasis, p.fg_success, p.bg_success_emphasis, p.diff_blob_addition_line_bg),
                (
                    theme.fg_open,
                    theme.bg_open_emphasis,
                    theme.fg_success,
                    theme.bg_success_emphasis,
                    theme.diff_blob_addition_line_bg
                )
            );
        }
    }
}
