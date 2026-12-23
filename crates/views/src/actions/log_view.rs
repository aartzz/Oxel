//! The log of one job: its steps, folded output, search, and terminal colors.

use std::{collections::HashSet, ops::Range, rc::Rc, sync::Arc};

use github::actions::Job;
use gpui_kit::{prelude::*, *};
use ui::{
    ActiveLook, Button, ButtonVariants, DropdownMenu, Input, InputEvent, InputState, Octicon, Palette, PopupMenuItem,
    RichText, Scrollbar, Sizable, Spinner, TextBetween, color, keep_selection, octicon, time,
};

use super::{
    log::{Ink, Kind, Log, Paint, links, spans},
    look, seconds,
};
use crate::{
    bits::{hstack, icon_button},
    open_link,
};

/// Longer lines are cut when drawn. Copying takes all of them.
const MAX_LINE: usize = 5_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Step(usize),
    Line(usize, usize),
    /// The step printed nothing.
    Empty(usize),
}

pub struct LogView {
    account: u64,
    job: Job,
    log: Option<Arc<Log>>,
    reading: Option<Task<()>>,
    /// Numbers of the unfolded steps.
    open: HashSet<u64>,
    /// First lines of the unfolded groups.
    groups: HashSet<usize>,
    rows: Vec<Row>,
    list: ListState,
    times: bool,
    find: Entity<InputState>,
    found: Vec<usize>,
    current: usize,
    finding: Option<Task<()>>,
}

fn ink(ink: Ink, p: &Palette) -> u32 {
    // github.com's terminal colors, for dark and light.
    const DARK: [u32; 16] = [
        0x484f58, 0xff7b72, 0x3fb950, 0xd29922, 0x58a6ff, 0xbc8cff, 0x39c5cf, 0xb1bac4, 0x6e7681, 0xffa198, 0x56d364,
        0xe3b341, 0x79c0ff, 0xd2a8ff, 0x56d4dd, 0xffffff,
    ];
    const LIGHT: [u32; 16] = [
        0x24292f, 0xcf222e, 0x116329, 0x4d2d00, 0x0969da, 0x8250df, 0x1b7c83, 0x6e7781, 0x57606a, 0xa40e26, 0x1a7f37,
        0x633c01, 0x218bff, 0xa475f9, 0x3192aa, 0x8c959f,
    ];
    let rgb = match ink {
        Ink::Named(n) => (if p.dark { DARK } else { LIGHT })[usize::from(n) % 16],
        Ink::Rgb(rgb) => rgb,
    };
    rgb << 8 | 0xff
}

/// A line as it is drawn, with the colors its program asked for.
fn shown(log: &Log, line: usize) -> (String, Vec<(Range<usize>, Paint)>) {
    let raw = log.text(line);
    let (mut text, mut painted) = spans(&raw[..raw.floor_char_boundary(MAX_LINE)]);
    if raw.len() > MAX_LINE {
        text.push('…');
    }
    let label = match log.lines[line].kind {
        Kind::Error => "Error: ",
        Kind::Warning => "Warning: ",
        Kind::Notice => "Notice: ",
        _ => "",
    };
    if !label.is_empty() {
        text.insert_str(0, label);
        painted.iter_mut().for_each(|(r, _)| *r = r.start + label.len()..r.end + label.len());
    }
    (text, painted)
}

impl LogView {
    pub fn new(account: u64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let find = cx.new(|cx| InputState::new(window, cx).placeholder("Search log"));
        cx.subscribe_in(&find, window, |this, _, event: &InputEvent, _, cx| match event {
            InputEvent::Change => this.search(cx),
            InputEvent::PressEnter { shift, .. } => this.step_find(!*shift, cx),
            _ => {}
        })
        .detach();
        Self {
            account,
            job: Job::default(),
            log: None,
            reading: None,
            open: HashSet::new(),
            groups: HashSet::new(),
            rows: vec![],
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            times: false,
            find,
            found: vec![],
            current: 0,
            finding: None,
        }
    }

    /// Shows a job. `text` is its log, once there is one.
    pub fn show(&mut self, job: &Job, text: impl FnOnce() -> Option<String>, cx: &mut Context<Self>) {
        if self.job.id != job.id {
            (self.log, self.reading, self.finding) = (None, None, None);
            self.open.clear();
            self.groups.clear();
            self.found.clear();
            self.rows.clear();
            self.list.reset(0);
        }
        if self.job != *job {
            self.job = job.clone();
            self.arrange(cx);
        }
        if self.log.is_none()
            && self.reading.is_none()
            && let Some(text) = text()
        {
            let steps = job.steps.clone();
            let work = cx.background_spawn(async move { Log::parse(text, &steps) });
            self.reading = Some(cx.spawn(async move |this, cx| {
                let log = Arc::new(work.await);
                let _ = this.update(cx, |this, cx| {
                    this.reading = None;
                    this.log = Some(log);
                    // What went wrong is what people come for.
                    let failed = this.job.steps.iter().position(|s| s.conclusion.as_deref() == Some("failure"));
                    let error = failed.and_then(|step| {
                        this.open.insert(this.job.steps[step].number);
                        let log = this.log.as_ref()?;
                        log.steps[step].clone().find(|i| log.lines[*i].kind == Kind::Error)
                    });
                    this.arrange(cx);
                    if let Some(line) = error {
                        this.go_to(line, 12, cx);
                    }
                    if !this.find.read(cx).value().is_empty() {
                        this.search(cx);
                    }
                });
            }));
        }
    }

    pub fn focus_find(&self, window: &mut Window, cx: &mut App) {
        self.find.read(cx).focus_handle(cx).focus(window, cx);
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let mut rows = Vec::new();
        for (s, step) in self.job.steps.iter().enumerate() {
            rows.push(Row::Step(s));
            let Some(log) = self.log.as_ref().filter(|_| self.open.contains(&step.number)) else { continue };
            let lines = log.steps.get(s).cloned().unwrap_or_default();
            if lines.is_empty() {
                rows.push(Row::Empty(s));
            }
            let shown = |i: &usize| log.lines[*i].group.is_none_or(|g| self.groups.contains(&(g as usize)));
            rows.extend(lines.filter(shown).map(|i| Row::Line(s, i)));
        }
        let same = self.rows.iter().zip(&rows).take_while(|(a, b)| a == b).count();
        let max = self.rows.len().min(rows.len()) - same;
        let tail = self.rows.iter().rev().zip(rows.iter().rev()).take(max).take_while(|(a, b)| a == b).count();
        self.list.splice(same..self.rows.len() - tail, rows.len() - tail - same);
        self.rows = rows;
        cx.notify();
    }

    fn toggle_step(&mut self, number: u64, cx: &mut Context<Self>) {
        if !self.open.remove(&number) {
            self.open.insert(number);
        }
        self.arrange(cx);
    }

    fn toggle_group(&mut self, head: usize, cx: &mut Context<Self>) {
        if !self.groups.remove(&head) {
            self.groups.insert(head);
        }
        self.arrange(cx);
    }

    fn unfold_all(&mut self, on: bool, cx: &mut Context<Self>) {
        self.open.clear();
        self.groups.clear();
        if on {
            self.open.extend(self.job.steps.iter().map(|s| s.number));
        }
        self.arrange(cx);
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let needle = self.find.read(cx).value().to_string();
        let Some(log) = self.log.clone().filter(|_| !needle.is_empty()) else {
            (self.found, self.finding) = (vec![], None);
            cx.notify();
            return;
        };
        let work = cx.background_spawn(async move { log.find(&needle) });
        self.finding = Some(cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                (this.found, this.current, this.finding) = (found, 0, None);
                this.go_to_found(cx);
            });
        }));
    }

    fn step_find(&mut self, forward: bool, cx: &mut Context<Self>) {
        let count = self.found.len();
        if count > 0 {
            self.current = (self.current + if forward { 1 } else { count - 1 }) % count;
            self.go_to_found(cx);
        }
    }

    fn go_to_found(&mut self, cx: &mut Context<Self>) {
        if let Some(&line) = self.found.get(self.current) {
            self.go_to(line, 4, cx);
        }
        cx.notify();
    }

    /// Unfolds what hides a line and scrolls there. `above` lines before it stay in sight.
    fn go_to(&mut self, line: usize, above: usize, cx: &mut Context<Self>) {
        let Some(log) = &self.log else { return };
        let Some(step) = log.steps.iter().position(|r| r.contains(&line)) else { return };
        if let Some(group) = log.lines[line].group {
            self.groups.insert(group as usize);
        }
        if let Some(step) = self.job.steps.get(step) {
            self.open.insert(step.number);
        }
        self.arrange(cx);
        if let Some(row) = self.rows.iter().position(|r| *r == Row::Line(step, line)) {
            self.list.scroll_to(ListOffset { item_ix: row.saturating_sub(above), offset_in_item: px(0.) });
        }
    }

    fn step_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let step = &self.job.steps[index];
        let (icon, tint, state) = look(&step.status, step.conclusion.as_deref(), p);
        let open = self.open.contains(&step.number);
        let has_log = self.log.is_some() && step.conclusion.as_deref() != Some("skipped");
        let number = step.number;
        let took = seconds(step.started_at.as_deref(), step.completed_at.as_deref(), step.status == "completed");
        hstack(8.)
            .id(("log-step", index))
            .role(Role::Button)
            .aria_label(format!("{}: {state}", step.name))
            .h(px(36.))
            .px(px(8.))
            .rounded(px(6.))
            .when(open && has_log, |d| d.bg(color(p.bg_neutral_muted)))
            .when(has_log, |d| {
                d.aria_expanded(open)
                    .cursor_pointer()
                    .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_step(number, cx)))
            })
            .child(div().size(px(14.)).flex_none().when(has_log, |d| {
                let chevron = if open { Octicon::ChevronDown } else { Octicon::ChevronRight };
                d.child(octicon(chevron, p.fg_muted).size(px(14.)))
            }))
            .child(octicon(icon, tint))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.))
                    .when(!has_log, |d| d.text_color(color(p.fg_muted)))
                    .child(step.name.clone()),
            )
            .children(took.filter(|_| step.conclusion.as_deref() != Some("skipped")).map(|s| {
                let code = cx.look().code_font.clone();
                div()
                    .flex_none()
                    .font_family(code)
                    .text_size(px(12.))
                    .text_color(color(p.fg_muted))
                    .child(time::took(s))
            }))
            .map(|row| div().w_full().px(px(8.)).child(row))
            .into_any_element()
    }

    /// Where the search text is in a line as drawn.
    fn hits(&self, text: &str, cx: &App) -> Vec<Range<usize>> {
        let needle = self.find.read(cx).value().to_lowercase();
        let lower = text.to_lowercase();
        // Some letters change length in lower case. Then the line is found but not marked.
        if needle.is_empty() || lower.len() != text.len() {
            return vec![];
        }
        let whole = |r: &Range<usize>| text.is_char_boundary(r.start) && text.is_char_boundary(r.end);
        lower.match_indices(&needle).map(|(i, m)| i..i + m.len()).filter(whole).collect()
    }

    fn line_row(&self, step: usize, line: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(log) = &self.log else { return div().into_any_element() };
        let (p, look) = (cx.palette(), cx.look().clone());
        let info = &log.lines[line];
        let (text, painted) = shown(log, line);
        let (tint, ground) = match info.kind {
            Kind::Error => (Some(p.fg_danger), Some(p.bg_danger_muted)),
            Kind::Warning => (Some(p.fg_attention), Some(p.bg_attention_muted)),
            Kind::Notice => (Some(p.fg_accent), None),
            Kind::Debug => (Some(p.fg_done), None),
            Kind::Command => (Some(p.fg_accent), None),
            Kind::Plain | Kind::Group => (None, None),
        };
        let colors = painted.into_iter().map(|(range, paint)| {
            let style = HighlightStyle {
                color: paint.ink.map(|i| color(ink(i, p))),
                background_color: paint.ground.map(|i| color(ink(i, p))),
                font_weight: paint.bold.then_some(FontWeight::BOLD),
                font_style: paint.italic.then_some(FontStyle::Italic),
                underline: paint.underline.then(|| UnderlineStyle { thickness: px(1.), ..Default::default() }),
                fade_out: paint.dim.then_some(0.35),
                ..Default::default()
            };
            (range, style)
        });
        let mark = |range| {
            let style = HighlightStyle { background_color: Some(color(p.bg_attention_emphasis)), ..Default::default() };
            (range, style)
        };
        let hits = self.hits(&text, cx).into_iter().map(mark);
        let addresses = links(&text);
        let underlined = addresses.iter().map(|range| {
            let underline = Some(UnderlineStyle { thickness: px(1.), ..Default::default() });
            (range.clone(), HighlightStyle { underline, ..Default::default() })
        });
        let marks: Vec<_> =
            combine_highlights(combine_highlights(colors, underlined).collect::<Vec<_>>(), hits).collect();
        let urls = addresses.into_iter().map(|r| (r.clone(), SharedString::from(text[r].to_string()))).collect();
        let account = self.account;
        let text = SharedString::from(text);
        let rich = RichText {
            id: ("log-text", line).into(),
            order: line as u64,
            styled: StyledText::new(text.clone()).with_highlights(marks),
            links: urls,
            text,
            code: vec![],
            on_link: Rc::new(move |url, background, _, cx| open_link(account, url, background, cx)),
        };
        let current = self.found.get(self.current) == Some(&line);
        let ground = if current { Some(p.bg_accent_muted) } else { ground };
        let is_group = info.kind == Kind::Group;
        let open = self.groups.contains(&line);
        let number = line - log.steps[step].start + 1;
        let row = div()
            .id(("log-line", line))
            .w_full()
            .flex()
            .items_start()
            .pr(px(16.))
            .font_family(look.code_font.clone())
            .text_size(px(12.))
            .line_height(px(20.))
            .when_some(ground, |d, ground| d.bg(color(ground)))
            .child(
                div()
                    .flex_none()
                    .w(px(64.))
                    .pr(px(12.))
                    .text_right()
                    .text_color(color(p.fg_muted))
                    .child(number.to_string()),
            )
            .when(self.times, |d| {
                let clock = log.clock(line).unwrap_or_default().to_string();
                d.child(div().flex_none().w(px(72.)).text_color(color(p.fg_muted)).child(clock))
            })
            .child(div().flex_none().w(px(16.)).pt(px(4.)).when(is_group, |d| {
                let chevron = if open { Octicon::ChevronDown } else { Octicon::ChevronRight };
                d.child(octicon(chevron, p.fg_muted).size(px(12.)))
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(info.group.is_some(), |d| d.pl(px(16.)))
                    .when_some(tint, |d, tint| d.text_color(color(tint)))
                    .child(rich),
            );
        if !is_group {
            return row.into_any_element();
        }
        row.role(Role::Button)
            .aria_label("Fold output")
            .aria_expanded(open)
            .cursor_pointer()
            .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_group(line, cx)))
            .into_any_element()
    }

    fn row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        match self.rows.get(index) {
            Some(Row::Step(step)) if *step < self.job.steps.len() => self.step_row(*step, cx),
            Some(Row::Line(step, line)) => self.line_row(*step, *line, cx),
            Some(Row::Empty(_)) => div()
                .pl(px(64.))
                .py(px(6.))
                .text_size(px(12.))
                .text_color(color(cx.palette().fg_muted))
                .child("This step printed nothing.")
                .into_any_element(),
            _ => div().into_any_element(),
        }
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let searching = !self.find.read(cx).value().is_empty();
        let count = if self.finding.is_some() {
            "…".to_string()
        } else if self.found.is_empty() {
            "0 matches".into()
        } else {
            format!("{} of {}", self.current + 1, self.found.len())
        };
        let (view, times) = (cx.weak_entity(), self.times);
        let more = Button::new("log-more")
            .small()
            .ghost()
            .icon(Octicon::Gear)
            .accessibility_label("Log options")
            .dropdown_menu(move |menu, _, _| {
                let item = |label: &'static str, act: fn(&mut Self, &mut Context<Self>)| {
                    let view = view.clone();
                    PopupMenuItem::new(label).on_click(move |_, _, cx| {
                        let _ = view.update(cx, act);
                    })
                };
                menu.item(
                    item("Show timestamps", |this, cx| {
                        this.times = !this.times;
                        this.list.remeasure();
                        cx.notify();
                    })
                    .checked(times),
                )
                .separator()
                .item(item("Unfold all steps", |this, cx| this.unfold_all(true, cx)))
                .item(item("Fold all steps", |this, cx| this.unfold_all(false, cx)))
                .separator()
                .item(item("Copy the whole log", |this, cx| {
                    if let Some(log) = &this.log {
                        cx.write_to_clipboard(ClipboardItem::new_string(log.copy(0..log.lines.len())));
                    }
                }))
            });
        hstack(6.)
            .flex_none()
            .px(px(16.))
            .py(px(8.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(
                div().w(px(280.)).child(
                    Input::new(&self.find)
                        .small()
                        .prefix(octicon(Octicon::Search, p.fg_muted))
                        .aria_label("Search log")
                        .cleanable(true),
                ),
            )
            .when(searching, |d| {
                d.child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(count))
                    .child(
                        icon_button("log-previous", Octicon::ChevronUp, "Previous match", p)
                            .on_click(cx.listener(|this, _, _, cx| this.step_find(false, cx))),
                    )
                    .child(
                        icon_button("log-next", Octicon::ChevronDown, "Next match", p)
                            .on_click(cx.listener(|this, _, _, cx| this.step_find(true, cx))),
                    )
            })
            .child(div().flex_1())
            .when(self.reading.is_some(), |d| d.child(Spinner::new().small()))
            .child(more)
    }
}

impl Render for LogView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let rows = list(self.list.clone(), move |i, _, cx| view.update(cx, |this, cx| this.row(i, cx))).size_full();
        let view = cx.entity();
        let between: TextBetween = Rc::new(move |from, to, cx| {
            let this = view.read(cx);
            let Some(log) = &this.log else { return vec![] };
            let line = |row: &Row| match row {
                Row::Line(_, line) if (from + 1..to).contains(&(*line as u64)) => Some(shown(log, *line).0.into()),
                _ => None,
            };
            this.rows.iter().filter_map(line).collect()
        });
        let rows = keep_selection(format!("log {}", self.job.id), between, rows);
        div()
            .id("log")
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(self.toolbar(cx))
            .child(div().relative().flex_1().min_h_0().pt(px(6.)).child(rows).child(Scrollbar::vertical(&self.list)))
    }
}
