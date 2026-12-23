//! The green squares: one for every day of a year, stronger where more happened.

use std::{cell::Cell, rc::Rc};

use github::profile::{Calendar, Day};
use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Octicon, Palette, color, octicon, time};

use crate::bits::hstack;

/// Room for "Mon", "Wed" and "Fri".
const DAYS_WIDTH: f32 = 32.;
const PAD: f32 = 16.;

#[derive(Default)]
pub struct CalendarView {
    days: Option<Calendar>,
    /// `None` is the last twelve months.
    year: Option<i32>,
    /// Room for the whole box, which the page knows.
    pub width: f32,
    /// Where the squares were drawn last.
    drawn: Rc<Cell<Bounds<Pixels>>>,
    /// Week and weekday under the pointer.
    over: Option<(usize, usize)>,
}

/// Five colors, from nothing to a lot. Green as on github.com, or in the user's accent.
fn levels(p: &Palette) -> [u32; 5] {
    [
        p.contribution_default_bg_0,
        p.contribution_default_bg_1,
        p.contribution_default_bg_2,
        p.contribution_default_bg_3,
        p.contribution_default_bg_4,
    ]
}

/// `12,345`
pub fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn says(day: &Day) -> String {
    let date = time::long_day(&day.date);
    match day.contribution_count {
        0 => format!("No contributions on {date}."),
        1 => format!("1 contribution on {date}."),
        n => format!("{} contributions on {date}.", grouped(n)),
    }
}

/// Which weeks get the name of a month above them. The first one is left out when the next
/// month starts right after it, as the two would overlap.
fn months(weeks: &[github::profile::Week]) -> Vec<(usize, &'static str)> {
    let mut names: Vec<(usize, &'static str)> = vec![];
    for (i, week) in weeks.iter().enumerate() {
        let Some(day) = week.contribution_days.first() else { continue };
        let name = time::short_month(&day.date);
        if names.last().is_none_or(|(_, last)| *last != name) {
            names.push((i, name));
        }
    }
    if names.len() > 1 && names[1].0 - names[0].0 < 3 {
        names.remove(0);
    }
    // A month that has only just begun has no room for its name.
    names.retain(|(i, _)| i + 2 <= weeks.len());
    names
}

impl CalendarView {
    pub fn set(&mut self, days: Option<Calendar>, year: Option<i32>, cx: &mut Context<Self>) {
        // While another year is on its way, the old one stays, so nothing jumps.
        if days.is_some() || self.days.is_none() {
            (self.days, self.year) = (days, year);
        }
        self.over = None;
        cx.notify();
    }

    /// The distance between two squares, and the first week there is room for.
    fn fit(&self, weeks: usize) -> (f32, usize) {
        let room = self.width - 2. * PAD - DAYS_WIDTH - 2.;
        let step = (room / weeks.max(1) as f32).floor().clamp(10., 15.);
        let shown = ((room / step) as usize).min(weeks);
        (step, weeks - shown)
    }
}

impl Render for CalendarView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.palette();
        let shades = levels(&p);
        let empty = Calendar::default();
        let calendar = self.days.as_ref().unwrap_or(&empty);
        let (step, first) = self.fit(calendar.weeks.len().max(53));
        let first = first.min(calendar.weeks.len());
        let size = step - 3.;
        let weeks = &calendar.weeks[first..];
        let total = calendar.total_contributions;
        let when = self.year.map_or("the last year".to_string(), |y| y.to_string());
        let heading = match (&self.days, total) {
            (None, _) => "Contributions".to_string(),
            (_, 1) => format!("1 contribution in {when}"),
            _ => format!("{} contributions in {when}", grouped(total)),
        };

        let small = || div().text_size(px(12.)).line_height(px(15.));
        let names = months(weeks).into_iter().map(|(i, name)| small().absolute().left(px(i as f32 * step)).child(name));
        let weekdays = [(1, "Mon"), (3, "Wed"), (5, "Fri")];
        let weekdays = weekdays
            .map(|(day, name)| small().absolute().left_0().top(px(day as f32 * step + size / 2. - 7.5)).child(name));

        let cells: Vec<_> = weeks
            .iter()
            .enumerate()
            .flat_map(|(w, week)| week.contribution_days.iter().map(move |d| (w, d.weekday as usize, d.level())))
            .collect();
        let line = color(if p.dark { 0xffff_ff0d } else { 0x1f23_280d });
        let over = self.over;
        let ring = color(p.fg_muted);
        let drawn = self.drawn.clone();
        let squares = canvas(
            move |bounds, _, _| drawn.set(bounds),
            move |bounds, (), window, _| {
                for (week, day, level) in cells {
                    let at = bounds.origin + point(px(week as f32 * step), px(day as f32 * step));
                    let cell = Bounds::new(at, gpui_kit::size(px(size), px(size)));
                    let edge = if over == Some((week, day)) { ring } else { line };
                    window.paint_quad(quad(cell, px(2.), color(shades[level]), px(1.), edge, BorderStyle::Solid));
                }
            },
        )
        .size_full();

        let tip = self.over.and_then(|(week, day)| {
            let found = weeks.get(week)?.contribution_days.iter().find(|d| d.weekday as usize == day)?;
            let middle = week as f32 * step + size / 2.;
            // Kept inside the box at both ends.
            let room = weeks.len() as f32 * step;
            let left = (middle - 130.).clamp(-DAYS_WIDTH, (room - 260.).max(-DAYS_WIDTH));
            Some(
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(day as f32 * step - 34.))
                    .w(px(260.))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .px(px(8.))
                            .py(px(4.))
                            .rounded(px(6.))
                            .bg(color(p.bg_emphasis))
                            .text_color(color(p.fg_on_emphasis))
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .child(says(found)),
                    ),
            )
        });

        let legend = shades
            .map(|shade| div().size(px(size.min(11.))).rounded(px(2.)).border_1().border_color(line).bg(color(shade)));
        let grid = div()
            .id("contributions")
            .role(Role::Image)
            .aria_label(heading.clone())
            .relative()
            .h(px(7. * step))
            .w(px(weeks.len() as f32 * step))
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                let at = e.position - this.drawn.get().origin;
                let index = |v: Pixels| (f32::from(v) / step).floor().max(0.) as usize;
                let inside = this.drawn.get().contains(&e.position);
                let over = inside.then(|| (index(at.x), index(at.y).min(6)));
                if over != this.over {
                    this.over = over;
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                if !inside {
                    this.over = None;
                    cx.notify();
                }
            }))
            .child(squares)
            .children(tip);
        div().flex().flex_col().gap(px(8.)).child(div().text_size(px(16.)).child(heading)).child(
            div()
                .w_full()
                .p(px(PAD))
                .rounded(px(6.))
                .border_1()
                .border_color(color(p.border_default))
                .child(div().relative().h(px(20.)).ml(px(DAYS_WIDTH)).children(names))
                .child(
                    div()
                        .flex()
                        .child(div().relative().w(px(DAYS_WIDTH)).h(px(7. * step)).flex_none().children(weekdays))
                        .child(grid),
                )
                .child(
                    hstack(4.)
                        .pt(px(8.))
                        .justify_end()
                        .text_size(px(12.))
                        .text_color(color(p.fg_muted))
                        .when(self.days.is_none(), |d| {
                            d.child(octicon(Octicon::Clock, p.fg_muted)).child("Loading…").child(div().flex_1())
                        })
                        .child(div().pr(px(2.)).child("Less"))
                        .children(legend)
                        .child(div().pl(px(2.)).child("More")),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use github::profile::Week;

    use super::*;

    fn week(date: &str) -> Week {
        Week { contribution_days: vec![Day { date: date.into(), ..Default::default() }] }
    }

    #[test]
    fn groups_digits() {
        assert_eq!([0, 999, 1000, 1_234_567].map(grouped), ["0", "999", "1,000", "1,234,567"]);
    }

    #[test]
    fn says_what_happened_on_a_day() {
        let day = |n| Day { date: "2026-12-23".into(), contribution_count: n, ..Default::default() };
        assert_eq!(says(&day(0)), "No contributions on December 23rd.");
        assert_eq!(says(&day(1)), "1 contribution on December 23rd.");
        assert_eq!(says(&day(1200)), "1,200 contributions on December 23rd.");
    }

    #[test]
    fn names_months_where_there_is_room() {
        let weeks = ["2025-12-28", "2026-01-04", "2026-01-11", "2026-01-18", "2026-02-01", "2026-02-08", "2026-03-01"];
        assert_eq!(months(&weeks.map(week)), [(1, "Jan"), (4, "Feb")]);
        assert_eq!(months(&[]), []);
    }
}
