//! Revision history and comparisons for a repository's wiki (`Route::WikiHistory`).

use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use github::models::{PullFile, User};
use gpui_kit::{prelude::*, *};
use store::{Change, OutboxState};
use sync::{
    Action, Priority, Want,
    wiki::{self as wants, Index, Version, WikiChange},
};
use ui::{
    ActiveLook, Button, ButtonVariants, Checkbox, Disableable, Octicon, Scrollbar, Spinner, WindowExt, color, octicon,
    time,
};

use super::{FRESH, OLD};
use crate::{
    Page, Route,
    bits::{
        EMPTY_LIST, counter, face, gutter, heading, hstack, leads_to, line_counts, list_box, login, page_column,
        row_height, strong, vstack,
    },
    hub,
    patch::PatchList,
    refused,
    search::Refresh,
};

const ROW_HEIGHT: f32 = 58.;
const COMPACT_ROW: f32 = 48.;

fn short_sha(sha: &str) -> &str {
    &sha[..sha.floor_char_boundary(7)]
}

fn first_line(message: &str) -> &str {
    message.lines().next().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("(no message)")
}

fn parse_compare(compare: &str) -> (Option<&str>, &str) {
    match compare.split_once("...") {
        Some((from, to)) if !from.is_empty() && !to.is_empty() => (Some(from), to),
        _ => (None, compare),
    }
}

/// Keeps at most two ticked SHAs; ticking a third unticks the oldest tick.
fn toggle_in(picked: &mut Vec<String>, sha: String) {
    if let Some(i) = picked.iter().position(|s| s == &sha) {
        picked.remove(i);
    } else {
        if picked.len() >= 2 {
            picked.remove(0);
        }
        picked.push(sha);
    }
}

/// Turns one or two ticked SHAs into the compare string (`older...newer` by position in `versions`).
fn compare_range(picked: &[String], versions: &[Version]) -> Option<String> {
    match picked {
        [only] => Some(only.clone()),
        [a, b] => {
            let pos = |sha: &str| versions.iter().position(|v| v.sha == sha);
            let (older, newer) = match (pos(a), pos(b)) {
                (Some(pa), Some(pb)) if pa < pb => (b, a),
                _ => (a, b),
            };
            Some(format!("{older}...{newer}"))
        }
        _ => None,
    }
}

/// Decodes a git path, which is C-quoted when it has quotes, backslashes, or non-ASCII bytes.
fn unquote_git_path(raw: &str) -> String {
    let raw = raw.trim();
    let Some(inner) = raw.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
        return raw.to_string();
    };
    let bytes = inner.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'\\' => (out.push(b'\\'), i += 2).0,
                b'"' => (out.push(b'"'), i += 2).0,
                b't' => (out.push(b'\t'), i += 2).0,
                b'n' => (out.push(b'\n'), i += 2).0,
                b'r' => (out.push(b'\r'), i += 2).0,
                b'0'..=b'7' if i + 3 < bytes.len() => {
                    let oct =
                        std::str::from_utf8(&bytes[i + 1..i + 4]).ok().and_then(|s| u8::from_str_radix(s, 8).ok());
                    match oct {
                        Some(b) => (out.push(b), i += 4).0,
                        None => (out.push(bytes[i + 1]), i += 2).0,
                    }
                }
                other => (out.push(other), i += 2).0,
            }
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn strip_prefix_path(raw: &str, prefix: &str) -> String {
    let decoded = unquote_git_path(raw);
    decoded.strip_prefix(prefix).unwrap_or(&decoded).to_string()
}

/// Splits the `a/... b/...` tail of a `diff --git` header into `(old, new)` paths.
fn split_diff_git(rest: &str) -> Option<(String, String)> {
    let rest = rest.trim();
    if rest.starts_with('"') {
        let bytes = rest.as_bytes();
        let mut i = 1;
        while i < bytes.len() {
            if bytes[i] == b'\\' {
                i += 2;
            } else if bytes[i] == b'"' {
                i += 1;
                break;
            } else {
                i += 1;
            }
        }
        let a = strip_prefix_path(&rest[..i], "a/");
        let b = strip_prefix_path(rest[i..].trim_start(), "b/");
        return Some((a, b));
    }
    // When the path didn't change, both halves after `a/` and `b/` are identical.
    if let Some(after_a) = rest.strip_prefix("a/")
        && after_a.len() >= 3
        && (after_a.len() - 3).is_multiple_of(2)
    {
        let mid = (after_a.len() - 3) / 2;
        if after_a.is_char_boundary(mid) && after_a[mid..].starts_with(" b/") && after_a[..mid] == after_a[mid + 3..] {
            let name = after_a[..mid].to_string();
            return Some((name.clone(), name));
        }
    }
    let (a, b) = rest.split_once(" b/")?;
    Some((strip_prefix_path(a, "a/"), strip_prefix_path(b, "b/")))
}

/// Splits git's unified diff text into one `PullFile` per changed file.
pub(crate) fn files_of(diff: &str) -> Vec<PullFile> {
    let mut out = Vec::new();
    let mut current: Option<FileAcc> = None;

    for line in diff.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            if let Some(acc) = current.take() {
                out.push(acc.finish());
            }
            let (a, b) = split_diff_git(rest).unwrap_or_default();
            current = Some(FileAcc::new(a, b));
            continue;
        }
        let Some(acc) = current.as_mut() else { continue };
        if acc.in_patch {
            if line.starts_with('+') {
                acc.additions += 1;
            } else if line.starts_with('-') {
                acc.deletions += 1;
            }
            acc.patch.push(line);
            continue;
        }
        if line.starts_with("@@") {
            acc.in_patch = true;
            acc.patch.push(line);
        } else if line.starts_with("new file mode ") {
            acc.status = Some("added");
        } else if line.starts_with("deleted file mode ") {
            acc.status = Some("removed");
        } else if let Some(from) = line.strip_prefix("rename from ") {
            acc.previous_filename = Some(unquote_git_path(from));
            acc.status = Some("renamed");
        } else if let Some(to) = line.strip_prefix("rename to ") {
            acc.filename = Some(unquote_git_path(to));
            acc.status = Some("renamed");
        } else if line.starts_with("Binary files ") || line == "GIT binary patch" {
            acc.binary = true;
        } else if let Some(path) = line.strip_prefix("--- ") {
            if path.trim() == "/dev/null" {
                acc.status.get_or_insert("added");
            } else {
                acc.old_name = Some(strip_prefix_path(path, "a/"));
            }
        } else if let Some(path) = line.strip_prefix("+++ ") {
            if path.trim() == "/dev/null" {
                acc.status.get_or_insert("removed");
            } else {
                acc.filename = Some(strip_prefix_path(path, "b/"));
            }
        }
    }
    if let Some(acc) = current {
        out.push(acc.finish());
    }
    out
}

struct FileAcc<'a> {
    header_a: String,
    header_b: String,
    old_name: Option<String>,
    filename: Option<String>,
    previous_filename: Option<String>,
    status: Option<&'static str>,
    binary: bool,
    in_patch: bool,
    additions: u64,
    deletions: u64,
    patch: Vec<&'a str>,
}

impl<'a> FileAcc<'a> {
    fn new(header_a: String, header_b: String) -> Self {
        Self {
            header_a,
            header_b,
            old_name: None,
            filename: None,
            previous_filename: None,
            status: None,
            binary: false,
            in_patch: false,
            additions: 0,
            deletions: 0,
            patch: Vec::new(),
        }
    }

    fn finish(self) -> PullFile {
        let status = self.status.unwrap_or("modified");
        let filename = match status {
            "removed" => self.old_name.or(self.filename).unwrap_or(self.header_a),
            _ => self.filename.or(self.old_name).unwrap_or(self.header_b),
        };
        let patch = (!self.binary && !self.patch.is_empty()).then(|| self.patch.join("\n"));
        PullFile {
            sha: String::new(),
            filename,
            previous_filename: self.previous_filename,
            status: status.into(),
            additions: self.additions,
            deletions: self.deletions,
            changes: self.additions + self.deletions,
            patch,
            blob_url: String::new(),
        }
    }
}

pub struct WikiHistoryPage {
    account: u64,
    repo: String,
    page: String,
    compare: String,
    keys: HashSet<String>,
    index: Option<Index>,
    last_head: String,
    /// `None` until the index tells us the file's path; `Some(None)` means the whole wiki.
    path: Option<Option<String>>,
    versions: Option<Vec<Version>>,
    picked: Vec<String>,
    diff: Option<String>,
    file_count: usize,
    additions: u64,
    deletions: u64,
    patches: Entity<PatchList>,
    /// The revert GitHub hasn't answered yet.
    asked: Option<u64>,
    error: Option<String>,
    list: ListState,
    seen: Instant,
    focus: FocusHandle,
}

impl WikiHistoryPage {
    pub fn new(
        account: u64,
        repo: String,
        page: String,
        compare: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let _ = window;
        let patches = cx.new(|_| PatchList::new(None));
        let hub_ent = hub(cx).clone();
        cx.subscribe(&hub_ent, |this, _, change: &Change, cx| match change {
            Change::Page(acc, key) if *acc == this.account && this.keys.contains(key) => this.load(None, cx),
            Change::Image(_) => cx.notify(),
            Change::Outbox(acc) if *acc == this.account => this.look(cx),
            _ => {}
        })
        .detach();

        let path = page.is_empty().then_some(None);
        let mut this = Self {
            account,
            repo,
            page,
            compare,
            keys: HashSet::new(),
            index: None,
            last_head: String::new(),
            path,
            versions: None,
            picked: vec![],
            diff: None,
            file_count: 0,
            additions: 0,
            deletions: 0,
            patches,
            asked: None,
            error: None,
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            seen: Instant::now(),
            focus: cx.focus_handle(),
        };
        this.load(Some(OLD), cx);
        this
    }

    fn want(&mut self, want: Want, max_age: u64, cx: &App) {
        self.keys.insert(want.key());
        hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
    }

    fn load(&mut self, max_age: Option<u64>, cx: &mut Context<Self>) {
        let index_want = wants::index(&self.repo);
        let index_key = index_want.key();
        if let Some(age) = max_age.or((!self.keys.contains(&index_key)).then_some(OLD)) {
            self.want(index_want, age, cx);
        }

        let store = hub(cx).read(cx).store.clone();
        self.index = store.page_as::<Index>(self.account, &index_key).ok().flatten();
        let new_head = self.index.as_ref().map(|i| i.head.clone()).unwrap_or_default();
        let head_changed = !self.last_head.is_empty() && !new_head.is_empty() && new_head != self.last_head;
        if !new_head.is_empty() {
            self.last_head = new_head;
        }
        let sub_age = if head_changed { Some(0) } else { max_age };

        if self.page.is_empty() {
            self.path = Some(None);
        } else if let Some(index) = &self.index {
            // A deleted page still has a history.
            let path = index.find(&self.page).map_or_else(|| format!("{}.md", self.page), String::from);
            self.path = Some(Some(path));
        }

        if let Some(path) = self.path.clone() {
            let hist_want = wants::history(&self.repo, path.as_deref());
            let hist_key = hist_want.key();
            if let Some(age) = sub_age.or((!self.keys.contains(&hist_key)).then_some(FRESH)) {
                self.want(hist_want, age, cx);
            }
            if let Ok(Some(list)) = store.page_as::<Vec<Version>>(self.account, &hist_key) {
                let changed = self.versions.as_ref() != Some(&list);
                let same_len = self.versions.as_ref().is_some_and(|old| old.len() == list.len());
                self.versions = Some(list);
                if changed {
                    if same_len {
                        self.list.remeasure();
                    } else {
                        self.list.reset(self.versions.as_ref().map_or(0, Vec::len));
                    }
                }
            }

            if !self.compare.is_empty() {
                let (from, to) = parse_compare(&self.compare);
                let diff_want = wants::changes(&self.repo, from, to, path.as_deref());
                let diff_key = diff_want.key();
                if let Some(age) = sub_age.or((!self.keys.contains(&diff_key)).then_some(FRESH)) {
                    self.want(diff_want, age, cx);
                }
                if let Ok(Some(diff)) = store.page_as::<String>(self.account, &diff_key)
                    && self.diff.as_deref() != Some(diff.as_str())
                {
                    let files = files_of(&diff);
                    self.file_count = files.len();
                    self.additions = files.iter().map(|f| f.additions).sum();
                    self.deletions = files.iter().map(|f| f.deletions).sum();
                    self.patches.update(cx, |p, cx| p.set_files(files, cx));
                    self.diff = Some(diff);
                }
            }
        }
        cx.notify();
    }

    /// Whether there is something to go back to.
    fn can_revert(&self) -> bool {
        let (from, to) = parse_compare(&self.compare);
        let before = || self.versions.as_ref()?.iter().skip_while(|v| v.sha != to).nth(1);
        self.file_count > 0 && (from.is_some() || before().is_some())
    }

    fn ask_to_revert(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .title("Revert these changes?")
                .description("This makes a new version of the wiki without them. The history keeps both.")
                .show_cancel(true)
                .ok_text("Revert")
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.revert(cx));
                    true
                })
        });
    }

    fn revert(&mut self, cx: &mut Context<Self>) {
        if self.asked.is_some() {
            return;
        }
        let (from, to) = parse_compare(&self.compare);
        let path = self.path.clone().flatten();
        let range =
            from.map_or_else(|| short_sha(to).into(), |from| format!("{}...{}", short_sha(from), short_sha(to)));
        let message = match &path {
            Some(path) => format!("Revert {range} on {}", wants::title(path)),
            None => format!("Revert {range}"),
        };
        let change = WikiChange::Revert { from: from.map(Into::into), to: to.into(), path, message };
        match hub(cx).read(cx).engine.create(self.account, Action::Wiki { repo: self.repo.clone(), change }) {
            Ok(id) => (self.asked, self.error) = (Some(id), None),
            Err(e) => self.error = Some(e.to_string()),
        }
        cx.notify();
    }

    /// What became of the revert.
    fn look(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.asked else { return };
        let hub_now = hub(cx).read(cx);
        let entries = hub_now.store.outbox(Some(self.account)).unwrap_or_default();
        match entries.into_iter().find(|entry| entry.id as u64 == id) {
            Some(entry) if entry.state == OutboxState::Failed => {
                let _ = hub_now.engine.take_back(&entry);
                let why = entry.error.unwrap_or_else(|| "GitHub refused, without saying why".into());
                self.error = Some(crate::refused::why(&why));
                self.asked = None;
                cx.notify();
            }
            Some(_) => {}
            None => {
                self.asked = None;
                let route =
                    Route::WikiHistory { repo: self.repo.clone(), page: self.page.clone(), compare: String::new() };
                let account = self.account;
                hub(cx).clone().update(cx, |hub, cx| hub.open_as(crate::hub::How::Replace, account, route, cx));
            }
        }
    }

    fn toggle_pick(&mut self, sha: String, cx: &mut Context<Self>) {
        toggle_in(&mut self.picked, sha);
        cx.notify();
    }

    fn open_compare(&self, background: bool, cx: &mut App) {
        let Some(versions) = &self.versions else { return };
        let Some(compare) = compare_range(&self.picked, versions) else { return };
        let route = Route::WikiHistory { repo: self.repo.clone(), page: self.page.clone(), compare };
        let account = self.account;
        hub(cx).clone().update(cx, |h, cx| h.open(account, route, background, cx));
    }

    fn page_title(&self) -> String {
        if self.page.is_empty() { "Wiki".into() } else { self.page.replace('-', " ") }
    }

    fn active_error(&self, cx: &App) -> Option<String> {
        let engine = &hub(cx).read(cx).engine;
        if let Some(path) = &self.path {
            if !self.compare.is_empty() {
                let (from, to) = parse_compare(&self.compare);
                let key = wants::changes(&self.repo, from, to, path.as_deref()).key();
                if let Some(err) = engine.page_state(self.account, &key).error {
                    return Some(err);
                }
            }
            let key = wants::history(&self.repo, path.as_deref()).key();
            if let Some(err) = engine.page_state(self.account, &key).error {
                return Some(err);
            }
        }
        let index_key = wants::index(&self.repo).key();
        engine.page_state(self.account, &index_key).error
    }

    fn author_bits(&self, version: &Version, cx: &App) -> Div {
        match version.login() {
            Some(who) => {
                let user = User {
                    login: who.into(),
                    avatar_url: format!("https://github.com/{who}.png"),
                    ..Default::default()
                };
                hstack(6.).child(face(self.account, &user, 16., cx)).child(login(self.account, who))
            }
            None => hstack(0.).child(strong(version.author.clone())),
        }
    }

    fn row(&self, index: usize, count: usize, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let Some(versions) = &self.versions else { return div().into_any_element() };
        let Some(v) = versions.get(index) else { return div().into_any_element() };
        let p = cx.palette();
        let short = short_sha(&v.sha).to_string();
        let checked = self.picked.iter().any(|s| s == &v.sha);
        let sha_pick = v.sha.clone();
        let title = first_line(&v.message).to_string();
        let when = time::ago_unix(v.time, now);

        let compare_route =
            Route::WikiHistory { repo: self.repo.clone(), page: self.page.clone(), compare: v.sha.clone() };
        let message = leads_to(
            div()
                .id(("wiki-rev-msg", index))
                .aria_label(format!("View changes for {short}"))
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .hover(|s| s.text_color(color(p.fg_link)))
                .child(title),
            self.account,
            compare_route,
        );

        let sha_box = div()
            .id(("wiki-rev-sha", index))
            .h(px(28.))
            .px(px(8.))
            .flex()
            .items_center()
            .flex_none()
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .text_size(px(12.))
            .font_family(cx.look().code_font.clone())
            .text_color(color(p.fg_muted))
            .child(short.clone());
        let sha_el = if self.page.is_empty() {
            sha_box.into_any_element()
        } else {
            let rev_route = Route::Wiki { repo: self.repo.clone(), page: self.page.clone(), rev: Some(v.sha.clone()) };
            leads_to(
                sha_box
                    .aria_label(format!("Open revision {short}"))
                    .hover(|s| s.bg(color(p.control_transparent_bg_hover)).text_color(color(p.fg_link))),
                self.account,
                rev_route,
            )
            .into_any_element()
        };

        hstack(12.)
            .id(("wiki-rev-row", index))
            .role(Role::ListItem)
            .w_full()
            .h(row_height(ROW_HEIGHT, COMPACT_ROW, cx))
            .px(px(16.))
            .when(index + 1 < count, |d| d.border_b_1().border_color(color(p.border_muted)))
            .child(
                Checkbox::new(("wiki-rev-pick", index))
                    .accessibility_label(format!("Select revision {short}"))
                    .checked(checked)
                    .on_change(cx.listener(move |this, _, _, cx| this.toggle_pick(sha_pick.clone(), cx))),
            )
            .child(vstack(2.).flex_1().min_w_0().child(message).child(
                hstack(6.).text_size(px(12.)).text_color(color(p.fg_muted)).child(self.author_bits(v, cx)).child(when),
            ))
            .child(sha_el)
            .into_any_element()
    }

    fn state_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        if let Some(err) = self.active_error(cx) {
            return vstack(10.)
                .flex_1()
                .items_center()
                .justify_center()
                .p(px(32.))
                .child(refused::failed(self.account, &err, Octicon::Alert, cx))
                .child(
                    Button::new("wiki-history-retry")
                        .small()
                        .label("Try again")
                        .on_click(cx.listener(|this, _, _, cx| this.load(Some(0), cx))),
                )
                .into_any_element();
        }
        if !self.page.is_empty() && self.index.is_some() && self.path.is_none() {
            return vstack(8.)
                .flex_1()
                .items_center()
                .justify_center()
                .p(px(32.))
                .child(div().text_color(color(p.fg_muted)).child("No revisions for this page."))
                .into_any_element();
        }
        div().flex_1().flex().items_center().justify_center().p(px(32.)).child(Spinner::new()).into_any_element()
    }

    fn list_view(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let page_route = Route::Wiki { repo: self.repo.clone(), page: self.page.clone(), rev: None };
        let back = leads_to(
            div()
                .id("wiki-history-page-link")
                .aria_label(format!("Open {}", self.page_title()))
                .text_color(color(p.fg_link))
                .hover(|s| s.underline())
                .child(self.page_title()),
            self.account,
            page_route,
        );
        let compare_btn = Button::new("wiki-compare-btn")
            .small()
            .primary()
            .label("Compare")
            .disabled(self.picked.is_empty())
            .on_click(cx.listener(|this, e: &ClickEvent, _, cx| this.open_compare(e.modifiers().secondary(cx), cx)));

        let count = self.versions.as_ref().map_or(0, Vec::len);
        let rows_height = f32::from(row_height(ROW_HEIGHT, COMPACT_ROW, cx)) * count as f32;
        let box_body: AnyElement = match &self.versions {
            Some(versions) if versions.is_empty() => vstack(8.)
                .flex_1()
                .items_center()
                .justify_center()
                .p(px(32.))
                .child(div().text_color(color(p.fg_muted)).child("No revisions yet."))
                .into_any_element(),
            Some(_) => {
                let now = time::now();
                let view = cx.entity();
                let rows =
                    list(self.list.clone(), move |i, _, cx| view.update(cx, |this, cx| this.row(i, count, now, cx)));
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(rows.size_full())
                    .child(Scrollbar::vertical(&self.list))
                    .into_any_element()
            }
            None => self.state_body(cx),
        };

        page_column(window)
            .flex_1()
            .min_h_0()
            .py(px(16.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                hstack(10.)
                    .flex_none()
                    .child(octicon(Octicon::Book, p.fg_muted).size(px(20.)))
                    .child(heading("History"))
                    .child(div().text_color(color(p.fg_muted)).child("·"))
                    .child(back)
                    .when(count > 0, |d| d.child(counter(count, p)))
                    .child(div().flex_1())
                    .child(compare_btn),
            )
            .child(list_box(if count == 0 { EMPTY_LIST } else { rows_height }, p).child(box_body))
            .into_any_element()
    }

    fn compare_view(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let (from, to) = parse_compare(&self.compare);
        let history_route =
            Route::WikiHistory { repo: self.repo.clone(), page: self.page.clone(), compare: String::new() };
        let back = leads_to(
            div()
                .id("wiki-back-to-history")
                .aria_label("Back to history")
                .text_color(color(p.fg_link))
                .hover(|s| s.underline())
                .child("Back to history"),
            self.account,
            history_route,
        );

        let now = time::now();
        let detail: AnyElement = match from {
            Some(older) => hstack(8.)
                .text_color(color(p.fg_muted))
                .child("Comparing")
                .child(div().font_family(cx.look().code_font.clone()).child(format!(
                    "{}…{}",
                    short_sha(older),
                    short_sha(to)
                )))
                .into_any_element(),
            None => match self.versions.as_ref().and_then(|list| list.iter().find(|v| v.sha == to)) {
                Some(v) => vstack(4.)
                    .child(div().font_weight(FontWeight::MEDIUM).child(first_line(&v.message).to_string()))
                    .child(
                        hstack(8.)
                            .text_size(px(12.))
                            .text_color(color(p.fg_muted))
                            .child(self.author_bits(v, cx))
                            .child(time::ago_unix(v.time, now))
                            .child(div().font_family(cx.look().code_font.clone()).child(short_sha(&v.sha).to_string())),
                    )
                    .into_any_element(),
                None => div()
                    .font_family(cx.look().code_font.clone())
                    .text_color(color(p.fg_muted))
                    .child(short_sha(to).to_string())
                    .into_any_element(),
            },
        };

        let revert = self.can_revert().then(|| {
            Button::new("revert-wiki")
                .small()
                .label("Revert these changes")
                .loading(self.asked.is_some())
                .disabled(self.asked.is_some())
                .on_click(cx.listener(|this, _, window, cx| this.ask_to_revert(window, cx)))
        });
        let card = vstack(8.)
            .flex_none()
            .mx(gutter(window))
            .mt(px(16.))
            .p(px(16.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .bg(color(p.bg_muted))
            .child(hstack(12.).child(heading("Changes")).child(div().flex_1()).child(back).children(revert))
            .child(detail)
            .children(self.error.clone().map(|text| crate::repos::trouble(text, cx)))
            .when(self.diff.is_some(), |d| {
                let words = format!(
                    "Showing {} changed {}",
                    self.file_count,
                    if self.file_count == 1 { "file" } else { "files" }
                );
                d.child(
                    hstack(8.)
                        .pt(px(10.))
                        .mt(px(2.))
                        .border_t_1()
                        .border_color(color(p.border_muted))
                        .text_color(color(p.fg_muted))
                        .child(words)
                        .child(line_counts(self.additions, self.deletions, p)),
                )
            });

        let body: AnyElement = match &self.diff {
            Some(_) if self.file_count == 0 => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .p(px(32.))
                .text_color(color(p.fg_muted))
                .child("No changes.")
                .into_any_element(),
            Some(_) => div().flex_1().min_h_0().child(self.patches.clone()).into_any_element(),
            None => self.state_body(cx),
        };

        div().flex_1().min_h_0().flex().flex_col().child(card).child(body).into_any_element()
    }
}

impl Focusable for WikiHistoryPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for WikiHistoryPage {
    fn route(&self) -> Option<Route> {
        Some(Route::WikiHistory { repo: self.repo.clone(), page: self.page.clone(), compare: self.compare.clone() })
    }

    fn title(&self, _: &App) -> SharedString {
        Route::WikiHistory { repo: self.repo.clone(), page: self.page.clone(), compare: self.compare.clone() }
            .title()
            .into()
    }

    fn heading(&self, _: &App) -> SharedString {
        let name = if self.page.is_empty() {
            "Wiki history".to_string()
        } else {
            format!("History of {}", self.page.replace('-', " "))
        };
        format!("{} · {name}", self.repo.replace('/', " / ")).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Book, cx.palette().fg_muted)
    }
}

impl Render for WikiHistoryPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let away = self.seen.elapsed() > Duration::from_secs(FRESH);
        self.seen = Instant::now();
        if away {
            cx.defer_in(window, |this, _, cx| this.load(Some(OLD), cx));
        }

        let body = if self.compare.is_empty() { self.list_view(window, cx) } else { self.compare_view(window, cx) };
        div()
            .id("wiki-history-page")
            .key_context("Search")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(cx.palette().bg_default))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.load(Some(0), cx)))
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn splits_new_modified_deleted_and_binary_files() {
        let diff = "\
diff --git a/Home.md b/Home.md
index 1111111..2222222 100644
--- a/Home.md
+++ b/Home.md
@@ -1,2 +1,3 @@
 # Rocket
-Old line
+New line
+Extra line
diff --git a/New Page.md b/New Page.md
new file mode 100644
index 0000000..3333333
--- /dev/null
+++ b/New Page.md
@@ -0,0 +1,2 @@
+# Hello
+World
diff --git a/Old.md b/Old.md
deleted file mode 100644
index 4444444..0000000
--- a/Old.md
+++ /dev/null
@@ -1 +0,0 @@
-bye
diff --git a/images/diagram.png b/images/diagram.png
new file mode 100644
index 0000000..5555555
Binary files /dev/null and b/images/diagram.png differ
";
        let files = files_of(diff);
        assert_eq!(files.len(), 4);

        assert_eq!(files[0].filename, "Home.md");
        assert_eq!(files[0].status, "modified");
        assert_eq!((files[0].additions, files[0].deletions, files[0].changes), (2, 1, 3));
        assert!(files[0].patch.as_deref().unwrap().starts_with("@@ -1,2 +1,3 @@"));

        assert_eq!(files[1].filename, "New Page.md");
        assert_eq!(files[1].status, "added");
        assert_eq!((files[1].additions, files[1].deletions), (2, 0));

        assert_eq!(files[2].filename, "Old.md");
        assert_eq!(files[2].status, "removed");
        assert_eq!((files[2].additions, files[2].deletions), (0, 1));

        assert_eq!(files[3].filename, "images/diagram.png");
        assert_eq!(files[3].status, "added");
        assert_eq!(files[3].patch, None);
        assert_eq!((files[3].additions, files[3].deletions), (0, 0));
    }

    #[test]
    fn handles_quoted_paths_and_hunk_lines_starting_with_markers() {
        let diff = "\
diff --git \"a/API \\\"v2\\\" \\303\\234bersicht.md\" \"b/API \\\"v2\\\" \\303\\234bersicht.md\"
index 1111111..2222222 100644
--- \"a/API \\\"v2\\\" \\303\\234bersicht.md\"
+++ \"b/API \\\"v2\\\" \\303\\234bersicht.md\"
@@ -1,3 +1,3 @@
 title
--- removed dashes
+++ added pluses
 end
";
        let files = files_of(diff);
        assert_eq!(files.len(), 1);
        let file = &files[0];
        assert_eq!(file.filename, "API \"v2\" Übersicht.md");
        assert_eq!(file.status, "modified");
        assert_eq!((file.additions, file.deletions), (1, 1));
        let patch = file.patch.as_deref().unwrap();
        assert!(patch.contains("--- removed dashes"));
        assert!(patch.contains("+++ added pluses"));
    }

    #[test]
    fn picks_at_most_two_and_orders_older_left() {
        let versions: Vec<Version> = ["newest", "middle", "oldest"]
            .into_iter()
            .map(|sha| Version { sha: sha.into(), ..Default::default() })
            .collect();
        let mut picked = vec![];
        toggle_in(&mut picked, "newest".into());
        assert_eq!(compare_range(&picked, &versions).as_deref(), Some("newest"));
        toggle_in(&mut picked, "oldest".into());
        assert_eq!(compare_range(&picked, &versions).as_deref(), Some("oldest...newest"));
        // Ticking a third unticks the oldest tick ("newest").
        toggle_in(&mut picked, "middle".into());
        assert_eq!(picked, vec!["oldest", "middle"]);
        assert_eq!(compare_range(&picked, &versions).as_deref(), Some("oldest...middle"));
        // Unticking removes it.
        toggle_in(&mut picked, "oldest".into());
        assert_eq!(picked, vec!["middle"]);
    }
}
