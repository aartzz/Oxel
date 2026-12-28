//! Charts: lines, bars, stacked areas and heat maps, each of which can also be read as a table.
//!
//! The arrow keys move through the points of a chart that has the focus, and what is at a point is
//! also its name for VoiceOver.

use std::{cell::Cell, ops::Range, rc::Rc};

use gpui_kit::{prelude::*, *};

use crate::{ActiveLook, Button, Octicon, Palette, color, theme::readable};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Lines,
    /// One bar for each point. Several series stand on top of each other.
    Bars,
    /// Areas on top of each other.
    Stacked,
    /// One row of squares for each series.
    Heat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tint {
    Accent,
    Green,
    Red,
    Orange,
    Purple,
    Gray,
    Pink,
    Severe,
}

impl Tint {
    pub const ALL: [Self; 8] =
        [Self::Accent, Self::Green, Self::Red, Self::Orange, Self::Purple, Self::Gray, Self::Pink, Self::Severe];

    /// The color of a line. It can be told from the page in every theme.
    pub fn hex(self, p: &Palette) -> u32 {
        let hex = match self {
            Self::Accent => p.fg_accent,
            Self::Green => p.fg_success,
            Self::Red => p.fg_danger,
            Self::Orange => p.fg_attention,
            Self::Purple => p.fg_done,
            Self::Gray => p.fg_muted,
            Self::Pink => p.fg_sponsors,
            Self::Severe => p.fg_severe,
        };
        readable(hex, &[p.bg_default], 3.)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    pub name: SharedString,
    pub tint: Tint,
    /// One for each label.
    pub values: Vec<f64>,
}

impl Series {
    pub fn new(name: impl Into<SharedString>, tint: Tint, values: Vec<f64>) -> Self {
        Self { name: name.into(), tint, values }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Data {
    pub kind: Kind,
    /// What it shows, for people who can't see it.
    pub name: SharedString,
    /// What the points are, such as "Week of". The head of the table's first column.
    pub axis: SharedString,
    pub labels: Vec<SharedString>,
    pub series: Vec<Series>,
}

impl Data {
    fn len(&self) -> usize {
        self.labels.len()
    }

    /// Everything about a point in one line.
    fn point(&self, i: usize, show: fn(f64) -> String) -> String {
        let values = self.series.iter().filter_map(|s| Some(format!("{} {}", show(*s.values.get(i)?), s.name)));
        format!("{}: {}", self.labels.get(i).cloned().unwrap_or_default(), values.collect::<Vec<_>>().join(", "))
    }

    /// The lowest and the highest value that has to fit.
    fn reach(&self) -> (f64, f64) {
        let stacked = matches!(self.kind, Kind::Stacked | Kind::Bars);
        let mut reach = (0f64, 0f64);
        for i in 0..self.len() {
            let values = self.series.iter().filter_map(|s| s.values.get(i).copied());
            let (below, above) = if stacked {
                values.fold((0., 0.), |(low, high), v| if v < 0. { (low + v, high) } else { (low, high + v) })
            } else {
                values.fold((0., 0.), |(low, high), v| (v.min(low), v.max(high)))
            };
            reach = (reach.0.min(below), reach.1.max(above));
        }
        reach
    }
}

pub enum ChartEvent {
    /// The user clicked a point, or pressed Return on it.
    Picked(usize),
    /// The user dragged over these points. `None` after a double click: everything again.
    Range(Option<Range<usize>>),
}

/// A number as people write it: `1,240`, and `2.5` only where it isn't whole.
pub fn plain(value: f64) -> String {
    if value.fract().abs() > 0.001 && value.abs() < 100. {
        return format!("{value:.1}");
    }
    let digits = format!("{:.0}", value.abs());
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if value < 0. && digits != "0" { format!("−{out}") } else { out }
}

/// Lines across the chart at round numbers, at most five, around everything that has to fit.
fn steps((low, high): (f64, f64)) -> Vec<f64> {
    if !low.is_finite() || !high.is_finite() || low > high {
        return vec![0., 1.];
    }
    let span = (high - low).max(1.);
    if !span.is_finite() {
        return vec![0., 1.];
    }
    let rough = span / 4.;
    let size = 10f64.powf(rough.log10().floor());
    // Half a commit is none.
    let whole = |s: &f64| *s >= rough && s.fract() == 0.;
    let step = [1., 2., 2.5, 5., 10.].map(|n| n * size).into_iter().find(whole).unwrap_or(rough.ceil().max(1.));
    let (first, last) = ((low / step).floor() as i64, ((high / step).ceil() as i64).max(1));
    if last.saturating_sub(first) > 16 {
        return vec![low, high];
    }
    (first..=last).map(|n| n as f64 * step).collect()
}

/// Which points get their label below the chart, so that they don't touch.
fn labelled(points: usize, room: f32, each: f32) -> Vec<usize> {
    let fit = ((room / each) as usize).max(1);
    let every = points.div_ceil(fit).max(1);
    (0..points).step_by(every).collect()
}

const AXIS: f32 = 48.;
const FOOT: f32 = 24.;
const LABEL: f32 = 72.;
const HEAT_ROW: f32 = 22.;

pub struct Chart {
    data: Data,
    show: fn(f64) -> String,
    height: f32,
    /// Whether dragging picks a range.
    ranges: bool,
    clicks: bool,
    table: bool,
    at: Option<usize>,
    /// Where dragging began and where it is.
    drag: Option<(usize, usize)>,
    /// The part of the window that has the points in it, from when it was last drawn.
    plot: Rc<Cell<Bounds<Pixels>>>,
    focus: FocusHandle,
}

impl EventEmitter<ChartEvent> for Chart {}

impl Focusable for Chart {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Chart {
    pub fn new(data: Data, cx: &mut Context<Self>) -> Self {
        Self {
            data,
            show: plain,
            height: 220.,
            ranges: false,
            clicks: false,
            table: false,
            at: None,
            drag: None,
            plot: Rc::default(),
            focus: cx.focus_handle(),
        }
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    /// How values are written, if not as plain numbers.
    pub fn show(mut self, show: fn(f64) -> String) -> Self {
        self.show = show;
        self
    }

    /// Dragging over the chart picks a range of points.
    pub fn ranges(mut self) -> Self {
        self.ranges = true;
        self
    }

    /// A click on a point leads somewhere.
    pub fn clicks(mut self) -> Self {
        self.clicks = true;
        self
    }

    pub fn set(&mut self, data: Data, cx: &mut Context<Self>) {
        if self.data != data {
            self.at = self.at.filter(|i| *i < data.len());
            self.drag = None;
            self.data = data;
            cx.notify();
        }
    }

    pub fn data(&self) -> &Data {
        &self.data
    }

    /// Whether points stand in the middle of a column, as bars do, or at both edges, as a line does.
    fn in_columns(&self) -> bool {
        matches!(self.data.kind, Kind::Bars | Kind::Heat)
    }

    fn fraction(&self, i: usize) -> f32 {
        let n = self.data.len().max(1) as f32;
        if self.in_columns() { (i as f32 + 0.5) / n } else { i as f32 / (n - 1.).max(1.) }
    }

    fn point_at(&self, x: Pixels) -> Option<usize> {
        let (plot, n) = (self.plot.get(), self.data.len());
        if n == 0 || plot.size.width <= px(0.) {
            return None;
        }
        let along = ((x - plot.left()) / plot.size.width).clamp(0., 1.);
        let i = if self.in_columns() { (along * n as f32).floor() } else { (along * (n - 1) as f32).round() };
        Some((i as usize).min(n - 1))
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(last) = self.data.len().checked_sub(1) else { return };
        self.at = Some(match self.at {
            None if by < 0 => last,
            None => 0,
            Some(at) => at.saturating_add_signed(by).min(last),
        });
        cx.notify();
    }

    fn key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        match e.keystroke.key.as_str() {
            "left" => self.step(-1, cx),
            "right" => self.step(1, cx),
            "home" => self.step(isize::MIN, cx),
            "end" => self.step(isize::MAX, cx),
            "enter" if self.clicks => {
                if let Some(at) = self.at {
                    cx.emit(ChartEvent::Picked(at));
                }
            }
            "escape" if self.at.is_some() => {
                self.at = None;
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn legend(&self, p: &Palette) -> Div {
        let row =
            div().flex().flex_wrap().flex_1().min_w_0().gap(px(16.)).text_size(px(12.)).text_color(color(p.fg_muted));
        if self.data.kind == Kind::Heat || self.data.series.len() < 2 {
            return row;
        }
        row.children(self.data.series.iter().map(|s| {
            let dot = div().size(px(8.)).rounded_full().bg(color(s.tint.hex(p)));
            div().flex().items_center().gap(px(6.)).child(dot).child(s.name.clone())
        }))
    }

    fn as_table(&self, p: &Palette) -> AnyElement {
        let cell = |text: String| div().flex_1().min_w_0().text_right().child(text);
        let row = || div().flex().gap(px(12.)).px(px(12.)).py(px(6.));
        let head = row()
            .bg(color(p.bg_muted))
            .font_weight(FontWeight::SEMIBOLD)
            .child(div().flex_1().child(self.data.axis.clone()))
            .children(self.data.series.iter().map(|s| cell(s.name.to_string())));
        let rows = (0..self.data.len()).map(|i| {
            row()
                .border_t_1()
                .border_color(color(p.border_muted))
                .child(div().flex_1().child(self.data.labels[i].clone()))
                .children(
                    self.data.series.iter().map(|s| cell((self.show)(s.values.get(i).copied().unwrap_or_default()))),
                )
        });
        div()
            .id("chart-table")
            .max_h(px(self.height + 80.))
            .overflow_y_scroll()
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .text_size(px(12.))
            .child(head)
            .children(rows)
            .into_any_element()
    }

    /// What is at the point, beside it: at its left once it's past the middle. It's drawn over everything
    /// else, as the box around a chart would cut it off, and stays inside the window.
    fn tip(&self, i: usize, top: f32, p: &Palette) -> Div {
        let along = self.fraction(i);
        let show = self.show;
        let lines = self.data.series.iter().filter_map(|s| {
            let value = show(*s.values.get(i)?);
            let dot = div().flex_none().size(px(8.)).rounded_full().bg(color(s.tint.hex(p)));
            let line = div().flex().items_center().gap(px(6.));
            Some(line.child(dot).child(strong(value)).child(s.name.clone()))
        });
        let tip = div()
            .px(px(10.))
            .py(px(6.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .bg(color(p.overlay_bg))
            .shadow_md()
            .whitespace_nowrap()
            .text_size(px(12.))
            .child(div().text_color(color(p.fg_muted)).child(self.data.labels[i].clone()))
            .children(lines);
        let corner = if along > 0.5 { Anchor::TopRight } else { Anchor::TopLeft };
        let place = anchored().anchor(corner).snap_to_window_with_margin(px(8.)).child(div().px(px(10.)).child(tip));
        div().absolute().top(px(top)).left(relative(along)).child(deferred(place).with_priority(1))
    }

    fn foot(&self, room: f32) -> Div {
        let marks = labelled(self.data.len(), room, LABEL).into_iter().map(|i| {
            let along = self.fraction(i);
            // The first and the last one stay inside.
            let mark = div().absolute().top(px(6.)).w(px(LABEL)).whitespace_nowrap();
            let mark = match along {
                a if a * room < LABEL / 2. => mark.left_0(),
                a if (1. - a) * room < LABEL / 2. => mark.right_0().text_right(),
                a => mark.left(relative(a)).ml(px(-LABEL / 2.)).text_center(),
            };
            mark.child(self.data.labels[i].clone())
        });
        div().relative().h(px(FOOT)).children(marks)
    }

    fn heat(&self, room: f32, p: &'static Palette, cx: &mut Context<Self>) -> Div {
        let most = self.data.reach().1.max(1.);
        let shade = Tint::Green.hex(p);
        let rows = self.data.series.iter().map(|s| {
            let cells = s.values.iter().enumerate().map(|(i, v)| {
                // The smallest number still shows.
                let part = if *v > 0. { 0.18 + 0.82 * (*v / most) as f32 } else { 0. };
                let here = self.at == Some(i);
                div().flex_1().h_full().p(px(1.5)).child(
                    div()
                        .size_full()
                        .rounded(px(2.))
                        .bg(color(p.bg_neutral_muted))
                        .when(part > 0., |d| d.bg(color(shade).opacity(part)))
                        .when(here, |d| d.border_1().border_color(color(p.fg_muted))),
                )
            });
            div()
                .flex()
                .h(px(HEAT_ROW))
                .child(self.axis_text(s.name.clone(), p).line_height(px(HEAT_ROW)))
                .child(div().flex().flex_1().children(cells))
        });
        let plot = self.plot.clone();
        let measure = canvas(move |bounds, _, _| plot.set(bounds), |_, _, _, _| ()).size_full();
        let over = div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(AXIS))
            .right_0()
            .child(measure)
            .children(self.at.map(|i| self.tip(i, self.data.series.len() as f32 * HEAT_ROW + 4., p)));
        div().relative().children(rows).child(self.listen(over, cx)).child(div().pl(px(AXIS)).child(self.foot(room)))
    }

    fn axis_text(&self, text: SharedString, p: &Palette) -> Div {
        div()
            .flex_none()
            .w(px(AXIS))
            .pr(px(8.))
            .text_right()
            .whitespace_nowrap()
            .text_size(px(12.))
            .text_color(color(p.fg_muted))
            .child(text)
    }

    /// Follows the pointer: the point below it, a click on it, and dragging.
    fn listen(&self, el: Div, cx: &mut Context<Self>) -> Stateful<Div> {
        let (ranges, clicks) = (self.ranges, self.clicks);
        el.id("plot")
            .when(clicks || ranges, |d| d.cursor_pointer())
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                let at = this.point_at(e.position.x);
                if let (Some((from, _)), Some(at), true) = (this.drag, at, e.dragging()) {
                    this.drag = Some((from, at));
                }
                if this.at != at {
                    this.at = at;
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                if !inside {
                    this.at = None;
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    if ranges && let Some(at) = this.point_at(e.position.x) {
                        this.drag = Some((at, at));
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up(MouseButton::Left, cx.listener(|this, e, _, cx| this.let_go(e, cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, e, _, cx| this.let_go(e, cx)))
    }

    fn let_go(&mut self, e: &MouseUpEvent, cx: &mut Context<Self>) {
        let dragged = self.drag.take().map(|(a, b)| a.min(b)..a.max(b) + 1);
        match dragged {
            Some(range) if range.len() > 1 => cx.emit(ChartEvent::Range(Some(range))),
            _ if self.ranges && e.click_count > 1 => cx.emit(ChartEvent::Range(None)),
            _ if self.clicks && self.plot.get().contains(&e.position) => {
                if let Some(at) = self.point_at(e.position.x) {
                    cx.emit(ChartEvent::Picked(at));
                }
            }
            _ => {}
        }
        cx.notify();
    }

    fn drawn(&self, room: f32, p: &'static Palette, cx: &mut Context<Self>) -> Div {
        let marks = steps(self.data.reach());
        let (low, high) = (marks[0], marks[marks.len() - 1]);
        let part = move |v: f64| ((high - v) / (high - low)) as f32;
        let show = self.show;
        let names: Vec<_> = marks
            .iter()
            .map(|v| {
                let text = self.axis_text(show(*v).into(), p).absolute().left_0().line_height(px(16.));
                text.top(relative(part(*v))).mt(px(-8.))
            })
            .collect();
        let fractions: Vec<f32> = (0..self.data.len()).map(|i| self.fraction(i)).collect();
        let (kind, series) = (self.data.kind, self.data.series.clone());
        let inks: Vec<Hsla> = series.iter().map(|s| color(s.tint.hex(p))).collect();
        let (rule, zero) = (color(p.border_muted), color(p.border_default));
        let (at, plot) = (self.at, self.plot.clone());
        let picked = self.drag.filter(|(a, b)| a != b).map(|(a, b)| (self.fraction(a.min(b)), self.fraction(a.max(b))));
        let (pick, cursor, page) = (color(p.fg_accent).opacity(0.15), color(p.border_emphasis), color(p.bg_default));
        let paint = canvas(
            move |bounds, _, _| plot.set(bounds),
            move |bounds, (), window, _| {
                let (width, tall) = (bounds.size.width, bounds.size.height);
                let place = |along: f32, v: f64| bounds.origin + point(width * along, tall * part(v));
                for v in &marks {
                    let line = Bounds::new(place(0., *v), size(width, px(1.)));
                    window.paint_quad(fill(line, if *v == 0. { zero } else { rule }));
                }
                if let Some((from, to)) = picked {
                    let area =
                        Bounds::new(bounds.origin + point(width * from, px(0.)), size(width * (to - from), tall));
                    window.paint_quad(fill(area, pick));
                }
                if let Some(at) = at.filter(|_| kind != Kind::Bars) {
                    let line = Bounds::new(place(fractions[at], high), size(px(1.), tall));
                    window.paint_quad(fill(line, cursor));
                }
                let value = |s: &Series, i: usize| s.values.get(i).copied().unwrap_or_default();
                // Where each point's next piece starts, above and below zero.
                let mut stack = vec![(0f64, 0f64); fractions.len()];
                for (s, ink) in series.iter().zip(&inks) {
                    match kind {
                        Kind::Heat => {}
                        Kind::Bars => {
                            let wide = (width / fractions.len().max(1) as f32 * 0.7).max(px(1.));
                            for (i, along) in fractions.iter().enumerate() {
                                let v = value(s, i);
                                let base = if v < 0. { &mut stack[i].0 } else { &mut stack[i].1 };
                                let (from, to) = (*base, *base + v);
                                *base = to;
                                let top = place(*along, from.max(to)) - point(wide / 2., px(0.));
                                let bar =
                                    Bounds::new(top, size(wide, tall * (part(from.min(to)) - part(from.max(to)))));
                                let dim = at.is_some_and(|at| at != i);
                                window.paint_quad(fill(bar, if dim { ink.opacity(0.55) } else { *ink }));
                            }
                        }
                        Kind::Stacked | Kind::Lines => {
                            let below: Vec<f64> = match kind {
                                Kind::Stacked => stack.iter().map(|(_, high)| *high).collect(),
                                _ => vec![0.; fractions.len()],
                            };
                            let tops: Vec<_> =
                                (0..fractions.len()).map(|i| place(fractions[i], below[i] + value(s, i))).collect();
                            for (i, base) in stack.iter_mut().enumerate() {
                                base.1 = below[i] + value(s, i);
                            }
                            let Some(first) = tops.first() else { continue };
                            if tops.len() > 1 {
                                let mut area = PathBuilder::fill();
                                area.move_to(*first);
                                tops[1..].iter().for_each(|p| area.line_to(*p));
                                for (i, along) in fractions.iter().enumerate().rev() {
                                    area.line_to(place(*along, below[i]));
                                }
                                area.close();
                                if let Ok(area) = area.build() {
                                    window
                                        .paint_path(area, ink.opacity(if kind == Kind::Stacked { 0.35 } else { 0.1 }));
                                }
                                let mut line = PathBuilder::stroke(px(2.));
                                line.move_to(*first);
                                tops[1..].iter().for_each(|p| line.line_to(*p));
                                if let Ok(line) = line.build() {
                                    window.paint_path(line, *ink);
                                }
                            }
                            // One point alone is no line.
                            for i in at.into_iter().chain((tops.len() == 1).then_some(0)) {
                                let dot = |r: f32| Bounds::centered_at(tops[i], size(px(r * 2.), px(r * 2.)));
                                window.paint_quad(fill(dot(5.), page).corner_radii(px(5.)));
                                window.paint_quad(fill(dot(4.), *ink).corner_radii(px(4.)));
                            }
                        }
                    }
                }
            },
        )
        .size_full();
        let plot = div().relative().size_full().child(paint).children(self.at.map(|i| self.tip(i, 4., p)));
        div()
            .child(
                div()
                    .flex()
                    .h(px(self.height))
                    .pt(px(8.))
                    .child(div().relative().flex_none().w(px(AXIS)).h_full().children(names))
                    .child(div().flex_1().min_w_0().h_full().child(self.listen(plot, cx))),
            )
            .child(div().pl(px(AXIS)).child(self.foot(room)))
    }
}

impl Render for Chart {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let known = f32::from(self.plot.get().size.width);
        // Before it was drawn once, a guess.
        let room = if known > 0. { known } else { f32::from(window.viewport_size().width) / 2. };
        let name = match self.at {
            Some(i) => self.data.point(i, self.show),
            None => format!("{}. Chart with {} points", self.data.name, self.data.len()),
        };
        let table = self.table;
        let switch = Button::new("chart-as-table")
            .xsmall()
            .flex_none()
            .icon(if table { Octicon::Graph } else { Octicon::Table })
            .label(if table { "Show the chart" } else { "Show as a table" })
            .on_click(cx.listener(|this, _, _, cx| {
                this.table = !this.table;
                cx.notify();
            }));
        let body = if table {
            self.as_table(p)
        } else {
            let drawn = if self.data.kind == Kind::Heat { self.heat(room, p, cx) } else { self.drawn(room, p, cx) };
            drawn
                .id("chart")
                .role(Role::Image)
                .aria_label(name)
                .track_focus(&self.focus)
                .tab_index(0)
                .rounded(px(6.))
                .border_1()
                .border_color(transparent_black())
                .focus_visible(|s| s.border_color(color(p.fg_accent)))
                .text_size(px(12.))
                .text_color(color(p.fg_muted))
                .on_key_down(cx.listener(Self::key))
                .into_any_element()
        };
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().flex().items_center().gap(px(12.)).child(self.legend(p)).child(switch))
            .child(body)
    }
}

fn strong(text: String) -> Div {
    div().font_weight(FontWeight::SEMIBOLD).child(text)
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;
    use crate::theme::{contrast, palettes};

    #[test]
    fn steps_are_round_and_hold_everything() {
        assert_eq!(steps((0., 0.)), [0., 1.]);
        assert_eq!(steps((0., 3.)), [0., 1., 2., 3.]);
        assert_eq!(steps((0., 10.)), [0., 5., 10.]);
        assert_eq!(steps((0., 37.)), [0., 10., 20., 30., 40.]);
        assert_eq!(steps((-410., 960.)), [-500., 0., 500., 1000.]);
        for high in [1., 7., 99., 101., 12_345.] {
            let marks = steps((0., high));
            assert!(marks.len() <= 6 && *marks.last().unwrap() >= high, "{high}: {marks:?}");
        }
    }

    #[test]
    fn numbers_are_written_out() {
        let shown = [0., 7., 2.5, 1240., -31_000., 1_234_567., 250.4].map(plain);
        assert_eq!(shown, ["0", "7", "2.5", "1,240", "−31,000", "1,234,567", "250"]);
    }

    #[test]
    fn stacks_reach_as_high_as_their_sum() {
        let series = |tint, values| Series::new("x", tint, values);
        let mut data = Data {
            labels: vec!["a".into(), "b".into()],
            series: vec![series(Tint::Green, vec![1., 4.]), series(Tint::Red, vec![-2., 3.])],
            ..Default::default()
        };
        assert_eq!(data.reach(), (-2., 4.));
        data.kind = Kind::Stacked;
        assert_eq!(data.reach(), (-2., 7.));
        assert_eq!(data.point(1, plain), "b: 4 x, 3 x");
    }

    #[test]
    fn labels_keep_apart() {
        assert_eq!(labelled(4, 400., 72.), [0, 1, 2, 3]);
        assert_eq!(labelled(52, 400., 72.), [0, 11, 22, 33, 44]);
        assert_eq!(labelled(0, 400., 72.), Vec::<usize>::new());
    }

    #[test]
    fn lines_can_be_told_from_the_page_in_every_theme() {
        for p in palettes() {
            for tint in Tint::ALL {
                assert!(contrast(tint.hex(p), p.bg_default) >= 3., "{tint:?} in {}", p.id);
            }
        }
    }
}
