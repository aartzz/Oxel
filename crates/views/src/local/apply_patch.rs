//! Previewing and applying patches (from files, the clipboard, or a GitHub address) in the History tab.

use std::{
    collections::{BTreeSet, HashSet},
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use git::{Becomes, GitError, Patch, PatchCommit, PatchFile};
use github::models::PullFile;
use gpui_kit::{prelude::*, *};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, Input, InputEvent, InputState, Octicon, Spinner, color, octicon,
};

use super::{
    BusyOp, LocalPage, LocalTab,
    gone::Gone,
    util::{describe_git_error, next_question},
};
use crate::{
    bits::{hstack, icon_button, strong, tag, vstack},
    hub,
    patch::PatchList,
};

const MAX_LINE_CHARS: usize = 200;
const MAX_BODY_LINES: usize = 12;

/// Returns the trimmed address if the clipboard holds a single `https://` line.
pub(super) fn clipboard_address(text: &str) -> Option<&str> {
    let trimmed = text.trim();
    (trimmed.starts_with("https://") && !trimmed.contains(['\n', '\r'])).then_some(trimmed)
}

/// Joins patch files in the order of their names, each non-empty file ending with a newline.
pub(super) fn join_patch_files(mut files: Vec<(String, Vec<u8>)>) -> Vec<u8> {
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = Vec::new();
    for (_, bytes) in files {
        if bytes.is_empty() {
            continue;
        }
        out.extend_from_slice(&bytes);
        if !bytes.ends_with(b"\n") {
            out.push(b'\n');
        }
    }
    out
}

fn read_patch_files(mut paths: Vec<PathBuf>) -> Result<Vec<u8>, String> {
    paths.sort_by(|a, b| {
        let an = a.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let bn = b.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        an.cmp(&bn).then_with(|| a.cmp(b))
    });
    let mut total: u64 = 0;
    for path in &paths {
        let meta = fs::metadata(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
        let len = meta.len();
        if len > git::LARGEST_PATCH as u64 || total.saturating_add(len) > git::LARGEST_PATCH as u64 {
            return Err("This patch is larger than 50 MB.".into());
        }
        total += len;
    }
    let mut named = Vec::with_capacity(paths.len());
    for path in paths {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        let bytes = fs::read(&path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
        named.push((name, bytes));
    }
    Ok(join_patch_files(named))
}

/// Summary line for a loaded patch, e.g. "3 commits by Jörg Fremd, 5 files changed".
pub(super) fn patch_summary(commits: &[PatchCommit], can_commit: bool) -> String {
    let paths: BTreeSet<&str> = commits.iter().flat_map(|c| &c.files).map(|f| f.path.as_str()).collect();
    let files_words = match paths.len() {
        1 => "1 file changed".to_owned(),
        n => format!("{n} files changed"),
    };
    if !can_commit {
        return files_words;
    }
    let active: Vec<&PatchCommit> = commits.iter().filter(|c| !c.files.is_empty()).collect();
    let commits_words = match active.len() {
        1 => "1 commit".to_owned(),
        n => format!("{n} commits"),
    };
    let mut authors: Vec<&str> = Vec::new();
    for commit in active {
        let author = commit.author.trim();
        if !author.is_empty() && !authors.contains(&author) {
            authors.push(author);
        }
    }
    match authors.as_slice() {
        [] => format!("{commits_words}, {files_words}"),
        [one] => format!("{commits_words} by {one}, {files_words}"),
        [first, second] => format!("{commits_words} by {first} and {second}, {files_words}"),
        [first, rest @ ..] => format!("{commits_words} by {first} and {} others, {files_words}", rest.len()),
    }
}

fn is_sensitive_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    name == ".gitattributes" || name == ".gitmodules" || lower.starts_with(".github/workflows/")
}

/// Warnings for files with notable mode changes or sensitive git/GitHub paths.
pub(super) fn patch_warnings(commits: &[PatchCommit]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut push = |msg: String| {
        if seen.insert(msg.clone()) {
            out.push(msg);
        }
    };
    for commit in commits {
        for file in &commit.files {
            if let Some(becomes) = file.becomes {
                let kind = match becomes {
                    Becomes::Program => "a program",
                    Becomes::Link => "a link",
                    Becomes::Submodule => "a submodule",
                };
                push(format!("makes {} {kind}", file.path));
            }
            if is_sensitive_path(&file.path) {
                push(format!("changes {}", file.path));
            }
        }
    }
    out
}

pub(super) fn patch_files_to_pull_files(files: &[PatchFile]) -> Vec<PullFile> {
    files
        .iter()
        .map(|f| {
            let (additions, deletions) = f.lines.map_or((0, 0), |(a, d)| (a as u64, d as u64));
            let status = if f.new {
                "added"
            } else if f.deleted {
                "removed"
            } else {
                "modified"
            }
            .to_string();
            PullFile {
                sha: String::new(),
                filename: f.path.clone(),
                previous_filename: None,
                status,
                additions,
                deletions,
                changes: additions + deletions,
                patch: (!f.diff.is_empty()).then(|| f.diff.clone()),
                blob_url: String::new(),
            }
        })
        .collect()
}

pub(super) fn cut_line(text: &str, max_chars: usize) -> String {
    let flat: String = text.chars().map(|c| if matches!(c, '\n' | '\r') { ' ' } else { c }).collect();
    let trimmed = flat.trim();
    let mut chars = trimmed.chars();
    let taken: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() { format!("{taken}…") } else { taken }
}

pub(super) fn cut_body(text: &str, max_chars: usize, max_lines: usize) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut all = text.lines();
    for line in all.by_ref().take(max_lines) {
        let mut chars = line.chars();
        let taken: String = chars.by_ref().take(max_chars).collect();
        if chars.next().is_some() {
            lines.push(format!("{taken}…"));
        } else {
            lines.push(taken);
        }
    }
    if all.next().is_some() {
        lines.push("…".into());
    }
    lines.join("\n")
}

fn author_line(commit: &PatchCommit) -> Option<String> {
    let name = cut_line(&commit.author, 100);
    let email = cut_line(&commit.email, 100);
    match (name.is_empty(), email.is_empty()) {
        (true, true) => None,
        (false, true) => Some(name),
        (true, false) => Some(format!("<{email}>")),
        (false, false) => Some(format!("{name} <{email}>")),
    }
}

pub(super) struct ApplyPatchView {
    address: Entity<InputState>,
    loading: bool,
    loading_label: &'static str,
    error: Option<String>,
    patch: Option<Patch>,
    selected: usize,
    warnings: Vec<String>,
    summary: String,
    patch_list: Entity<PatchList>,
    seq: u64,
    _sub: Subscription,
}

impl LocalPage {
    pub(super) fn open_apply_patch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_tab(LocalTab::History, window, cx);
        self.history.find = None;
        self.history.file = None;
        self.history.compare = None;
        self.bisect.form = None;
        self.clear_find_results(cx);

        let address =
            cx.new(|cx| InputState::new(window, cx).placeholder("https://github.com/owner/repo/pull/123.patch"));
        let sub = cx.subscribe_in(&address, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.fetch_patch_from_input(cx);
            }
        });
        let patch_list = cx.new(|_| PatchList::new(None));
        self.history.apply_patch = Some(ApplyPatchView {
            address,
            loading: false,
            loading_label: "Reading patch…",
            error: None,
            patch: None,
            selected: 0,
            warnings: vec![],
            summary: String::new(),
            patch_list,
            seq: 0,
            _sub: sub,
        });
        self.focus.clone().focus(window, cx);
        cx.notify();
    }

    pub(super) fn close_apply_patch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.history.apply_patch = None;
        self.reload_history(cx);
        self.focus.clone().focus(window, cx);
        cx.notify();
    }

    fn reset_apply_patch(&mut self, cx: &mut Context<Self>) {
        let Some(view) = &mut self.history.apply_patch else { return };
        view.seq = next_question();
        view.loading = false;
        view.error = None;
        view.patch = None;
        view.selected = 0;
        view.warnings.clear();
        view.summary.clear();
        let patch_list = view.patch_list.clone();
        patch_list.update(cx, |list, cx| list.set_files(vec![], cx));
        cx.notify();
    }

    fn choose_patch_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else { return };
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Choose patch files".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else { return };
            if paths.is_empty() {
                return;
            }
            let seq = match this.update(cx, |this, cx| {
                let view = this.history.apply_patch.as_mut()?;
                view.seq = next_question();
                view.loading = true;
                view.loading_label = "Reading patch…";
                view.error = None;
                view.patch = None;
                cx.notify();
                Some(view.seq)
            }) {
                Ok(Some(seq)) => seq,
                _ => return,
            };
            let work = cx.background_executor().spawn(async move {
                let bytes = read_patch_files(paths)?;
                repo.read_patch(&bytes).map_err(|e| describe_git_error(&e).0)
            });
            let res = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.history.apply_patch.as_ref().is_some_and(|v| v.seq == seq) {
                    this.finish_load_patch(res, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn paste_patch_from_clipboard(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else { return };
        if self.history.apply_patch.is_none() {
            return;
        }
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            if let Some(view) = &mut self.history.apply_patch {
                view.error = Some("The clipboard has no text.".into());
                cx.notify();
            }
            return;
        };
        if text.trim().is_empty() {
            if let Some(view) = &mut self.history.apply_patch {
                view.error = Some("The clipboard has no text.".into());
                cx.notify();
            }
            return;
        }
        if let Some(url) = clipboard_address(&text) {
            self.fetch_patch_url(url.to_owned(), cx);
            return;
        }
        let Some(view) = &mut self.history.apply_patch else { return };
        view.seq = next_question();
        let seq = view.seq;
        view.loading = true;
        view.loading_label = "Reading patch…";
        view.error = None;
        view.patch = None;
        cx.notify();

        let bytes = text.into_bytes();
        let work = cx.background_spawn(async move { repo.read_patch(&bytes).map_err(|e| describe_git_error(&e).0) });
        cx.spawn(async move |this, cx| {
            let res = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.history.apply_patch.as_ref().is_some_and(|v| v.seq == seq) {
                    this.finish_load_patch(res, cx);
                }
            });
        })
        .detach();
    }

    fn fetch_patch_from_input(&mut self, cx: &mut Context<Self>) {
        let Some(view) = &self.history.apply_patch else { return };
        let url = view.address.read(cx).value().trim().to_owned();
        if url.is_empty() {
            return;
        }
        self.fetch_patch_url(url, cx);
    }

    fn fetch_patch_url(&mut self, url: String, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else { return };
        let Some(view) = &mut self.history.apply_patch else { return };
        view.seq = next_question();
        let seq = view.seq;
        view.loading = true;
        view.loading_label = "Getting patch…";
        view.error = None;
        view.patch = None;
        let account = hub(cx).read(cx).main_account().map_or(0, |a| a.id);
        let rx = hub(cx).read(cx).engine.patch_at(account, url, git::LARGEST_PATCH);
        cx.notify();

        cx.spawn(async move |this, cx| {
            let fetched = match rx.recv().await {
                Ok(res) => res,
                Err(_) => Err("Could not get the patch.".into()),
            };
            let res = match fetched {
                Ok(bytes) => {
                    cx.background_executor()
                        .spawn(async move { repo.read_patch(&bytes).map_err(|e| describe_git_error(&e).0) })
                        .await
                }
                Err(err) => Err(err),
            };
            let _ = this.update(cx, |this, cx| {
                if this.history.apply_patch.as_ref().is_some_and(|v| v.seq == seq) {
                    this.finish_load_patch(res, cx);
                }
            });
        })
        .detach();
    }

    fn finish_load_patch(&mut self, res: Result<Patch, String>, cx: &mut Context<Self>) {
        let Some(view) = &mut self.history.apply_patch else { return };
        view.loading = false;
        match res {
            Ok(patch) => {
                view.error = None;
                view.summary = patch_summary(&patch.commits, patch.can_commit);
                view.warnings = patch_warnings(&patch.commits);
                let selected = patch.commits.iter().position(|c| !c.files.is_empty()).unwrap_or(0);
                view.selected = selected;
                let files =
                    patch.commits.get(selected).map(|c| patch_files_to_pull_files(&c.files)).unwrap_or_default();
                let patch_list = view.patch_list.clone();
                view.patch = Some(patch);
                patch_list.update(cx, |list, cx| list.set_files(files, cx));
            }
            Err(err) => {
                view.patch = None;
                view.error = Some(err);
                let patch_list = view.patch_list.clone();
                patch_list.update(cx, |list, cx| list.set_files(vec![], cx));
            }
        }
        cx.notify();
    }

    fn select_patch_commit(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(view) = &mut self.history.apply_patch else { return };
        let Some(patch) = &view.patch else { return };
        if ix >= patch.commits.len() {
            return;
        }
        view.selected = ix;
        let files = patch_files_to_pull_files(&patch.commits[ix].files);
        let patch_list = view.patch_list.clone();
        patch_list.update(cx, |list, cx| list.set_files(files, cx));
        cx.notify();
    }

    fn apply_patch_as_commits(&mut self, cx: &mut Context<Self>) {
        let Some(patch) = self.history.apply_patch.as_ref().and_then(|v| v.patch.clone()) else { return };
        if self.busy.is_some() || self.operation.is_some() {
            return;
        }
        if let Some(view) = &mut self.history.apply_patch {
            view.error = None;
        }
        let started_op = Arc::new(AtomicBool::new(false));
        let started_flag = started_op.clone();
        self.run_mutation_then(
            BusyOp::Patch,
            true,
            move |repo| {
                let res = repo.apply_as_commits(&patch);
                if res.is_err() && repo.operation().ok().flatten().is_some() {
                    started_flag.store(true, Ordering::Relaxed);
                }
                res
            },
            move |this, res, cx| {
                let op_started = started_op.load(Ordering::Relaxed);
                match res {
                    Ok(()) => {
                        this.history.apply_patch = None;
                        this.reload_history(cx);
                        false
                    }
                    Err(GitError::InvalidInput(msg)) if !op_started => {
                        if let Some(view) = &mut this.history.apply_patch {
                            view.error = Some(msg.clone());
                        }
                        true
                    }
                    Err(err) => {
                        this.history.apply_patch = None;
                        if op_started || matches!(err, GitError::Conflict(_)) {
                            this.tab = LocalTab::Changes;
                            this.branch_picker_open = false;
                        } else {
                            this.reload_history(cx);
                        }
                        false
                    }
                }
            },
            cx,
        );
    }

    fn apply_patch_as_changes(&mut self, cx: &mut Context<Self>) {
        let Some(patch) = self.history.apply_patch.as_ref().and_then(|v| v.patch.clone()) else { return };
        if self.busy.is_some() || self.operation.is_some() {
            return;
        }
        if let Some(view) = &mut self.history.apply_patch {
            view.error = None;
        }
        let last = self.gone.clone();
        self.run_mutation_then(
            BusyOp::Patch,
            false,
            move |repo| {
                let applied = repo.apply_as_changes(&patch)?;
                *last.lock().unwrap() = Some(Gone::Applied(applied));
                Ok(())
            },
            move |this, res, cx| match res {
                Ok(()) => {
                    this.history.apply_patch = None;
                    this.tab = LocalTab::Changes;
                    this.branch_picker_open = false;
                    false
                }
                Err(GitError::InvalidInput(msg)) => {
                    if let Some(view) = &mut this.history.apply_patch {
                        view.error = Some(msg.clone());
                    }
                    true
                }
                Err(_) => {
                    this.history.apply_patch = None;
                    this.reload_history(cx);
                    false
                }
            },
            cx,
        );
    }

    pub(super) fn render_apply_patch(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let view = self.history.apply_patch.as_ref()?;
        let p = cx.palette();
        let busy = self.busy.is_some();
        let applying = self.busy == Some(BusyOp::Patch);
        let can_apply = !busy && self.operation.is_none();

        let header = hstack(8.)
            .w_full()
            .flex_wrap()
            .px(px(16.))
            .py(px(8.))
            .bg(color(p.bg_default))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(div().flex_none().child(strong("Apply a patch")))
            .child(div().flex_1())
            .when_some(view.patch.as_ref(), |d, patch| {
                d.child(
                    Button::new("apply-patch-other")
                        .small()
                        .label("Other patch")
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, _, cx| this.reset_apply_patch(cx))),
                )
                .when(patch.can_commit, |d| {
                    d.child(
                        Button::new("apply-patch-changes")
                            .small()
                            .label("Apply as changes")
                            .loading(applying)
                            .disabled(!can_apply)
                            .on_click(cx.listener(|this, _, _, cx| this.apply_patch_as_changes(cx))),
                    )
                    .child(
                        Button::new("apply-patch-commits")
                            .small()
                            .primary()
                            .label("Apply as commits")
                            .loading(applying)
                            .disabled(!can_apply)
                            .on_click(cx.listener(|this, _, _, cx| this.apply_patch_as_commits(cx))),
                    )
                })
                .when(!patch.can_commit, |d| {
                    d.child(
                        Button::new("apply-patch-changes")
                            .small()
                            .primary()
                            .label("Apply as changes")
                            .loading(applying)
                            .disabled(!can_apply)
                            .on_click(cx.listener(|this, _, _, cx| this.apply_patch_as_changes(cx))),
                    )
                })
            })
            .child(icon_button("apply-patch-close", Octicon::X, "Close apply patch", p).on_click(cx.listener(
                |this, _, window, cx| {
                    this.close_apply_patch(window, cx);
                },
            )));

        let body: AnyElement = if view.loading {
            vstack(8.)
                .flex_1()
                .items_center()
                .justify_center()
                .child(Spinner::new())
                .child(div().text_color(color(p.fg_muted)).child(view.loading_label))
                .into_any_element()
        } else if let Some(patch) = &view.patch {
            let error_bar = view.error.as_ref().map(|err| {
                hstack(8.)
                    .w_full()
                    .px(px(16.))
                    .py(px(8.))
                    .bg(color(p.bg_danger_muted))
                    .border_b_1()
                    .border_color(color(p.border_danger_muted))
                    .child(octicon(Octicon::Stop, p.fg_danger))
                    .child(
                        div().flex_1().min_w_0().text_size(px(12.)).text_color(color(p.fg_danger)).child(err.clone()),
                    )
            });

            let no_author_bar = (!patch.can_commit).then(|| {
                hstack(8.)
                    .w_full()
                    .px(px(16.))
                    .py(px(6.))
                    .bg(color(p.bg_muted))
                    .border_b_1()
                    .border_color(color(p.border_muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.))
                            .text_color(color(p.fg_muted))
                            .child("This patch names no author, so it can only be applied as changes."),
                    )
            });

            let warnings_bar = (!view.warnings.is_empty()).then(|| {
                vstack(4.)
                    .w_full()
                    .px(px(16.))
                    .py(px(8.))
                    .bg(color(p.bg_attention_muted))
                    .border_b_1()
                    .border_color(color(p.border_attention_muted))
                    .children(view.warnings.iter().map(|w| {
                        hstack(6.).w_full().child(octicon(Octicon::Alert, p.fg_attention).size(px(14.))).child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(color(p.fg_default))
                                .child(cut_line(w, MAX_LINE_CHARS)),
                        )
                    }))
            });

            let summary_bar = div()
                .w_full()
                .px(px(16.))
                .py(px(8.))
                .bg(color(p.bg_muted))
                .border_b_1()
                .border_color(color(p.border_muted))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.))
                        .child(cut_line(&view.summary, MAX_LINE_CHARS)),
                );

            let commits_list = vstack(0.)
                .id("apply-patch-commits")
                .w_full()
                .max_h(px(240.))
                .overflow_y_scroll()
                .border_b_1()
                .border_color(color(p.border_default))
                .children(patch.commits.iter().enumerate().map(|(i, commit)| {
                    let selected = view.selected == i;
                    let cover = commit.files.is_empty();
                    let subject = {
                        let s = cut_line(&commit.subject, MAX_LINE_CHARS);
                        if s.is_empty() {
                            if patch.can_commit { "(no subject)".to_owned() } else { "Changes".to_owned() }
                        } else {
                            s
                        }
                    };
                    let author = author_line(commit);
                    let date = cut_line(&commit.date, 80);
                    let body_text = {
                        let trimmed = commit.body.trim();
                        if trimmed.is_empty() { None } else { Some(cut_body(trimmed, MAX_LINE_CHARS, MAX_BODY_LINES)) }
                    };
                    let file_label = match commit.files.len() {
                        1 => "1 file".to_owned(),
                        n => format!("{n} files"),
                    };

                    vstack(3.)
                        .id(("apply-patch-commit", i))
                        .role(Role::ListItem)
                        .aria_label(subject.clone())
                        .aria_selected(selected)
                        .w_full()
                        .px(px(16.))
                        .py(px(8.))
                        .border_b_1()
                        .border_color(color(p.border_muted))
                        .cursor_pointer()
                        .when(selected, |d| d.bg(color(p.control_transparent_bg_selected)))
                        .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                        .on_click(cx.listener(move |this, _, _, cx| this.select_patch_commit(i, cx)))
                        .child(
                            hstack(8.)
                                .w_full()
                                .child(
                                    div().flex_1().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(subject),
                                )
                                .when(cover, |d| {
                                    d.child(tag("left out, it changes no files", p.fg_muted, p.border_default))
                                })
                                .when(!cover, |d| {
                                    d.child(
                                        div()
                                            .flex_none()
                                            .text_size(px(12.))
                                            .text_color(color(p.fg_muted))
                                            .child(file_label),
                                    )
                                }),
                        )
                        .when(author.is_some() || !date.is_empty(), |d| {
                            d.child(
                                hstack(6.)
                                    .w_full()
                                    .flex_wrap()
                                    .text_size(px(12.))
                                    .text_color(color(p.fg_muted))
                                    .children(author.map(|a| div().min_w_0().truncate().child(a)))
                                    .when(
                                        commit.author.trim().len() + commit.email.trim().len() > 0 && !date.is_empty(),
                                        |d| d.child("·"),
                                    )
                                    .when(!date.is_empty(), |d| d.child(date)),
                            )
                        })
                        .children(
                            body_text.map(|text| {
                                div().pt(px(2.)).text_size(px(12.)).text_color(color(p.fg_muted)).child(text)
                            }),
                        )
                }));

            let selected_is_cover = patch.commits.get(view.selected).is_some_and(|c| c.files.is_empty());
            let diff_area: AnyElement = if selected_is_cover {
                vstack(8.)
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .child(div().text_color(color(p.fg_muted)).child("Left out, it changes no files."))
                    .into_any_element()
            } else {
                div().flex_1().min_h_0().w_full().child(view.patch_list.clone()).into_any_element()
            };

            vstack(0.)
                .flex_1()
                .min_h_0()
                .w_full()
                .children(error_bar)
                .children(no_author_bar)
                .children(warnings_bar)
                .child(summary_bar)
                .child(commits_list)
                .child(diff_area)
                .into_any_element()
        } else {
            let error_box = view.error.as_ref().map(|err| {
                hstack(8.)
                    .w_full()
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(6.))
                    .bg(color(p.bg_danger_muted))
                    .border_1()
                    .border_color(color(p.border_danger_muted))
                    .child(octicon(Octicon::Stop, p.fg_danger))
                    .child(
                        div().flex_1().min_w_0().text_size(px(12.)).text_color(color(p.fg_danger)).child(err.clone()),
                    )
            });

            div()
                .flex_1()
                .w_full()
                .flex()
                .justify_center()
                .px(px(24.))
                .py(px(32.))
                .child(
                    vstack(16.)
                        .w_full()
                        .max_w(px(600.))
                        .child(div().text_color(color(p.fg_muted)).child(
                            "Look through a patch from files, the clipboard, or a GitHub address before applying it.",
                        ))
                        .children(error_box)
                        .child(
                            hstack(8.)
                                .flex_wrap()
                                .child(
                                    Button::new("apply-patch-choose")
                                        .icon(Octicon::File)
                                        .label("Choose a file…")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.choose_patch_files(window, cx);
                                        })),
                                )
                                .child(
                                    Button::new("apply-patch-paste")
                                        .icon(Octicon::Paste)
                                        .label("Paste from the clipboard")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.paste_patch_from_clipboard(cx);
                                        })),
                                ),
                        )
                        .child(
                            hstack(8.).w_full().child(div().flex_1().min_w_0().child(Input::new(&view.address))).child(
                                Button::new("apply-patch-get").label("Get it").on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.fetch_patch_from_input(cx);
                                    },
                                )),
                            ),
                        ),
                )
                .into_any_element()
        };

        Some(vstack(0.).size_full().child(header).child(body).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use git::{Becomes, PatchCommit, PatchFile};

    use super::{
        clipboard_address, cut_body, cut_line, join_patch_files, patch_files_to_pull_files, patch_summary,
        patch_warnings,
    };

    fn make_file(path: &str, becomes: Option<Becomes>) -> PatchFile {
        PatchFile { path: path.into(), lines: Some((1, 0)), new: false, deleted: false, becomes, diff: String::new() }
    }

    fn make_commit(author: &str, files: Vec<PatchFile>) -> PatchCommit {
        let mut c = PatchCommit::default();
        c.subject = "Change".into();
        c.author = author.into();
        c.email = "a@example.com".into();
        c.files = files;
        c
    }

    #[test]
    fn clipboard_address_matches_single_https_line() {
        assert_eq!(
            clipboard_address("https://github.com/owner/repo/pull/123.patch"),
            Some("https://github.com/owner/repo/pull/123.patch")
        );
        assert_eq!(
            clipboard_address("  https://github.com/owner/repo/commit/abc.patch\n"),
            Some("https://github.com/owner/repo/commit/abc.patch")
        );
        assert_eq!(clipboard_address("http://github.com/owner/repo/pull/1.patch"), None);
        assert_eq!(clipboard_address("https://github.com/a/b\nhttps://github.com/c/d"), None);
        assert_eq!(clipboard_address("From abc\nSubject: hi"), None);
        assert_eq!(clipboard_address(""), None);
    }

    #[test]
    fn joining_patch_files_sorts_by_name_and_ends_each_with_newline() {
        let joined = join_patch_files(vec![
            ("0002-second.patch".into(), b"second".to_vec()),
            ("0001-first.patch".into(), b"first\n".to_vec()),
            ("0003-empty.patch".into(), vec![]),
            ("0004-third.patch".into(), b"third".to_vec()),
        ]);
        assert_eq!(joined, b"first\nsecond\nthird\n");
    }

    #[test]
    fn summary_formats_commits_authors_and_unique_files() {
        let commits = vec![
            make_commit("Jörg Fremd", vec![make_file("a.rs", None), make_file("b.rs", None)]),
            make_commit("Jörg Fremd", vec![make_file("b.rs", None), make_file("c.rs", None)]),
            make_commit("Jörg Fremd", vec![make_file("d.rs", None), make_file("e.rs", None)]),
        ];
        assert_eq!(patch_summary(&commits, true), "3 commits by Jörg Fremd, 5 files changed");

        // Cover letter with no files is not counted as a commit.
        let with_cover =
            vec![make_commit("Cover Author", vec![]), make_commit("Jörg Fremd", vec![make_file("only.rs", None)])];
        assert_eq!(patch_summary(&with_cover, true), "1 commit by Jörg Fremd, 1 file changed");

        // Two and three authors.
        let two =
            vec![make_commit("Ada", vec![make_file("a.rs", None)]), make_commit("Bob", vec![make_file("b.rs", None)])];
        assert_eq!(patch_summary(&two, true), "2 commits by Ada and Bob, 2 files changed");

        let three = vec![
            make_commit("Ada", vec![make_file("a.rs", None)]),
            make_commit("Bob", vec![make_file("b.rs", None)]),
            make_commit("Cyd", vec![make_file("c.rs", None)]),
        ];
        assert_eq!(patch_summary(&three, true), "3 commits by Ada and 2 others, 3 files changed");

        // Plain diff without author.
        let plain = vec![make_commit("", vec![make_file("a.rs", None), make_file("b.rs", None)])];
        assert_eq!(patch_summary(&plain, false), "2 files changed");
    }

    #[test]
    fn warnings_flag_becomes_and_sensitive_paths_without_duplicates() {
        let commits = vec![
            make_commit(
                "Ada",
                vec![
                    make_file("src/main.rs", None),
                    make_file("run.sh", Some(Becomes::Program)),
                    make_file("x", Some(Becomes::Link)),
                    make_file("sub", Some(Becomes::Submodule)),
                    make_file(".gitmodules", None),
                    make_file("dir/.gitattributes", None),
                    make_file(".github/workflows/ci.yml", None),
                ],
            ),
            make_commit("Ada", vec![make_file("run.sh", Some(Becomes::Program)), make_file(".gitmodules", None)]),
        ];
        assert_eq!(
            patch_warnings(&commits),
            vec![
                "makes run.sh a program",
                "makes x a link",
                "makes sub a submodule",
                "changes .gitmodules",
                "changes dir/.gitattributes",
                "changes .github/workflows/ci.yml",
            ]
        );
    }

    #[test]
    fn patch_files_convert_to_pull_files() {
        let files = vec![
            PatchFile {
                path: "new.rs".into(),
                lines: Some((3, 0)),
                new: true,
                deleted: false,
                becomes: None,
                diff: "@@ -0,0 +1,3 @@\n+a\n+b\n+c\n".into(),
            },
            PatchFile {
                path: "bin.dat".into(),
                lines: None,
                new: false,
                deleted: true,
                becomes: None,
                diff: String::new(),
            },
        ];
        let converted = patch_files_to_pull_files(&files);
        assert_eq!(converted.len(), 2);
        assert_eq!(converted[0].status, "added");
        assert_eq!(converted[0].additions, 3);
        assert!(converted[0].patch.is_some());
        assert_eq!(converted[1].status, "removed");
        assert_eq!(converted[1].changes, 0);
        assert!(converted[1].patch.is_none());
    }

    #[test]
    fn cutting_long_lines_and_bodies() {
        assert_eq!(cut_line("hello\nworld", 20), "hello world");
        assert_eq!(cut_line("abcdef", 4), "abcd…");
        assert_eq!(cut_body("12345\n67890\nextra", 4, 2), "1234…\n6789…\n…");
    }
}
