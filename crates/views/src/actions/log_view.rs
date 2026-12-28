//! The log of one job: its steps, folded output, search, and terminal colors. While the job
//! runs, the log is put together from the steps that are done.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    rc::Rc,
    sync::Arc,
};

use github::actions::{Job, Step};
use gpui_kit::{prelude::*, *};
use ui::{
    ActiveLook, Button, ButtonVariants, DropdownMenu, Octicon, Palette, PopupMenuItem, RichText, Scrollbar, Small,
    Spinner, Switch, TextBetween, color, keep_selection, octicon, time,
};

use super::{
    log::{Ink, Kind, Log, Paint, links, spans},
    look, seconds,
};
use crate::{
    Route,
    bits::hstack,
    find::{self, Find, Findable},
    open_link,
};

/// Longer lines are cut when drawn. Copying takes all of them.
const MAX_LINE: usize = 5_000;
/// Steps that open by themselves when several finish between two looks at the job. Each one is a request.
const OPEN_AT_ONCE: usize = 3;
/// Frames it may take to get to the end. Rows only have a height once they were drawn.
const SETTLE: u8 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Step(usize),
    Line(usize, usize),
    /// The step printed nothing.
    Empty(usize),
    /// Why there is no output below a step.
    Note(usize, Missing),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Missing {
    /// The step isn't done.
    Running,
    Loading,
    Failed,
}

/// What the log view lacks of the job it shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Need {
    Nothing,
    /// The job is done, so there is one log for all of it.
    Whole,
    /// The job runs. These are the numbers of steps that are done and worth asking for.
    Steps(Vec<u64>),
}

pub enum LogEvent {
    /// Another step was opened, or there is time for the next piece.
    Needs,
    /// The user wants a step's output after GitHub didn't have it.
    TryAgain(u64),
}

pub struct LogView {
    account: u64,
    repo: String,
    job: Job,
    log: Option<Arc<Log>>,
    /// The numbers of the steps in `log`, in its order.
    parts: Vec<u64>,
    /// `log` is the job's whole log, not put together from steps.
    whole: bool,
    /// Steps whose output didn't come, and why.
    failed: HashMap<u64, String>,
    /// Opens steps as they finish and stays at the end.
    follow: bool,
    /// Frames left for scrolling to the end. See `settle`.
    settling: u8,
    /// Goes up when lines get other numbers. What was selected is forgotten then.
    version: usize,
    reading: Option<Task<()>>,
    /// Numbers of the unfolded steps.
    open: HashSet<u64>,
    /// First lines of the unfolded groups.
    groups: HashSet<usize>,
    rows: Vec<Row>,
    list: ListState,
    times: bool,
    find: Find,
    found: Vec<usize>,
    finding: Option<Task<()>>,
    /// Whether the next finished background search should jump to its result.
    jump_on_find: bool,
    page_focus: Option<FocusHandle>,
}

fn ink(ink: Ink, p: &Palette) -> u32 {
    let named = [
        p.ansi_black,
        p.ansi_red,
        p.ansi_green,
        p.ansi_yellow,
        p.ansi_blue,
        p.ansi_magenta,
        p.ansi_cyan,
        p.ansi_white,
        p.ansi_black_bright,
        p.ansi_red_bright,
        p.ansi_green_bright,
        p.ansi_yellow_bright,
        p.ansi_blue_bright,
        p.ansi_magenta_bright,
        p.ansi_cyan_bright,
        p.ansi_white_bright,
    ];
    match ink {
        Ink::Named(n) => named[usize::from(n) % 16],
        Ink::Rgb(rgb) => rgb << 8 | 0xff,
    }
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

/// Done, and with something to read.
fn has_output(step: &Step) -> bool {
    step.status == "completed" && step.conclusion.as_deref() != Some("skipped")
}

/// The numbers of the steps that ended between two looks at a job.
fn finished_since(before: &[Step], now: &[Step]) -> Vec<u64> {
    let was = |n: u64| before.iter().any(|s| s.number == n && s.status == "completed");
    now.iter().filter(|s| has_output(s) && !was(s.number)).map(|s| s.number).collect()
}

/// Where a line of `old` is in `new`, if it is still there. Both name their steps.
fn moved(old: (&Log, &[u64]), new: (&Log, &[u64]), line: usize) -> Option<usize> {
    let part = old.0.steps.iter().position(|r| r.contains(&line))?;
    let at = new.1.iter().position(|n| *n == old.1[part])?;
    let to = new.0.steps[at].start + line - old.0.steps[part].start;
    (new.0.steps[at].contains(&to) && new.0.text(to) == old.0.text(line)).then_some(to)
}

impl EventEmitter<LogEvent> for LogView {}

impl LogView {
    pub fn new(account: u64, repo: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let find = Find::always_open("Search log", window, cx);
        Self {
            account,
            repo,
            job: Job::default(),
            log: None,
            parts: vec![],
            whole: false,
            failed: HashMap::new(),
            follow: false,
            settling: 0,
            version: 0,
            reading: None,
            open: HashSet::new(),
            groups: HashSet::new(),
            rows: vec![],
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            times: false,
            find,
            found: vec![],
            finding: None,
            jump_on_find: true,
            page_focus: None,
        }
    }

    pub fn set_page_focus(&mut self, focus: FocusHandle) {
        self.page_focus = Some(focus);
    }

    /// Shows a job as it is now, and says what is missing to show more of it.
    pub fn show(&mut self, job: &Job, cx: &mut Context<Self>) -> Need {
        if self.job.id != job.id {
            (self.log, self.reading, self.finding) = (None, None, None);
            self.parts.clear();
            self.failed.clear();
            self.open.clear();
            self.groups.clear();
            self.found.clear();
            self.find.clear_results();
            self.rows.clear();
            self.list.reset(0);
            self.whole = false;
            self.follow = !job.is_done();
            if self.follow {
                self.open.extend(job.steps.iter().rfind(|s| has_output(s)).map(|s| s.number));
            }
        } else if self.follow {
            let ended = finished_since(&self.job.steps, &job.steps);
            self.open.extend(ended.iter().rev().take(OPEN_AT_ONCE));
        }
        if self.job != *job {
            self.job = job.clone();
            self.arrange(cx);
            self.keep_up();
        }
        if self.reading.is_some() || self.whole {
            return Need::Nothing;
        }
        if self.job.is_done() {
            return Need::Whole;
        }
        let steps = self.lacking();
        if steps.is_empty() { Need::Nothing } else { Need::Steps(steps) }
    }

    /// Steps to ask for: the last one that finished, and those that are open. Never all of
    /// them, because each answer counts against GitHub's hourly limit.
    fn lacking(&self) -> Vec<u64> {
        let last = self.job.steps.iter().rposition(has_output);
        let steps = self.job.steps.iter().enumerate();
        steps
            .filter(|(i, s)| has_output(s) && (Some(*i) == last || self.open.contains(&s.number)))
            .map(|(_, s)| s.number)
            .filter(|n| !self.parts.contains(n))
            .collect()
    }

    /// Takes in what the job printed.
    pub fn read_whole(&mut self, text: String, cx: &mut Context<Self>) {
        let steps = self.job.steps.clone();
        let parts: Vec<u64> = steps.iter().map(|s| s.number).collect();
        let work = cx.background_spawn(async move { Log::parse(text, &steps) });
        self.reading = Some(cx.spawn(async move |this, cx| {
            let log = work.await;
            let _ = this.update(cx, |this, cx| {
                this.reading = None;
                // Someone who is reading a step stays there. The others want to see what went wrong.
                let followed = this.follow;
                let reading = this.log.is_some() && !followed;
                this.whole = true;
                this.stop_following();
                this.failed.clear();
                this.replace(log, parts, cx);
                if !reading && !this.go_to_failure(cx) && followed {
                    this.settling = SETTLE;
                }
                this.jump_on_find = false;
                find::refresh(this, cx);
                this.jump_on_find = true;
            });
        }));
    }

    /// Takes in what single steps printed.
    pub fn read_steps(&mut self, pieces: Vec<(u64, String)>, cx: &mut Context<Self>) {
        let (mut parts, old) = (self.parts.clone(), self.log.clone().unwrap_or_default());
        let new: Vec<u64> = pieces.iter().map(|(n, _)| *n).collect();
        let work = cx.background_spawn(async move {
            let mut log = Arc::unwrap_or_clone(old);
            for (number, text) in pieces {
                let at = parts.partition_point(|n| *n < number);
                parts.insert(at, number);
                log = log.with_step(at, &text);
            }
            (log, parts)
        });
        self.reading = Some(cx.spawn(async move |this, cx| {
            let (log, parts) = work.await;
            let _ = this.update(cx, |this, cx| {
                this.reading = None;
                this.failed.retain(|n, _| !new.contains(n));

                this.replace(log, parts, cx);
                this.keep_up();
                this.jump_on_find = false;
                find::refresh(this, cx);
                this.jump_on_find = true;
                cx.emit(LogEvent::Needs);
            });
        }));
    }

    /// Says that a step's output didn't come. `None` while there's still hope.
    pub fn set_failed(&mut self, step: u64, why: Option<String>, cx: &mut Context<Self>) {
        if self.failed.get(&step) != why.as_ref() {
            match why {
                Some(why) => self.failed.insert(step, why),
                None => self.failed.remove(&step),
            };
            self.arrange(cx);
        }
    }

    /// Shows another log of the same job. What is open stays open, and what is in sight stays there.
    fn replace(&mut self, log: Log, parts: Vec<u64>, cx: &mut Context<Self>) {
        let top = self.list.logical_scroll_top();
        let first = self.rows.get(top.item_ix).copied();
        let mut same = true;
        let mut kept = None;
        if let Some(old) = &self.log {
            let place = |line: usize| moved((old, &self.parts), (&log, &parts), line);
            self.groups = self.groups.iter().filter_map(|g| place(*g)).collect();
            // Remap the current found line so the same match stays current after the log grows.
            if let Some(&line) = self.found.get(self.find.current)
                && let Some(moved_line) = place(line)
            {
                self.found[self.find.current] = moved_line;
            }
            // Lines before the end keep their numbers, unless something came in between.
            same = old.lines.is_empty() || place(old.lines.len() - 1) == Some(old.lines.len() - 1);
            kept = match first {
                Some(Row::Line(step, line)) => place(line).map(|line| Row::Line(step, line)),
                row => row,
            };
        }
        self.version += usize::from(!same);
        (self.log, self.parts) = (Some(Arc::new(log)), parts);
        self.arrange(cx);
        if let Some(row) = kept.and_then(|row| self.rows.iter().position(|r| *r == row)) {
            self.list.scroll_to(ListOffset { item_ix: row, offset_in_item: top.offset_in_item });
        }
    }

    /// What went wrong is what people come for.
    fn go_to_failure(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(step) = self.job.steps.iter().find(|s| s.conclusion.as_deref() == Some("failure")) else {
            return false;
        };
        self.open.insert(step.number);
        let lines = self.lines_of(step.number).unwrap_or_default();
        let error = self.log.as_ref().and_then(|log| lines.into_iter().find(|i| log.lines[*i].kind == Kind::Error));
        self.arrange(cx);
        if let Some(line) = error {
            self.go_to(line, 12, cx);
        }
        true
    }

    /// While following, brings the end into sight.
    fn keep_up(&mut self) {
        self.settling = if self.follow { SETTLE } else { 0 };
    }

    /// The last row of the step that runs, or of the last one that is done.
    fn end_row(&self) -> Option<usize> {
        let steps = &self.job.steps;
        let now = steps.iter().rposition(|s| s.status == "in_progress").or(steps.iter().rposition(has_output))?;
        self.rows.iter().rposition(|row| match row {
            Row::Step(s) | Row::Line(s, _) | Row::Empty(s) | Row::Note(s, _) => *s == now,
        })
    }

    /// Scrolls to the end, and asks for another frame until it's there. `scroll_to_reveal_item`
    /// guesses the height of new rows and stops too early.
    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settling == 0 {
            return;
        }
        let first = self.settling == SETTLE;
        self.settling -= 1;
        let (Some(row), view) = (self.end_row(), self.list.viewport_bounds()) else { return };
        match self.list.bounds_for_item(row) {
            Some(at) if at.bottom() > view.bottom() => self.list.scroll_by(at.bottom() - view.bottom() + px(8.)),
            // The first look is at the frame before the rows changed.
            Some(_) if !first => self.settling = 0,
            Some(_) => {}
            None => {
                let top = self.list.logical_scroll_top().item_ix;
                let above = row.saturating_sub((view.size.height / px(20.)) as usize);
                let item_ix = if row < top { above } else { above.max(top) };
                self.list.scroll_to(ListOffset { item_ix, offset_in_item: px(0.) });
            }
        }
        if self.settling > 0 {
            cx.on_next_frame(window, |_, _, cx| cx.notify());
        }
    }

    fn stop_following(&mut self) {
        (self.follow, self.settling) = (false, 0);
    }

    fn set_follow(&mut self, on: bool, cx: &mut Context<Self>) {
        self.stop_following();
        if on {
            self.follow = true;
            let last = self.job.steps.iter().rfind(|s| has_output(s)).map(|s| s.number);
            self.open.extend(last);
            self.arrange(cx);
            self.keep_up();
            cx.emit(LogEvent::Needs);
        }
        cx.notify();
    }

    /// The lines of a step, once they are here.
    fn lines_of(&self, number: u64) -> Option<Range<usize>> {
        let at = self.parts.iter().position(|n| *n == number)?;
        self.log.as_ref()?.steps.get(at).cloned()
    }

    pub fn focus_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        find::open(self, window, cx);
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let mut rows = Vec::new();
        for (s, step) in self.job.steps.iter().enumerate() {
            rows.push(Row::Step(s));
            if step.status == "in_progress" && !self.job.is_done() {
                rows.push(Row::Note(s, Missing::Running));
                continue;
            }
            if !self.open.contains(&step.number) || !self.can_open(step) {
                continue;
            }
            let (Some(log), Some(lines)) = (&self.log, self.lines_of(step.number)) else {
                let failed = self.failed.contains_key(&step.number);
                rows.push(Row::Note(s, if failed { Missing::Failed } else { Missing::Loading }));
                continue;
            };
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

    /// Whether there is output below a step, or can be.
    fn can_open(&self, step: &Step) -> bool {
        has_output(step) && (self.parts.contains(&step.number) || !self.job.is_done())
    }

    fn toggle_step(&mut self, number: u64, cx: &mut Context<Self>) {
        if !self.open.remove(&number) {
            self.open.insert(number);
            // They want to read this one, not what comes next.
            self.stop_following();
        }
        self.arrange(cx);
        cx.emit(LogEvent::Needs);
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
        if on && self.whole {
            self.open.extend(self.job.steps.iter().map(|s| s.number));
        } else if on {
            self.open.extend(&self.parts);
        }
        self.arrange(cx);
    }

    /// Starts a background search for `needle`. When `go` is true, jumps to the first match.
    fn start_search(&mut self, needle: String, go: bool, cx: &mut Context<Self>) {
        let Some(log) = self.log.clone().filter(|_| !needle.is_empty()) else {
            (self.found, self.finding) = (vec![], None);
            self.find.clear_results();
            cx.notify();
            return;
        };
        let prev_line = (!go).then(|| self.found.get(self.find.current).copied()).flatten();
        self.find.searching = true;
        let work = cx.background_spawn(async move { log.find(&needle) });
        self.finding = Some(cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                let current = if go { 0 } else { find::keep_current(prev_line.as_ref(), &found) };
                let count = found.len();
                (this.found, this.finding) = (found, None);
                this.find.set_results(count, current);
                if go && count > 0 {
                    this.go(current, cx);
                } else {
                    cx.notify();
                }
            });
        }));
    }

    /// Unfolds what hides a line and scrolls there. `above` lines before it stay in sight.
    fn go_to(&mut self, line: usize, above: usize, cx: &mut Context<Self>) {
        let Some(log) = &self.log else { return };
        let Some(part) = log.steps.iter().position(|r| r.contains(&line)) else { return };
        if let Some(group) = log.lines[line].group {
            self.groups.insert(group as usize);
        }
        let Some(number) = self.parts.get(part).copied() else { return };
        let Some(step) = self.job.steps.iter().position(|s| s.number == number) else { return };
        self.open.insert(number);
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
        let has_log = self.can_open(step);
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
    fn hits(&self, text: &str) -> Vec<Range<usize>> {
        let Some(needle) = self.find.active_needle() else {
            return vec![];
        };
        find::matches(text, needle)
    }

    fn line_row(&self, step: usize, line: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(log) = &self.log else { return div().into_any_element() };
        let (p, look) = (cx.palette(), cx.look().clone());
        let info = &log.lines[line];
        let (text, painted) = shown(log, line);
        let (tint, ground) = match info.kind {
            Kind::Error => (Some(p.fg_danger), Some(p.bg_danger_muted)),
            Kind::Warning => (Some(p.fg_attention), Some(p.bg_attention_muted)),
            Kind::Notice => (Some(p.fg_note), None),
            Kind::Debug => (Some(p.fg_done), None),
            Kind::Command => (Some(p.fg_note), None),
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
        let hits = self.hits(&text).into_iter().map(mark);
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
            copy: None,
        };
        let current = self.found.get(self.find.current) == Some(&line);
        let ground = if current { Some(p.bg_accent_muted) } else { ground };
        let is_group = info.kind == Kind::Group;
        let open = self.groups.contains(&line);
        let start = self.job.steps.get(step).and_then(|s| self.lines_of(s.number)).map_or(0, |r| r.start);
        let number = line.saturating_sub(start) + 1;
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
        row.relative()
            .child(ui::hand_over_text())
            .role(Role::Button)
            .aria_label("Fold output")
            .aria_expanded(open)
            .cursor_pointer()
            .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_group(line, cx)))
            .into_any_element()
    }

    /// Github.com shows what a step prints line by line. Its API waits until the step is done.
    fn web_address(&self) -> String {
        let (repo, id) = (self.repo.clone(), self.job.run_id);
        let page = Route::Run { repo, id, attempt: None, job: Some(self.job.id) }.url();
        match self.job.steps.iter().rfind(|s| s.status == "in_progress") {
            Some(step) => format!("{page}#step:{}:1", step.number),
            None => page,
        }
    }

    fn note_row(&self, step: usize, why: Missing, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let number = self.job.steps.get(step).map_or(0, |s| s.number);
        let row = hstack(8.).pl(px(62.)).pr(px(16.)).py(px(6.)).text_size(px(12.)).text_color(color(p.fg_muted));
        match why {
            Missing::Running => row.child("GitHub shows the output when this step is done."),
            Missing::Loading => row.child(Spinner::new().small()).child("Getting the output…"),
            Missing::Failed => {
                let why = self.failed.get(&number).cloned().unwrap_or_default();
                row.child(div().min_w_0().child(why)).child(
                    Button::new(("log-again", number))
                        .xsmall()
                        .label("Try again")
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(LogEvent::TryAgain(number)))),
                )
            }
        }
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
            Some(Row::Note(step, why)) => self.note_row(*step, *why, cx),
            _ => div().into_any_element(),
        }
    }

    fn toolbar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let suffix = (!self.whole).then_some(" in the steps loaded so far");
        let running = self.job.id > 0 && !self.job.is_done();
        let web = running.then(|| self.web_address());
        let (view, times, whole) = (cx.weak_entity(), self.times, self.whole);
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
                .item(item(if whole { "Copy the whole log" } else { "Copy what's loaded so far" }, |this, cx| {
                    if let Some(log) = &this.log {
                        cx.write_to_clipboard(ClipboardItem::new_string(log.copy(0..log.lines.len())));
                    }
                }))
                .item(item("Create gist of the log", |this, cx| {
                    if let Some(log) = &this.log {
                        crate::gists::new_gist_with(this.account, "log.txt", log.copy(0..log.lines.len()), cx);
                    }
                }))
                .when_some(web.clone(), |menu, web| {
                    let open = PopupMenuItem::new("Open on github.com")
                        .on_click(move |_, _, cx| crate::leave(&web, crate::Gap::SamePage, cx));
                    menu.separator().item(open)
                })
            });
        let follow = self.follow;
        let reading = self.reading.is_some();
        hstack(6.)
            .flex_none()
            .px(px(16.))
            .py(px(8.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(find::inline_bar(self, "Search log", suffix, cx))
            .child(div().flex_1())
            .when(reading, |d| d.child(Spinner::new().small()))
            .when(running, |d| {
                d.child(
                    Switch::new("log-follow")
                        .small()
                        .label("Follow")
                        .checked(follow)
                        .tooltip("Opens each step when it finishes")
                        .on_click(cx.listener(|this, on: &bool, _, cx| this.set_follow(*on, cx))),
                )
            })
            .child(more)
    }
}

impl Findable for LogView {
    fn find(&mut self) -> &mut Find {
        &mut self.find
    }

    fn look(&mut self, needle: &str, cx: &mut Context<Self>) -> usize {
        let go = std::mem::replace(&mut self.jump_on_find, true);
        self.start_search(needle.to_string(), go, cx);
        self.found.len()
    }

    fn go(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(&line) = self.found.get(index) {
            self.stop_following();
            self.go_to(line, 4, cx);
        }
        cx.notify();
    }

    fn give_back_focus(&self, window: &mut Window, cx: &mut App) {
        if let Some(focus) = &self.page_focus {
            focus.clone().focus(window, cx);
        }
    }
}

impl Render for LogView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.list.is_scrollbar_dragging() {
            self.stop_following();
        }
        self.settle(window, cx);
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
        let rows = keep_selection(format!("log {} {}", self.job.id, self.version), between, rows);
        div()
            .id("log")
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .on_action(cx.listener(|this, _: &find::Open, window, cx| find::open(this, window, cx)))
            .on_action(cx.listener(|this, _: &find::Next, _, cx| find::step(this, true, cx)))
            .on_action(cx.listener(|this, _: &find::Previous, _, cx| find::step(this, false, cx)))
            .on_action(cx.listener(|this, _: &find::Close, window, cx| {
                find::close(this, window, cx);
            }))
            .child(self.toolbar(cx))
            .child(
                div()
                    .id("log-rows")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .pt(px(6.))
                    // As in a terminal, looking back stops following.
                    .on_scroll(cx.listener(|this, e: &ScrollEvent, window, cx| {
                        if this.follow && e.delta.pixel_delta(window.line_height()).y > px(0.) {
                            this.stop_following();
                            cx.notify();
                        }
                    }))
                    .child(rows)
                    .child(Scrollbar::vertical(&self.list)),
            )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn step(number: u64, status: &str, conclusion: Option<&str>) -> Step {
        Step { number, status: status.into(), conclusion: conclusion.map(Into::into), ..Default::default() }
    }

    #[test]
    fn steps_that_ended_meanwhile() {
        let done = |n| step(n, "completed", Some("success"));
        let before = [done(1), step(2, "in_progress", None), step(5, "pending", None)];
        // Numbers have gaps, and skipped steps have nothing to show.
        let now = [done(1), done(2), step(5, "completed", Some("skipped")), step(7, "completed", Some("failure"))];
        assert_eq!(finished_since(&before, &now), [2, 7]);
        assert!(finished_since(&now, &now).is_empty());
    }

    #[test]
    fn lines_are_found_again_in_a_longer_log() {
        let old = Log::default().with_step(0, "a\nb\n").with_step(1, "c\nd\n");
        let new = old.with_step(1, "x\ny\nz\n");
        let (from, to) = ((&old, &[1, 4][..]), (&new, &[1, 2, 4][..]));
        assert_eq!((0..4).map(|i| moved(from, to, i)).collect::<Vec<_>>(), [Some(0), Some(1), Some(5), Some(6)]);
        // The whole log may cut the steps differently. A line that isn't the same isn't found.
        let other = Log::default().with_step(0, "a\nq\n");
        assert_eq!((moved(from, (&other, &[1]), 1), moved(from, (&other, &[1]), 2)), (None, None));
    }

    #[gpui_kit::test]
    fn log_find_unfolds_group_and_steps(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            ui::theme::apply(ui::Look::default(), WindowAppearance::Light, cx);
        });
        let window = cx.add_window(|window, cx| LogView::new(1, "acme/rocket".into(), window, cx));
        cx.run_until_parked();

        let job = Job {
            id: 1,
            status: "completed".into(),
            conclusion: Some("success".into()),
            steps: vec![step(1, "completed", Some("success"))],
            ..Default::default()
        };
        let raw = "2026-12-20T00:00:01Z ##[group]Build\n\
                   2026-12-20T00:00:02Z first needle\n\
                   2026-12-20T00:00:03Z ##[endgroup]\n\
                   2026-12-20T00:00:04Z second needle\n";
        window
            .update(cx, |view, _, cx| {
                view.show(&job, cx);
                view.read_whole(raw.into(), cx);
            })
            .unwrap();
        crate::code::testing::until(cx, "log parsed", |cx| window.update(cx, |view, _, _| view.log.is_some()).unwrap());
        window
            .update(cx, |view, window, cx| {
                view.find.input.update(cx, |input, cx| input.set_value("needle", window, cx));
                find::update(view, cx);
            })
            .unwrap();
        crate::code::testing::until(cx, "log search finished", |cx| {
            window.update(cx, |view, _, _| !view.find.searching && view.find.count == 2).unwrap()
        });
        window
            .update(cx, |view, _, cx| {
                assert_eq!(view.find.current, 0);
                // The first match was inside the folded group, so jumping to it unfolded the group.
                assert!(!view.groups.is_empty());
                find::step(view, true, cx);
                assert_eq!(view.find.current, 1);
                find::step(view, true, cx);
                assert_eq!(view.find.current, 0);
            })
            .unwrap();
    }
}
