//! The styles of the contribution graph. All that sets one apart from another is in [`STYLES`],
//! so the graph on a profile and the preview in the settings only draw what stands there.

use gpui_kit::{prelude::*, *};
use settings::Graph;
use ui::{Accent, Octicon, Palette, color, octicon, time};

use github::profile::Day;

use super::calendar::grouped;

pub struct GraphStyle {
    pub id: Graph,
    /// As the settings file has it.
    pub key: &'static str,
    pub name: &'static str,
    /// Five colors, from nothing to a lot.
    pub shades: fn(&Palette, Accent) -> [u32; 5],
    /// Which of them a day gets, from its contributions and the level GitHub gives it.
    pub level: fn(u64, usize) -> usize,
    pub gap: f32,
    /// The side of a square. It grows with the room.
    pub smallest: f32,
    pub largest: f32,
    /// Whether weeks without room can be scrolled to. Else the oldest ones are left out.
    pub scrolls: bool,
    pub corner: f32,
    /// A thin line around every square.
    pub line: bool,
    /// Around the day under the pointer.
    pub ring: f32,
    /// Where "Less" to "More" stands, and what its squares say.
    pub legend_left: bool,
    pub ranges: Option<[&'static str; 5]>,
    /// What happened on a day, and when, if that gets a line of its own.
    pub says: fn(&Day) -> (String, Option<String>),
}

pub static STYLES: [GraphStyle; 2] = [
    GraphStyle {
        id: Graph::Github,
        key: "github",
        name: "GitHub",
        shades: |p, _| own_steps(p),
        level: |_, level| level,
        gap: 3.,
        smallest: 7.,
        largest: 12.,
        scrolls: false,
        corner: 2.,
        line: true,
        ring: 1.,
        legend_left: false,
        ranges: None,
        says: |day| {
            let date = time::long_day(&day.date);
            let what = match day.contribution_count {
                0 => format!("No contributions on {date}."),
                1 => format!("1 contribution on {date}."),
                n => format!("{} contributions on {date}.", grouped(n)),
            };
            (what, None)
        },
    },
    GraphStyle {
        id: Graph::Gitlab,
        key: "gitlab",
        name: "GitLab",
        shades: gitlab_shades,
        level: |count, _| match count {
            0 => 0,
            1..=9 => 1,
            10..=19 => 2,
            20..=29 => 3,
            _ => 4,
        },
        gap: 4.,
        smallest: 15.,
        largest: 20.,
        scrolls: true,
        corner: 2.,
        line: false,
        ring: 2.,
        legend_left: true,
        ranges: Some([
            "No contributions",
            "1-9 contributions",
            "10-19 contributions",
            "20-29 contributions",
            "30+ contributions",
        ]),
        says: |day| {
            let what = match day.contribution_count {
                0 => "No contributions".into(),
                1 => "1 contribution".into(),
                n => format!("{} contributions", grouped(n)),
            };
            (what, Some(weekday_and_date(day)))
        },
    },
];

pub fn style(graph: Graph) -> &'static GraphStyle {
    STYLES.iter().find(|style| style.id == graph).unwrap_or(&STYLES[0])
}

/// The theme's, or those of the accent that was put on it.
fn own_steps(p: &Palette) -> [u32; 5] {
    [
        p.contribution_default_bg_0,
        p.contribution_default_bg_1,
        p.contribution_default_bg_2,
        p.contribution_default_bg_3,
        p.contribution_default_bg_4,
    ]
}

/// GitLab's orange, or its colors for an accent that it has too. They get lighter toward "a lot"
/// in the dark.
fn gitlab_shades(p: &Palette, accent: Accent) -> [u32; 5] {
    let own = own_steps(p);
    let mut steps = match accent {
        Accent::Theme => [0xf7b9_51ff, 0xe95f_21ff, 0xb340_13ff, 0x7d2d_0eff],
        Accent::Purple => [0xc9be_efff, 0x927c_d7ff, 0x6a54_c0ff, 0x4836_98ff],
        Accent::Blue => [0x9dc8_f2ff, 0x3f8e_ddff, 0x2566_b5ff, 0x2545_81ff],
        Accent::Red => [0xffaf_b8ff, 0xf151_68ff, 0xc520_42ff, 0x891c_2fff],
        Accent::Gray => [0xc1bf_beff, 0x8a88_88ff, 0x6461_63ff, 0x3a38_3dff],
        _ => return own,
    };
    if p.dark {
        steps.reverse();
    }
    // GitLab's gray for nothing is made for its own two themes.
    let nothing = match p.id {
        "light" => 0xeceb_eaff,
        "dark" => 0x2827_2dff,
        _ => own[0],
    };
    [nothing, steps[0], steps[1], steps[2], steps[3]]
}

/// `Wednesday, Dec 23, 2026`
fn weekday_and_date(day: &Day) -> String {
    const NAMES: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    let name = NAMES[day.weekday as usize % 7];
    let year = day.date.get(..4).unwrap_or_default();
    let number = day.date.get(8..10).unwrap_or_default().trim_start_matches('0');
    format!("{name}, {} {number}, {year}", time::short_month(&day.date))
}

/// Draws squares for `(week, weekday, level)`.
pub struct Squares {
    pub style: &'static GraphStyle,
    pub shades: [u32; 5],
    pub size: f32,
    /// The day under the pointer, and the color of its ring.
    pub over: Option<(usize, usize)>,
    pub ring: Hsla,
    /// The day clicked to filter activity, and the color of its outline.
    pub selected: Option<(usize, usize)>,
    pub selected_ring: Hsla,
    pub dark: bool,
}

impl Squares {
    pub fn paint(&self, origin: Point<Pixels>, days: &[(usize, usize, usize)], window: &mut Window) {
        let step = self.size + self.style.gap;
        for &(week, day, level) in days {
            let at = origin + point(px(week as f32 * step), px(day as f32 * step));
            let cell = Bounds::new(at, gpui_kit::size(px(self.size), px(self.size)));
            let (wide, edge) = match () {
                () if self.selected == Some((week, day)) => (2., self.selected_ring),
                () if self.over == Some((week, day)) => (self.style.ring, self.ring),
                () if self.style.line => (1., line(self.dark)),
                () => (0., transparent_black()),
            };
            let fill = color(self.shades[level]);
            window.paint_quad(quad(cell, px(self.style.corner), fill, px(wide), edge, BorderStyle::Solid));
        }
    }
}

/// The line that sets a square apart from a page of nearly its color.
fn line(dark: bool) -> Hsla {
    color(if dark { 0xffff_ff0d } else { 0x1f23_280d })
}

/// One of the squares outside of the graph: in the legend, and for a style to choose.
pub fn square(style: &GraphStyle, shade: u32, size: f32, dark: bool) -> Div {
    div()
        .flex_none()
        .size(px(size))
        .rounded(px(style.corner))
        .when(style.line, |d| d.border_1().border_color(line(dark)))
        .bg(color(shade))
}

/// Weeks of nobody, for the preview: enough of them to tell the styles apart.
pub fn sample(style: &'static GraphStyle, p: &Palette, accent: Accent, room: f32) -> Div {
    // As much larger than another style's as they are on a profile.
    let size = (style.smallest * 0.25 + 7.).round();
    let step = size + style.gap;
    let weeks = ((room + style.gap) / step) as usize;
    let days: Vec<_> = (0..weeks * 7)
        .map(|i| {
            let (count, level) = made_up(i);
            (i / 7, i % 7, (style.level)(count, level))
        })
        .collect();
    let squares = Squares {
        style,
        shades: (style.shades)(p, accent),
        size,
        over: None,
        ring: transparent_black(),
        selected: None,
        selected_ring: transparent_black(),
        dark: p.dark,
    };
    div()
        .flex_none()
        .h(px(7. * step - style.gap))
        .child(canvas(|_, _, _| (), move |at, (), window, _| squares.paint(at.origin, &days, window)).size_full())
}

/// Contributions on a day and GitHub's level for them: busy weeks, quiet ones and free weekends.
fn made_up(day: usize) -> (u64, usize) {
    let mixed = (day as u64 + 3).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let noise = (mixed ^ mixed >> 29).wrapping_mul(0xbf58_476d_1ce4_e5b9) >> 40;
    let quiet = (day / 7 * 5) % 11 >= 7 || matches!(day % 7, 0 | 6);
    let count = if quiet { (noise % 14).saturating_sub(8) } else { (noise % 50).saturating_sub(12) };
    let level = match count {
        0 => 0,
        1..=7 => 1,
        8..=16 => 2,
        17..=27 => 3,
        _ => 4,
    };
    (count, level)
}

/// Shown while the days are on their way.
pub fn loading(p: &Palette) -> [AnyElement; 2] {
    [octicon(Octicon::Clock, p.fg_muted).into_any_element(), "Loading…".into_any_element()]
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;
    use ui::theme;

    use super::*;

    fn day(count: u64) -> Day {
        Day { date: "2026-12-23".into(), contribution_count: count, weekday: 3, ..Default::default() }
    }

    #[test]
    fn github_says_what_happened_in_a_sentence() {
        let says = |n| (style(Graph::Github).says)(&day(n));
        assert_eq!(says(0), ("No contributions on December 23rd.".into(), None));
        assert_eq!(says(1), ("1 contribution on December 23rd.".into(), None));
        assert_eq!(says(1200), ("1,200 contributions on December 23rd.".into(), None));
    }

    #[test]
    fn gitlab_says_it_in_two_lines() {
        let says = |n| (style(Graph::Gitlab).says)(&day(n));
        let date = Some("Wednesday, Dec 23, 2026".to_string());
        assert_eq!(says(0), ("No contributions".into(), date.clone()));
        assert_eq!(says(1), ("1 contribution".into(), date.clone()));
        assert_eq!(says(1200), ("1,200 contributions".into(), date));
    }

    #[test]
    fn gitlab_goes_by_the_count_and_github_by_its_own_level() {
        let counts = [0, 1, 9, 10, 19, 20, 29, 30, 500];
        assert_eq!(counts.map(|n| (style(Graph::Gitlab).level)(n, 0)), [0, 1, 1, 2, 2, 3, 3, 4, 4]);
        assert_eq!([0, 1, 2, 3, 4].map(|level| (style(Graph::Github).level)(500, level)), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn gitlab_keeps_the_promise_of_the_accent() {
        let shades = |id, accent: Accent| {
            let p = accent.applied(theme::palette(id).unwrap(), false);
            ((style(Graph::Gitlab).shades)(&p, accent), p)
        };
        assert_eq!(shades("light", Accent::Theme).0, [0xeceb_eaff, 0xf7b9_51ff, 0xe95f_21ff, 0xb340_13ff, 0x7d2d_0eff]);
        assert_eq!(shades("dark", Accent::Theme).0, [0x2827_2dff, 0x7d2d_0eff, 0xb340_13ff, 0xe95f_21ff, 0xf7b9_51ff]);
        assert_eq!(shades("light", Accent::Blue).0[1], 0x9dc8_f2ff);
        assert_eq!(shades("dark", Accent::Blue).0[1], 0x2545_81ff);
        // A color that GitLab doesn't have: the steps that GitHub's style takes too.
        let (teal, p) = shades("light", Accent::Teal);
        assert_eq!(teal, own_steps(&p));
        for p in theme::palettes() {
            let nothing = shades(p.id, Accent::Theme).0[0];
            assert!(is_plain(p.id) || nothing == p.contribution_default_bg_0, "{}", p.id);
        }
    }

    fn is_plain(id: &str) -> bool {
        matches!(id, "light" | "dark")
    }

    #[test]
    fn every_style_has_its_place_in_the_table() {
        for one in &STYLES {
            assert_eq!(style(one.id).key, one.key);
            let (read, problems) = settings::Settings::parse(&format!("[theme]\ngraph = \"{}\"", one.key));
            assert!(problems.is_empty() && read.theme.graph == one.id, "{}", one.key);
        }
    }
}
