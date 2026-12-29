//! Git blame page: blocks of lines per commit with heat color, commit link, and prior-commit blame.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    rc::Rc,
    sync::Arc,
};

use github::code::{BlameRange, GqlBlameData};
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{Priority, Want, code as wants};
use ui::{
    ActiveLook, Button, ButtonVariants, Octicon, Palette, RichText, Scrollbar, TextBetween, Tooltip, color,
    keep_selection, octicon, time,
};

use super::{
    Refresh,
    blame_ignored::{IgnoredParent, MAX_IGNORED, parse_ignore_revs, resolve_ignored},
    max_age_for, short_sha, state_box,
};
use crate::{
    Page, Route, SettingsChanged, avatar,
    bits::{gutter, hstack, vstack},
    cards::{self, Subject},
    diff_look, hub,
};

type Highlighted = Vec<Vec<(Range<usize>, Hsla)>>;

/// One contiguous group of lines attributed to a single commit.
#[derive(Debug, Clone, PartialEq)]
pub struct BlameBlock {
    pub range: BlameRange,
    /// 1-based inclusive line numbers clamped to the file.
    pub start: usize,
    pub end: usize,
}

/// Groups and clamps GraphQL blame ranges in ascending line order, merging adjacent ranges from the same commit.
pub fn group_blame_ranges(ranges: &[BlameRange], total_lines: usize) -> Vec<BlameBlock> {
    let mut sorted: Vec<BlameRange> = ranges.iter().filter(|r| r.starting_line > 0).cloned().collect();
    sorted.sort_by_key(|r| r.starting_line);
    let mut out: Vec<BlameBlock> = Vec::new();
    for range in sorted {
        let start = range.starting_line;
        let end = if total_lines > 0 { range.ending_line.min(total_lines) } else { range.ending_line };
        if end < start {
            continue;
        }
        if let Some(last) = out.last_mut()
            && last.range.commit.oid == range.commit.oid
            && last.end + 1 == start
        {
            last.end = end;
            last.range.ending_line = end;
            continue;
        }
        out.push(BlameBlock { range, start, end });
    }
    out
}

/// Maps GitHub's blame `age` (0 = oldest, 10 = newest) to a Primer heat tint.
fn heat_color(age: u32, p: &Palette) -> u32 {
    match age {
        0..=2 => p.border_muted,
        3..=5 => p.bg_attention_muted,
        6..=8 => p.bg_severe_muted,
        _ => p.bg_danger_emphasis,
    }
}

pub struct BlamePage {
    account: u64,
    repo: String,
    rev: String,
    path: String,
    keys: HashSet<String>,
    repo_info: Option<github::models::Repository>,
    blocks: Vec<BlameBlock>,
    ignored_revs: HashSet<String>,
    skip_ignored: bool,
    line_notes: HashMap<usize, String>,
    raw_lines: Arc<Vec<String>>,
    lines: Arc<Vec<String>>,
    tab_width: u8,
    colors: Option<Arc<Highlighted>>,
    theme: &'static str,
    list: ListState,
    focus: FocusHandle,
}

impl BlamePage {
    pub fn new(account: u64, repo: String, rev: String, path: String, cx: &mut Context<Self>) -> Self {
        let hub = hub(cx).clone();
        cx.subscribe(&hub, |this, _, change: &Change, cx| match change {
            Change::Page(acc, key) if *acc == this.account && this.keys.contains(key) => this.reload(cx),
            Change::Image(_) => cx.notify(),
            _ => {}
        })
        .detach();

        cx.subscribe(&hub, |this, _, _: &SettingsChanged, cx| {
            let tab_width = diff_look::current(cx).tab_width;
            if this.tab_width != tab_width {
                this.tab_width = tab_width;
                this.reload(cx);
            }
        })
        .detach();

        let rev = if rev.is_empty() { hub.read(cx).default_branch(account, &repo).unwrap_or_default() } else { rev };
        let tab_width = diff_look::current(cx).tab_width;
        let mut this = Self {
            account,
            repo,
            rev,
            path,
            keys: HashSet::new(),
            repo_info: None,
            blocks: vec![],
            ignored_revs: HashSet::new(),
            skip_ignored: true,
            line_notes: HashMap::new(),
            raw_lines: Arc::default(),
            lines: Arc::default(),
            tab_width,
            colors: None,
            theme: "",
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            focus: cx.focus_handle(),
        };
        this.reload(cx);
        this.ask(max_age_for(&this.rev), cx);
        this
    }

    fn want(&mut self, want: Want, max_age: u64, cx: &App) {
        self.keys.insert(want.key());
        hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
    }

    fn ask(&mut self, max_age: u64, cx: &App) {
        self.want(wants::repository(&self.repo), super::FRESH, cx);
        self.want(wants::blob_raw(&self.repo, &self.rev, &self.path), max_age, cx);
        self.want(wants::blob_raw(&self.repo, &self.rev, ".git-blame-ignore-revs"), max_age, cx);
        self.want(wants::blame(&self.repo, &self.rev, &self.path), max_age, cx);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let store = hub(cx).read(cx).store.clone();
        let repo_key = wants::repository(&self.repo).key();
        self.repo_info = store.page_as(self.account, &repo_key).ok().flatten();

        let raw_key = wants::blob_raw(&self.repo, &self.rev, &self.path).key();
        let tab_width = self.tab_width;
        let shown_text = match store.page(self.account, &raw_key) {
            Ok(Some(saved)) => {
                let raw_lines: Vec<String> =
                    saved.body.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l).to_string()).collect();
                let lines: Vec<String> =
                    raw_lines.iter().map(|l| render::tabs::expand(l, tab_width as usize)).collect();
                if *self.lines != lines {
                    self.raw_lines = Arc::new(raw_lines);
                    self.lines = Arc::new(lines);
                    self.colors = None;
                    self.start_highlight(cx);
                }
                Some(saved.body)
            }
            _ => None,
        };

        let ignore_key = wants::blob_raw(&self.repo, &self.rev, ".git-blame-ignore-revs").key();
        self.ignored_revs = store
            .page(self.account, &ignore_key)
            .ok()
            .flatten()
            .map(|saved| parse_ignore_revs(&saved.body))
            .unwrap_or_default();

        let before = self.blocks.clone();
        let blame_key = wants::blame(&self.repo, &self.rev, &self.path).key();
        if let Ok(Some(data)) = store.page_as::<GqlBlameData>(self.account, &blame_key) {
            let ranges =
                data.repository.and_then(|r| r.object).and_then(|o| o.blame).map(|b| b.ranges).unwrap_or_default();
            let raw_blocks = group_blame_ranges(&ranges, self.lines.len());
            if self.skip_ignored && !self.ignored_revs.is_empty() {
                let mut seen = HashSet::new();
                let mut targets: Vec<(String, String)> = Vec::new();
                for block in &raw_blocks {
                    let oid = &block.range.commit.oid;
                    if !self.ignored_revs.contains(&oid.to_ascii_lowercase()) || !seen.insert(oid.clone()) {
                        continue;
                    }
                    if let Some(parent) = block.range.commit.parents.nodes.first()
                        && !parent.oid.is_empty()
                    {
                        targets.push((oid.clone(), parent.oid.clone()));
                        if targets.len() >= MAX_IGNORED {
                            break;
                        }
                    }
                }
                let mut parents = HashMap::new();
                for (oid, parent_oid) in targets {
                    let commit_raw = wants::blob_raw(&self.repo, &oid, &self.path);
                    let parent_raw = wants::blob_raw(&self.repo, &parent_oid, &self.path);
                    let parent_blame = wants::blame(&self.repo, &parent_oid, &self.path);
                    for want in [&commit_raw, &parent_raw, &parent_blame] {
                        if !self.keys.contains(&want.key()) {
                            self.want(want.clone(), u64::MAX, cx);
                        }
                    }
                    let commit_text = store.page(self.account, &commit_raw.key()).ok().flatten().map(|p| p.body);
                    let parent_text = store.page(self.account, &parent_raw.key()).ok().flatten().map(|p| p.body);
                    let parent_ranges = store
                        .page_as::<GqlBlameData>(self.account, &parent_blame.key())
                        .ok()
                        .flatten()
                        .and_then(|d| d.repository?.object?.blame)
                        .map(|b| b.ranges)
                        .unwrap_or_default();
                    if let (Some(commit_text), Some(parent_text)) = (commit_text, parent_text)
                        && !parent_ranges.is_empty()
                    {
                        parents.insert(oid, IgnoredParent { commit_text, parent_text, parent_ranges });
                    }
                }
                if let Some(shown_text) = &shown_text
                    && !parents.is_empty()
                {
                    let resolved = resolve_ignored(&raw_blocks, shown_text, &parents);
                    self.blocks = resolved.blocks;
                    self.line_notes = resolved.notes;
                } else {
                    self.blocks = raw_blocks;
                    self.line_notes.clear();
                }
            } else {
                self.blocks = raw_blocks;
                self.line_notes.clear();
            }
            if self.blocks != before {
                // What it was before an ignored commit arrives later, and must not move the page.
                let top = self.list.logical_scroll_top();
                let line = before.get(top.item_ix).map(|b| b.start);
                self.list.reset(self.blocks.len());
                if let Some(line) = line {
                    let item_ix = self.blocks.iter().rposition(|b| b.start <= line).unwrap_or_default();
                    self.list.scroll_to(ListOffset { item_ix, offset_in_item: px(0.) });
                }
            }
        }
        cx.notify();
    }

    fn start_highlight(&mut self, cx: &mut Context<Self>) {
        let Some(lang) = ui::language(&self.path) else { return };
        if self.lines.is_empty() || self.lines.len() > 15_000 {
            return;
        }
        let palette = cx.palette();
        self.theme = palette.id;
        let lines = self.lines.clone();
        let expected_lines = self.lines.clone();
        let path = self.path.clone();
        let work = cx.background_spawn(async move { ui::highlight(lang, &lines, palette) });
        cx.spawn(async move |this, cx| {
            let colors = Arc::new(work.await);
            let _ = this.update(cx, |this, cx| {
                if this.path == path && this.theme == palette.id && Arc::ptr_eq(&this.lines, &expected_lines) {
                    this.colors = Some(colors);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn row(&self, index: usize, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let Some(block) = self.blocks.get(index) else { return div().into_any_element() };
        let p = cx.palette();
        let look = cx.look().clone();
        let commit = &block.range.commit;
        let author_name = commit
            .author
            .as_ref()
            .and_then(|a| a.user.as_ref().map(|u| u.login.as_str()).filter(|s| !s.is_empty()).or(Some(a.name.as_str())))
            .unwrap_or("unknown")
            .to_string();
        let avatar_url = commit
            .author
            .as_ref()
            .map(|a| a.user.as_ref().map(|u| u.avatar_url.as_str()).filter(|s| !s.is_empty()).unwrap_or(&a.avatar_url))
            .unwrap_or("")
            .to_string();
        let ago = time::ago(&commit.committed_date, now);
        let account = self.account;
        let commit_route = Route::Commit { repo: self.repo.clone(), sha: commit.oid.clone() };
        let prior_route = commit.parents.nodes.first().map(|parent| Route::Blame {
            repo: self.repo.clone(),
            rev: parent.oid.clone(),
            path: self.path.clone(),
        });
        let heat = heat_color(block.range.age, p);

        let code_lines: Vec<AnyElement> = (block.start..=block.end)
            .map(|line_no| {
                let idx = line_no.saturating_sub(1);
                let text = SharedString::from(self.lines.get(idx).cloned().unwrap_or_default());
                let marks: Vec<(Range<usize>, HighlightStyle)> = self
                    .colors
                    .as_ref()
                    .and_then(|c| c.get(idx))
                    .into_iter()
                    .flatten()
                    .map(|(r, c)| (r.clone(), HighlightStyle { color: Some(*c), ..Default::default() }))
                    .collect();
                let copy = self.raw_lines.get(idx).and_then(|raw| diff_look::copy_for_tabs(raw, self.tab_width));
                let rich = RichText {
                    id: ("blame-code", idx as u64).into(),
                    order: idx as u64,
                    styled: StyledText::new(text.clone()).with_highlights(marks),
                    text,
                    code: vec![],
                    links: [].into(),
                    on_link: Rc::new(|_, _, _, _| {}),
                    copy,
                };
                let note = self.line_notes.get(&line_no).cloned();
                div()
                    .id(("blame-line", idx))
                    .flex()
                    .w_full()
                    .min_h(look.code_size * 1.667)
                    .font_family(look.code_font.clone())
                    .font_features(look.code_features())
                    .text_size(look.code_size)
                    .line_height(look.code_size * 1.667)
                    .whitespace_nowrap()
                    .when_some(note, |d, note| d.tooltip(move |w, cx| Tooltip::new(note.clone()).build(w, cx)))
                    .child(
                        div()
                            .w(px(48.))
                            .flex_none()
                            .pr(px(10.))
                            .text_right()
                            .text_color(color(p.fg_muted))
                            .child(line_no.to_string()),
                    )
                    .child(div().flex_1().min_w_0().pr(px(12.)).overflow_hidden().child(rich))
                    .into_any_element()
            })
            .collect();

        div()
            .id(("blame-block", index))
            .w_full()
            .flex()
            .border_b_1()
            .border_color(color(p.border_default))
            .child(div().w(px(4.)).flex_none().bg(color(heat)))
            .child(
                hstack(8.)
                    .w(px(340.))
                    .flex_none()
                    .px(px(10.))
                    .py(px(6.))
                    .items_start()
                    .bg(color(p.bg_muted))
                    .border_r_1()
                    .border_color(color(p.border_default))
                    .child(avatar(account, &avatar_url, 20., cx))
                    .child(
                        vstack(2.)
                            .flex_1()
                            .min_w_0()
                            .child(cards::pointed(
                                div()
                                    .id(("blame-msg", index))
                                    .role(Role::Link)
                                    .aria_label(format!("Open commit {}", commit.message_headline))
                                    .truncate()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .cursor_pointer()
                                    .hover(|s| s.text_color(color(p.fg_link)))
                                    .on_click(move |e, _, cx| {
                                        let r = commit_route.clone();
                                        hub(cx)
                                            .clone()
                                            .update(cx, |h, cx| h.open(account, r, e.modifiers().secondary(cx), cx));
                                    })
                                    .child(commit.message_headline.clone()),
                                account,
                                Subject::Commit { repo: self.repo.clone(), rev: commit.oid.clone() },
                            ))
                            .child(
                                hstack(6.)
                                    .text_size(px(12.))
                                    .text_color(color(p.fg_muted))
                                    .child(author_name)
                                    .child("·")
                                    .child(ago),
                            ),
                    )
                    .when_some(prior_route, |d, route| {
                        d.child(
                            div()
                                .id(("blame-prior", index))
                                .role(Role::Button)
                                .aria_label("Blame prior to this change")
                                .size(px(24.))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(4.))
                                .cursor_pointer()
                                .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                                .tooltip(|w, cx| Tooltip::new("Blame prior to this change").build(w, cx))
                                .on_click(move |e, _, cx| {
                                    let r = route.clone();
                                    hub(cx)
                                        .clone()
                                        .update(cx, |h, cx| h.open(account, r, e.modifiers().secondary(cx), cx));
                                })
                                .child(octicon(Octicon::History, p.fg_muted).size(px(13.))),
                        )
                    }),
            )
            .child(div().flex_1().min_w_0().bg(color(p.bg_default)).py(px(2.)).children(code_lines))
            .into_any_element()
    }
}

impl Focusable for BlamePage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for BlamePage {
    fn title(&self, _: &App) -> SharedString {
        let name = self.path.rsplit('/').next().unwrap_or(&self.path);
        format!("Blame {name}").into()
    }

    fn heading(&self, _: &App) -> SharedString {
        format!("{} · Blame", self.repo.replace('/', " / ")).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::FileCode, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(Route::Blame { repo: self.repo.clone(), rev: self.rev.clone(), path: self.path.clone() })
    }
}

impl Render for BlamePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.palette().id;
        if self.theme != theme && !self.lines.is_empty() {
            self.colors = None;
            self.start_highlight(cx);
        }
        let p = cx.palette();
        let account = self.account;
        let code_route = Route::Code { repo: self.repo.clone(), rev: self.rev.clone(), path: self.path.clone() };
        let hist_route = Route::Commits { repo: self.repo.clone(), rev: self.rev.clone(), path: self.path.clone() };

        let body: AnyElement = if self.blocks.is_empty() {
            let key = wants::blame(&self.repo, &self.rev, &self.path).key();
            let state = hub(cx).read(cx).engine.page_state(self.account, &key);
            let view = cx.weak_entity();
            state_box(
                self.account,
                &state,
                "No blame information available for this file.",
                Rc::new(move |cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.ask(0, cx);
                        cx.notify();
                    });
                }),
                cx,
            )
        } else {
            let now = time::now();
            let view = cx.entity();
            let rows =
                list(self.list.clone(), move |i, _, cx| view.update(cx, |this, cx| this.row(i, now, cx))).size_full();
            let view = cx.entity();
            let between: TextBetween = Rc::new(move |from, to, cx| {
                let lines = view.read(cx).lines.get(from as usize + 1..to as usize).unwrap_or_default();
                lines.iter().map(|line| line.clone().into()).collect()
            });
            let rows = keep_selection(format!("blame {}", self.path), between, rows);
            div().relative().flex_1().min_h_0().child(rows).child(Scrollbar::vertical(&self.list)).into_any_element()
        };

        div()
            .id("blame-page")
            .key_context("Code")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.ask(0, cx);
                cx.notify();
            }))
            .child(
                hstack(8.)
                    .flex_none()
                    .px(gutter(window))
                    .h(px(48.))
                    .bg(color(p.bg_muted))
                    .border_b_1()
                    .border_color(color(p.border_default))
                    .child(octicon(Octicon::FileCode, p.fg_muted))
                    .child(
                        div()
                            .font_family(cx.look().code_font.clone())
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.path.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(color(p.fg_muted))
                            .child(format!("@ {}", short_sha(&self.rev))),
                    )
                    .child(div().flex_1())
                    .when(!self.ignored_revs.is_empty(), |d| {
                        let (note, btn_label, aria) = if self.skip_ignored {
                            (
                                "Ignoring revisions in .git-blame-ignore-revs",
                                "Show all",
                                "Stop ignoring revisions in .git-blame-ignore-revs",
                            )
                        } else {
                            (
                                "Not ignoring revisions in .git-blame-ignore-revs",
                                "Ignore",
                                "Ignore revisions in .git-blame-ignore-revs",
                            )
                        };
                        d.child(
                            hstack(4.)
                                .flex_none()
                                .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(note))
                                .child(
                                    Button::new("blame-toggle-ignore")
                                        .small()
                                        .ghost()
                                        .label(btn_label)
                                        .accessibility_label(aria)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.skip_ignored = !this.skip_ignored;
                                            this.reload(cx);
                                        })),
                                ),
                        )
                    })
                    .child(Button::new("blame-to-code").small().label("Normal view").on_click(move |e, _, cx| {
                        let r = code_route.clone();
                        hub(cx).clone().update(cx, |h, cx| h.open(account, r, e.modifiers().secondary(cx), cx));
                    }))
                    .child(Button::new("blame-to-history").small().icon(Octicon::History).label("History").on_click(
                        move |e, _, cx| {
                            let r = hist_route.clone();
                            hub(cx).clone().update(cx, |h, cx| h.open(account, r, e.modifiers().secondary(cx), cx));
                        },
                    )),
            )
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use github::code::BlameCommit;

    use super::*;

    fn range(start: usize, end: usize, oid: &str, age: u32) -> BlameRange {
        BlameRange {
            starting_line: start,
            ending_line: end,
            age,
            commit: BlameCommit { oid: oid.into(), ..Default::default() },
        }
    }

    #[test]
    fn groups_and_merges_adjacent_blame_ranges() {
        let ranges =
            vec![range(6, 10, "bbb", 5), range(1, 3, "aaa", 2), range(4, 5, "aaa", 2), range(11, 20, "ccc", 9)];
        let grouped = group_blame_ranges(&ranges, 15);
        assert_eq!(grouped.len(), 3);
        assert_eq!((grouped[0].start, grouped[0].end, grouped[0].range.commit.oid.as_str()), (1, 5, "aaa"));
        assert_eq!((grouped[1].start, grouped[1].end, grouped[1].range.commit.oid.as_str()), (6, 10, "bbb"));
        assert_eq!((grouped[2].start, grouped[2].end, grouped[2].range.commit.oid.as_str()), (11, 15, "ccc"));
    }
}
