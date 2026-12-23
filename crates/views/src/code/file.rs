//! File viewer: line numbers, background syntax highlighting, line selection, Markdown preview,
//! image preview, find in file, and toggleable left file tree.

use std::{
    collections::{BTreeMap, HashSet},
    ops::Range,
    rc::Rc,
    sync::Arc,
};

use github::code::{ContentEntry, GitTree};
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{Priority, Want, code as wants, transfers::Wanted};
use ui::{
    ActiveLook, Button, ButtonVariants, ContextMenuExt, DropdownMenu, Input, InputEvent, InputState, Octicon, Palette,
    RichText, Scrollbar, Small, TextBetween, Tooltip, color, keep_selection, menu_item, octicon,
};

use super::{
    FindInFile, Leave, format_bytes,
    kinds::{KindView, has_kind},
    max_age_for, save, state_box,
};
use crate::{
    Route,
    bits::{folder_tint, gutter, hstack, icon_button, row_height, vstack},
    document::Document,
    hub,
    local::util::open_in_editor,
};

const MAX_LINE: usize = 2_000;
/// Room for the line numbers.
const GUTTER: f32 = 64.;
const MAX_HIGHLIGHT_LINES: usize = 15_000;

type Highlighted = Vec<Vec<(Range<usize>, Hsla)>>;

/// Callback when the user picks another file from the left tree sidebar.
pub type OnPickFile = Rc<dyn Fn(String, &mut Window, &mut App)>;

pub fn is_markdown(path: &str) -> bool {
    let ext = path.rsplit('.').next().unwrap_or("");
    matches!(ext.to_ascii_lowercase().as_str(), "md" | "markdown" | "mdx")
}

/// Whether GitHub turns this file into HTML.
fn is_rendered(path: &str) -> bool {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let others = ["adoc", "asciidoc", "creole", "mediawiki", "org", "pod", "rdoc", "rst", "textile", "wiki"];
    is_markdown(path) || others.contains(&&*ext)
}

/// Whether a file has another form than its text.
fn has_preview(path: &str) -> bool {
    is_rendered(path) || has_kind(path)
}

pub fn is_image(path: &str) -> bool {
    let ext = path.rsplit('.').next().unwrap_or("");
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "ico" | "bmp" | "tif" | "tiff"
    )
}

pub fn is_binary_ext(path: &str) -> bool {
    let ext = path.rsplit('.').next().unwrap_or("");
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "zip"
            | "tar"
            | "gz"
            | "xz"
            | "7z"
            | "pdf"
            | "avif"
            | "heic"
            | "jar"
            | "whl"
            | "wasm"
            | "exe"
            | "dll"
            | "so"
            | "dylib"
            | "o"
            | "a"
            | "bin"
            | "dmg"
            | "pkg"
            | "ttf"
            | "otf"
            | "woff"
            | "woff2"
            | "mp3"
            | "mp4"
            | "mov"
            | "avi"
            | "sqlite"
            | "db"
    )
}

fn clean_line(line: &str) -> String {
    let line = line.strip_suffix('\r').unwrap_or(line);
    let mut text = line[..line.floor_char_boundary(MAX_LINE)].replace('\t', "    ");
    if line.len() > MAX_LINE {
        text.push('…');
    }
    text
}

/// One row of the collapsible left file tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidebarNode {
    Folder { path: String, name: String, depth: usize, expanded: bool },
    File { path: String, name: String, depth: usize },
}

/// Builds a sorted, collapsible tree from a recursive `GitTree`.
pub fn build_sidebar_tree(tree: &GitTree, expanded: &HashSet<String>) -> Vec<SidebarNode> {
    #[derive(Default)]
    struct Dir {
        dirs: BTreeMap<String, Dir>,
        files: BTreeMap<String, String>,
    }
    fn walk(dir: &Dir, prefix: &str, depth: usize, expanded: &HashSet<String>, out: &mut Vec<SidebarNode>) {
        for (name, sub) in &dir.dirs {
            let full = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
            let open = expanded.contains(&full);
            out.push(SidebarNode::Folder { path: full.clone(), name: name.clone(), depth, expanded: open });
            if open {
                walk(sub, &full, depth + 1, expanded, out);
            }
        }
        for (name, path) in &dir.files {
            out.push(SidebarNode::File { path: path.clone(), name: name.clone(), depth });
        }
    }
    let mut root = Dir::default();
    for entry in &tree.tree {
        if entry.kind == "tree" {
            let mut cur = &mut root;
            for part in entry.path.split('/').filter(|s| !s.is_empty()) {
                cur = cur.dirs.entry(part.to_string()).or_default();
            }
        } else if entry.kind == "blob" {
            let (folder, name) = entry.path.rsplit_once('/').unwrap_or(("", &entry.path));
            let mut cur = &mut root;
            for part in folder.split('/').filter(|s| !s.is_empty()) {
                cur = cur.dirs.entry(part.to_string()).or_default();
            }
            cur.files.insert(name.to_string(), entry.path.clone());
        }
    }
    let mut out = Vec::new();
    walk(&root, "", 0, expanded, &mut out);
    out
}

pub struct FileView {
    pub(super) account: u64,
    pub(super) repo: String,
    pub(super) rev: String,
    commit_sha: String,
    pub(super) path: String,
    keys: HashSet<String>,
    raw: Option<Arc<String>>,
    pub(super) lines: Arc<Vec<String>>,
    /// The longest line, which decides how far the list scrolls sideways.
    widest: usize,
    /// Syntax highlights computed off the main thread.
    colors: Option<Arc<Highlighted>>,
    theme: &'static str,
    highlighting: bool,
    meta: Option<ContentEntry>,
    /// Markdown as GitHub draws it.
    preview: Entity<Document>,
    pub(super) preview_mode: bool,
    /// Tables, notebooks, and files without text.
    kind: Option<KindView>,
    too_large: bool,
    binary: bool,
    /// Selected 1-based line range `(start, end)`.
    pub(super) selection: Option<(usize, usize)>,
    pub(super) scroll: UniformListScrollHandle,
    /// Find-in-file state.
    find_open: bool,
    find_input: Entity<InputState>,
    find_matches: Vec<usize>,
    find_current: usize,
    /// The field for a line to jump to, while it's open.
    pub(super) jump: Option<Entity<InputState>>,
    /// Toggleable left file tree.
    show_tree: bool,
    tree_data: Option<Arc<GitTree>>,
    expanded_dirs: HashSet<String>,
    sidebar_nodes: Vec<SidebarNode>,
    sidebar_scroll: UniformListScrollHandle,
    on_pick: OnPickFile,
}

impl FileView {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        account: u64,
        repo: String,
        rev: String,
        path: String,
        lines: Option<(usize, usize)>,
        tree_data: Option<Arc<GitTree>>,
        on_pick: OnPickFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let find_input = cx.new(|cx| InputState::new(window, cx).placeholder("Find in file…"));
        cx.subscribe_in(&find_input, window, |this, _, event: &InputEvent, _, cx| match event {
            InputEvent::Change => this.update_find(cx),
            InputEvent::PressEnter { shift, .. } => this.step_find(!*shift, cx),
            _ => {}
        })
        .detach();

        let hub = hub(cx).clone();
        cx.subscribe(&hub, |this, _, change: &Change, cx| match change {
            Change::Page(acc, key) if *acc == this.account && this.keys.contains(key) => {
                this.reload(cx);
            }
            Change::Image(_) | Change::Transfers => cx.notify(),
            _ => {}
        })
        .detach();

        let mut expanded_dirs = HashSet::new();
        expand_ancestors(&path, &mut expanded_dirs);
        let sidebar_nodes = tree_data.as_ref().map(|t| build_sidebar_tree(t, &expanded_dirs)).unwrap_or_default();
        let preview_mode = has_preview(&path) && lines.is_none();

        let mut this = Self {
            account,
            repo,
            rev,
            commit_sha: String::new(),
            path,
            keys: HashSet::new(),
            raw: None,
            lines: Arc::default(),
            widest: 0,
            colors: None,
            theme: "",
            highlighting: false,
            meta: None,
            preview: cx.new(|_| Document::new(account)),
            preview_mode,
            kind: None,
            too_large: false,
            binary: false,
            selection: lines,
            scroll: UniformListScrollHandle::new(),
            find_open: false,
            find_input,
            find_matches: vec![],
            find_current: 0,
            jump: None,
            show_tree: false,
            tree_data,
            expanded_dirs,
            sidebar_nodes,
            sidebar_scroll: UniformListScrollHandle::new(),
            on_pick,
        };
        this.reload(cx);
        this.ask(max_age_for(&this.rev), cx);
        this
    }

    pub fn set_target(
        &mut self,
        rev: String,
        commit_sha: String,
        path: String,
        tree_data: Option<Arc<GitTree>>,
        cx: &mut Context<Self>,
    ) {
        let changed = self.rev != rev || self.path != path;
        self.commit_sha = commit_sha;
        if let Some(tree) = tree_data {
            self.tree_data = Some(tree);
        }
        if changed {
            self.rev = rev;
            self.path = path;
            self.raw = None;
            self.lines = Arc::default();
            self.colors = None;
            self.highlighting = false;
            self.meta = None;
            self.preview = cx.new(|_| Document::new(self.account));
            self.preview_mode = has_preview(&self.path);
            self.kind = None;
            self.too_large = false;
            self.binary = false;
            self.selection = None;
            self.jump = None;
            self.find_matches.clear();
            self.find_current = 0;
            self.keys.clear();
            expand_ancestors(&self.path, &mut self.expanded_dirs);
            self.rebuild_sidebar();
            self.reload(cx);
            self.ask(max_age_for(&self.rev), cx);
        } else {
            self.rebuild_sidebar();
            cx.notify();
        }
    }

    pub fn set_commit_sha(&mut self, sha: String) {
        self.commit_sha = sha;
    }

    pub fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.kind.as_ref().is_some_and(|kind| self.preview_mode && kind.search(window, cx)) {
            return;
        }
        self.find_open = true;
        self.find_input.read(cx).focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    /// Closes the fields for finding and for jumping. False when none was open.
    pub fn close_find(&mut self, cx: &mut Context<Self>) -> bool {
        if self.find_open || self.jump.is_some() {
            self.find_open = false;
            self.jump = None;
            cx.notify();
            true
        } else {
            false
        }
    }

    pub fn permalink(&self) -> String {
        let rev = [&self.commit_sha, &self.rev].into_iter().find(|rev| !rev.is_empty()).cloned().unwrap_or_default();
        let (repo, path) = (self.repo.clone(), self.path.clone());
        match self.selection {
            Some((from, to)) => Route::Lines { repo, rev, path, from, to }.url(),
            // GitHub says `blob` for a file and `tree` for a folder.
            None => Route::Code { repo, rev, path }.url().replacen("/tree/", "/blob/", 1),
        }
    }

    fn want(&mut self, want: Want, max_age: u64, cx: &App) {
        self.keys.insert(want.key());
        hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.ask(0, cx);
        cx.notify();
    }

    fn ask(&mut self, max_age: u64, cx: &App) {
        // Check size from recursive tree if available.
        let known_size =
            self.tree_data.as_ref().and_then(|t| t.tree.iter().find(|e| e.path == self.path)).and_then(|e| e.size);
        if known_size.is_some_and(|s| s as usize > wants::MAX_BLOB_BYTES) {
            self.too_large = true;
            return;
        }
        if is_image(&self.path) {
            self.want(wants::contents(&self.repo, &self.rev, &self.path), max_age, cx);
            return;
        }
        if is_binary_ext(&self.path) {
            self.want_bytes(max_age, cx);
            return;
        }
        self.want(wants::blob_raw(&self.repo, &self.rev, &self.path), max_age, cx);
        if is_rendered(&self.path) {
            self.want(wants::blob_html(&self.repo, &self.rev, &self.path), max_age, cx);
        }
    }

    /// A file without text comes with GitHub's `contents`, up to 1 MB.
    fn want_bytes(&mut self, max_age: u64, cx: &App) {
        self.binary = true;
        self.want(wants::contents(&self.repo, &self.rev, &self.path), max_age, cx);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let store = hub(cx).read(cx).store.clone();
        if self.binary || is_image(&self.path) || is_binary_ext(&self.path) {
            let key = wants::contents(&self.repo, &self.rev, &self.path).key();
            if let Ok(Some(saved)) = store.page(self.account, &key) {
                let meta: Option<ContentEntry> = serde_json::from_str(&saved.body).ok();
                let same = self.meta.as_ref().is_some_and(|old| meta.as_ref().is_some_and(|new| new.sha == old.sha));
                if self.kind.is_none() || !same {
                    self.meta = meta;
                    self.kind = Some(if is_image(&self.path) {
                        KindView::of_picture(self.account, &self.path, saved.body, cx)
                    } else {
                        KindView::of_bytes(&self.path, saved.body, cx)
                    });
                }
            }
            cx.notify();
            return;
        }
        let raw_key = wants::blob_raw(&self.repo, &self.rev, &self.path).key();
        if let Ok(Some(saved)) = store.page(self.account, &raw_key) {
            if saved.body.len() > wants::MAX_BLOB_BYTES {
                self.too_large = true;
            } else if saved.body.as_bytes().contains(&0) {
                self.want_bytes(max_age_for(&self.rev), cx);
                self.reload(cx);
                return;
            } else {
                let same = self.raw.as_ref().is_some_and(|r| **r == saved.body);
                if !same {
                    let lines: Vec<String> = saved.body.split('\n').map(clean_line).collect();
                    let first = self.raw.is_none();
                    self.raw = Some(Arc::new(saved.body));
                    // Letters from about here on, such as Chinese ones, are two columns wide.
                    let width = |i: &usize| lines[*i].chars().map(|c| 1 + usize::from(c >= '\u{1100}')).sum::<usize>();
                    self.widest = (0..lines.len()).max_by_key(width).unwrap_or_default();
                    self.lines = Arc::new(lines);
                    if let Some((from, _)) = self.selection.filter(|_| first) {
                        let last = self.lines.len().saturating_sub(1);
                        self.scroll.scroll_to_item((from - 1).min(last), ScrollStrategy::Center);
                    }
                    let raw = self.raw.clone().unwrap_or_default();
                    self.kind = KindView::of_text(self.account, &self.repo, &self.path, &raw, cx);
                    self.colors = None;
                    self.highlighting = false;
                    self.update_find(cx);
                    self.start_highlight(cx);
                }
            }
        }
        if is_rendered(&self.path) {
            let html_key = wants::blob_html(&self.repo, &self.rev, &self.path).key();
            if let Ok(Some(saved)) = store.page(self.account, &html_key) {
                self.preview.update(cx, |preview, cx| preview.set_html(&saved.body, cx));
            }
        }
        cx.notify();
    }

    fn start_highlight(&mut self, cx: &mut Context<Self>) {
        if self.highlighting || self.lines.is_empty() || self.lines.len() > MAX_HIGHLIGHT_LINES {
            return;
        }
        let Some(lang) = ui::language(&self.path) else { return };
        let palette = cx.palette();
        self.theme = palette.id;
        self.highlighting = true;
        let lines = self.lines.clone();
        let path = self.path.clone();
        let work = cx.background_spawn(async move { ui::highlight(lang, &lines, palette) });
        cx.spawn(async move |this, cx| {
            let colors = Arc::new(work.await);
            let _ = this.update(cx, |this, cx| {
                this.highlighting = false;
                if this.path == path && this.theme == palette.id {
                    this.colors = Some(colors);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn rebuild_sidebar(&mut self) {
        self.sidebar_nodes =
            self.tree_data.as_ref().map(|t| build_sidebar_tree(t, &self.expanded_dirs)).unwrap_or_default();
        if let Some(idx) =
            self.sidebar_nodes.iter().position(|n| matches!(n, SidebarNode::File { path, .. } if path == &self.path))
        {
            self.sidebar_scroll.scroll_to_item(idx, ScrollStrategy::Center);
        }
    }

    fn toggle_dir(&mut self, dir_path: &str, cx: &mut Context<Self>) {
        if !self.expanded_dirs.remove(dir_path) {
            self.expanded_dirs.insert(dir_path.to_string());
        }
        self.rebuild_sidebar();
        cx.notify();
    }

    fn update_find(&mut self, cx: &mut Context<Self>) {
        let needle = self.find_input.read(cx).value().to_lowercase();
        if needle.is_empty() {
            self.find_matches.clear();
            self.find_current = 0;
        } else {
            self.find_matches = self
                .lines
                .iter()
                .enumerate()
                .filter_map(|(i, line)| line.to_lowercase().contains(&needle).then_some(i))
                .collect();
            self.find_current = 0;
            if let Some(&line) = self.find_matches.first() {
                self.scroll.scroll_to_item(line, ScrollStrategy::Center);
            }
        }
        cx.notify();
    }

    fn step_find(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.find_matches.is_empty() {
            return;
        }
        let len = self.find_matches.len();
        self.find_current = if forward { (self.find_current + 1) % len } else { (self.find_current + len - 1) % len };
        let line = self.find_matches[self.find_current];
        self.scroll.scroll_to_item(line, ScrollStrategy::Center);
        cx.notify();
    }

    fn click_line(&mut self, line: usize, shift: bool, cx: &mut Context<Self>) {
        self.selection = match (shift, self.selection) {
            (true, Some((anchor, _))) => Some((anchor.min(line), anchor.max(line))),
            _ => Some((line, line)),
        };
        cx.notify();
    }

    pub(super) fn selected_text(&self) -> Option<String> {
        let ((start, end), raw) = (self.selection?, self.raw.as_ref()?);
        let lines = raw.lines().skip(start.saturating_sub(1)).take(end.saturating_sub(start) + 1);
        Some(lines.collect::<Vec<_>>().join("\n"))
    }

    fn copy_selected_lines(&self, cx: &mut App) {
        if let Some(text) = self.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    /// This file as a download, once the tree is there and says which content it has.
    fn wanted(&self) -> Option<Wanted> {
        let entry = self.tree_data.as_ref()?.tree.iter().find(|e| e.path == self.path && !e.sha.is_empty())?;
        Some(Wanted::blob(&self.repo, &self.rev, &self.path, &entry.sha, entry.size.unwrap_or_default()))
    }

    fn rev_or_head(&self) -> String {
        if self.rev.is_empty() { "HEAD".into() } else { self.rev.clone() }
    }

    fn toolbar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let md = has_preview(&self.path);
        let line_count = self.lines.len();
        let bytes = self.raw.as_ref().map(|r| r.len() as u64).or_else(|| self.meta.as_ref().map(|m| m.size));
        let lines = if line_count == 1 { "line" } else { "lines" };
        let info = match (line_count > 0 && !self.binary && !is_image(&self.path), bytes) {
            (true, Some(b)) => format!("{line_count} {lines} · {}", format_bytes(b)),
            (true, None) => format!("{line_count} {lines}"),
            (false, Some(b)) => format_bytes(b),
            (false, None) => String::new(),
        };
        let path_copy = self.path.clone();
        let raw_copy = self.raw.clone();
        let account = self.account;
        let blame_route = Route::Blame { repo: self.repo.clone(), rev: self.rev.clone(), path: self.path.clone() };
        let history_route = Route::Commits { repo: self.repo.clone(), rev: self.rev.clone(), path: self.path.clone() };
        let web_url = self.permalink();
        let raw_url = Route::Code { repo: self.repo.clone(), rev: self.rev_or_head(), path: self.path.clone() };
        let raw_url = raw_url.url().replacen("/tree/", "/raw/", 1);
        // Nothing changes at a commit or in an archive.
        let archived = hub(cx).read(cx).repo_head(account, &self.repo).is_some_and(|head| head.is_archived);
        let can_change = !archived && !wants::is_full_sha(&self.rev);
        let (repo, rev, path) = (self.repo.clone(), self.rev.clone(), self.path.clone());
        let edit_route = Route::EditFile { repo: repo.clone(), rev: rev.clone(), path: path.clone() };
        let delete_route = Route::DeleteFile { repo, rev, path };
        let clone = hub(cx).read(cx).clone_of(&self.repo).map(|c| c.path.join(&self.path)).filter(|f| f.exists());

        hstack(8.)
            .flex_none()
            .h(px(48.))
            // An icon's button is a little wider than the icon.
            .px(gutter(window) - px(6.))
            .bg(color(p.bg_muted))
            .border_b_1()
            .border_color(color(p.border_default))
            .when(self.tree_data.is_some(), |d| {
                d.child(
                    icon_button(
                        "toggle-tree",
                        if self.show_tree { Octicon::SidebarExpand } else { Octicon::SidebarCollapse },
                        "Toggle file tree",
                        p,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_tree = !this.show_tree;
                        cx.notify();
                    })),
                )
            })
            .when(md, |d| {
                d.child(
                    hstack(2.)
                        .p(px(2.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(color(p.border_default))
                        .bg(color(p.bg_default))
                        .child(mode_pill("preview-tab", "Preview", self.preview_mode, p).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.preview_mode = true;
                                cx.notify();
                            },
                        )))
                        .child(mode_pill("code-tab", "Code", !self.preview_mode, p).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.preview_mode = false;
                                cx.notify();
                            },
                        ))),
                )
            })
            .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(info))
            .child(div().flex_1())
            .when_some(self.selection, |d, (a, b)| {
                let label = if a == b { format!("L{a}") } else { format!("L{a}–L{b}") };
                let link = self.permalink();
                d.child(
                    hstack(4.)
                        .px(px(6.))
                        .py(px(2.))
                        .rounded(px(6.))
                        .bg(color(p.bg_attention_muted))
                        .text_size(px(12.))
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
                        .child(
                            Button::new("copy-line-link").small().ghost().label("Copy link").on_click(
                                move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(link.clone())),
                            ),
                        )
                        .child(
                            Button::new("copy-lines")
                                .small()
                                .ghost()
                                .label("Copy lines")
                                .on_click(cx.listener(|this, _, _, cx| this.copy_selected_lines(cx))),
                        )
                        .child(Button::new("gist-lines").small().ghost().label("Create gist").on_click(cx.listener(
                            |this, _, _, cx| {
                                if let Some(text) = this.selected_text() {
                                    crate::gists::new_gist_with(this.account, &this.path, text, cx);
                                }
                            },
                        ))),
                )
            })
            .when(raw_copy.is_some(), |d| {
                d.child(
                    icon_button("copy-raw", Octicon::Copy, "Copy raw file", p)
                        .tooltip(|w, cx| Tooltip::new("Copy raw file").build(w, cx))
                        .on_click(move |_, _, cx| {
                            if let Some(raw) = &raw_copy {
                                cx.write_to_clipboard(ClipboardItem::new_string((**raw).clone()));
                            }
                        }),
                )
            })
            .child(
                Button::new("open-raw")
                    .small()
                    .ghost()
                    .label("Raw")
                    .tooltip("Open the raw file in the browser")
                    .on_click(move |_, _, cx| crate::leave(&raw_url, crate::Gap::SamePage, cx)),
            )
            .children(self.wanted().map(|wanted| {
                icon_button("download-file", Octicon::Download, "Download this file", p)
                    .tooltip(|w, cx| Tooltip::new("Download this file").build(w, cx))
                    .on_click(move |_, _, cx| {
                        hub(cx).read(cx).engine.download(account, wanted.clone());
                    })
            }))
            .child(
                Button::new("copy-file-path")
                    .small()
                    .ghost()
                    .label("Copy path")
                    .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(path_copy.clone()))),
            )
            .child(Button::new("open-blame").small().ghost().label("Blame").on_click(move |e, _, cx| {
                let route = blame_route.clone();
                hub(cx).clone().update(cx, |h, cx| h.open(account, route, e.modifiers().platform, cx));
            }))
            .child(Button::new("open-history").small().ghost().icon(Octicon::History).label("History").on_click(
                move |e, _, cx| {
                    let route = history_route.clone();
                    hub(cx).clone().update(cx, |h, cx| h.open(account, route, e.modifiers().platform, cx));
                },
            ))
            .children(can_change.then(|| {
                let to = move |route: Route| {
                    move |e: &ClickEvent, _: &mut Window, cx: &mut App| {
                        let (route, background) = (route.clone(), e.modifiers().platform);
                        hub(cx).clone().update(cx, |h, cx| h.open(account, route, background, cx));
                    }
                };
                let edit = icon_button("edit-file", Octicon::Pencil, "Edit this file", p)
                    .tooltip(|w, cx| Tooltip::new("Edit this file").build(w, cx))
                    .on_click(to(edit_route.clone()));
                let more = Button::new("change-file").small().ghost().dropdown_caret(true);
                let more =
                    more.accessibility_label("More ways to change this file").dropdown_menu(move |menu, _, _| {
                        let clone = clone.clone().map(|file| {
                            menu_item("Open in editor", Octicon::Code).on_click(move |_, _, cx| {
                                let editor = hub(cx).read(cx).settings.git.editor.clone();
                                let _ = open_in_editor(&editor, &file, None);
                            })
                        });
                        let edit = menu_item("Edit here", Octicon::Pencil).on_click(to(edit_route.clone()));
                        let delete = menu_item("Delete file", Octicon::Trash).on_click(to(delete_route.clone()));
                        clone.into_iter().fold(menu, |menu, clone| menu.item(clone)).item(edit).item(delete)
                    });
                hstack(0.).child(edit).child(more)
            }))
            .child(
                icon_button("open-web", Octicon::LinkExternal, "Open in browser", p)
                    .tooltip(|w, cx| Tooltip::new("Open in browser").build(w, cx))
                    .on_click(move |_, _, cx| crate::leave(&web_url, crate::Gap::SamePage, cx)),
            )
    }

    fn find_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let count_text = if self.find_input.read(cx).value().is_empty() {
            String::new()
        } else if self.find_matches.is_empty() {
            "0 matches".into()
        } else {
            format!("{} of {}", self.find_current + 1, self.find_matches.len())
        };
        hstack(8.)
            .flex_none()
            .px(px(12.))
            .py(px(6.))
            .bg(color(p.bg_muted))
            .border_b_1()
            .border_color(color(p.border_default))
            .child(div().w(px(260.)).child(Input::new(&self.find_input).aria_label("Find in file").small()))
            .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(count_text))
            .child(
                icon_button("find-prev", Octicon::ChevronUp, "Previous match", p)
                    .on_click(cx.listener(|this, _, _, cx| this.step_find(false, cx))),
            )
            .child(
                icon_button("find-next", Octicon::ChevronDown, "Next match", p)
                    .on_click(cx.listener(|this, _, _, cx| this.step_find(true, cx))),
            )
            .child(div().flex_1())
            .child(icon_button("find-close", Octicon::X, "Close find", p).on_click(cx.listener(|this, _, _, cx| {
                this.close_find(cx);
            })))
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let count = self.sidebar_nodes.len();
        let rows = uniform_list(
            "file-tree-list",
            count,
            cx.processor(|this, range: Range<usize>, _, cx| {
                let p = cx.palette();
                range
                    .map(|i| match &this.sidebar_nodes[i] {
                        SidebarNode::Folder { path, name, depth, expanded } => {
                            let path_click = path.clone();
                            hstack(4.)
                                .id(("tree-dir", i))
                                .role(Role::Button)
                                .aria_label(format!("Folder {name}"))
                                .aria_expanded(*expanded)
                                .w_full()
                                .h(row_height(32., 26., cx))
                                .pl(px(8. + *depth as f32 * 12.))
                                .pr(px(8.))
                                .cursor_pointer()
                                .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                                .on_click(cx.listener(move |this, _, _, cx| this.toggle_dir(&path_click, cx)))
                                .child(
                                    octicon(
                                        if *expanded { Octicon::ChevronDown } else { Octicon::ChevronRight },
                                        p.fg_muted,
                                    )
                                    .size(px(16.)),
                                )
                                .child(
                                    octicon(
                                        if *expanded {
                                            Octicon::FileDirectoryOpenFill
                                        } else {
                                            Octicon::FileDirectoryFill
                                        },
                                        folder_tint(p),
                                    )
                                    .mr(px(4.)),
                                )
                                .child(div().min_w_0().truncate().child(name.clone()))
                                .into_any_element()
                        }
                        SidebarNode::File { path, name, depth } => {
                            let active = path == &this.path;
                            let path_click = path.clone();
                            let on_pick = this.on_pick.clone();
                            hstack(8.)
                                .id(("tree-file", i))
                                .role(Role::Link)
                                .aria_label(format!("Open {name}"))
                                .aria_selected(active)
                                .w_full()
                                .h(row_height(32., 26., cx))
                                .pl(px(28. + *depth as f32 * 12.))
                                .pr(px(8.))
                                .cursor_pointer()
                                .when(active, |d| {
                                    d.bg(color(p.control_transparent_bg_selected)).font_weight(FontWeight::SEMIBOLD)
                                })
                                .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                                .on_click(move |_, window, cx| on_pick(path_click.clone(), window, cx))
                                .child(octicon(Octicon::File, p.fg_muted))
                                .child(div().min_w_0().truncate().child(name.clone()))
                                .into_any_element()
                        }
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.sidebar_scroll)
        .size_full();

        div()
            .id("file-tree-sidebar")
            .w(px(280.))
            .flex_none()
            .h_full()
            .relative()
            .border_r_1()
            .border_color(color(p.border_default))
            .bg(color(p.bg_muted))
            .child(rows)
            .child(Scrollbar::vertical(&self.sidebar_scroll))
    }

    fn code_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = cx.look().clone();
        let count = self.lines.len();
        let line_h = f32::from(look.code_size) * 1.667;
        let current_match_line = self.find_matches.get(self.find_current).copied();

        let rows = uniform_list(
            "code-lines",
            count,
            cx.processor(move |this, range: Range<usize>, _, cx| {
                let p = cx.palette();
                let look = cx.look().clone();
                let scrolled = this.scroll.0.borrow().base_handle.offset().x;
                let needle =
                    if this.find_open { this.find_input.read(cx).value().to_lowercase() } else { String::new() };
                range
                    .map(|idx| {
                        let line_no = idx + 1;
                        let selected = this.selection.is_some_and(|(a, b)| line_no >= a && line_no <= b);
                        let is_find_hit = current_match_line == Some(idx);
                        let bg = if selected {
                            p.bg_attention_muted
                        } else if is_find_hit {
                            p.bg_accent_muted
                        } else {
                            p.bg_default
                        };
                        let text = SharedString::from(this.lines[idx].clone());
                        let marks: Vec<(Range<usize>, HighlightStyle)> = this
                            .colors
                            .as_ref()
                            .and_then(|c| c.get(idx))
                            .into_iter()
                            .flatten()
                            .map(|(r, c)| (r.clone(), HighlightStyle { color: Some(*c), ..Default::default() }))
                            .collect();
                        let mut hits: Vec<(Range<usize>, HighlightStyle)> = vec![];
                        if !needle.is_empty() {
                            let lower = this.lines[idx].to_lowercase();
                            let mut pos = 0;
                            while let Some(found) = lower[pos..].find(&needle) {
                                let start = pos + found;
                                let end = (start + needle.len()).min(this.lines[idx].len());
                                if this.lines[idx].is_char_boundary(start) && this.lines[idx].is_char_boundary(end) {
                                    hits.push((
                                        start..end,
                                        HighlightStyle {
                                            background_color: Some(color(p.bg_attention_emphasis)),
                                            ..Default::default()
                                        },
                                    ));
                                }
                                pos = start + needle.len().max(1);
                            }
                        }
                        let rich = RichText {
                            id: ("file-line", idx as u64).into(),
                            order: idx as u64,
                            styled: StyledText::new(text.clone()).with_highlights(combine_highlights(marks, hits)),
                            text,
                            code: vec![],
                            links: [].into(),
                            on_link: Rc::new(|_, _, _, _| {}),
                        };
                        div()
                            .id(("line-row", idx))
                            .relative()
                            .w_full()
                            .h(px(line_h))
                            .flex()
                            .items_center()
                            .bg(color(bg))
                            .font_family(look.code_font.clone())
                            .text_size(look.code_size)
                            .line_height(px(line_h))
                            .whitespace_nowrap()
                            .child(div().flex_none().pl(px(GUTTER)).pr(px(16.)).child(rich))
                            // The numbers stay in place while the text scrolls sideways.
                            .child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .left(-scrolled)
                                    .h_full()
                                    .w(px(GUTTER - 8.))
                                    .bg(color(p.bg_default))
                                    .child(
                                        div()
                                            .id(("ln", line_no))
                                            .role(Role::Button)
                                            .aria_label(format!("Select line {line_no}"))
                                            .size_full()
                                            .pr(px(12.))
                                            .text_right()
                                            .bg(color(bg))
                                            .text_color(color(p.fg_muted))
                                            .cursor_pointer()
                                            .hover(|s| s.text_color(color(p.fg_default)))
                                            .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                                                this.click_line(line_no, e.modifiers().shift, cx);
                                            }))
                                            .child(line_no.to_string())
                                            .context_menu({
                                                let view = cx.weak_entity();
                                                move |menu, _, cx| match view.upgrade() {
                                                    Some(view) => {
                                                        view.update(cx, |this, cx| this.line_menu(line_no, menu, cx))
                                                    }
                                                    None => menu,
                                                }
                                            }),
                                    ),
                            )
                            .into_any_element()
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .with_width_from_item(Some(self.widest))
        .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
        .track_scroll(&self.scroll)
        .size_full();
        let view = cx.entity();
        let between: TextBetween = Rc::new(move |from, to, cx| {
            let lines = view.read(cx).lines.get(from as usize + 1..to as usize).unwrap_or_default();
            lines.iter().map(|line| line.clone().into()).collect()
        });
        let rows = keep_selection(format!("lines {}", self.path), between, rows);

        div()
            .id("file-code-scroll")
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(rows)
            .child(Scrollbar::vertical(&self.scroll))
            .child(Scrollbar::horizontal(&self.scroll))
            .into_any_element()
    }

    fn main_content(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let web_url = self.permalink();
        if self.too_large {
            return vstack(12.)
                .flex_1()
                .items_center()
                .justify_center()
                .p(px(32.))
                .child(octicon(Octicon::FileBinary, p.fg_muted).size(px(28.)))
                .child(div().text_color(color(p.fg_muted)).child("This file is larger than 1 MB and isn't shown here."))
                .child(crate::outside("open-large", "Open in browser", crate::Gap::FileType, web_url))
                .into_any_element();
        }
        if let Some(kind) = self.kind.as_ref().filter(|_| self.preview_mode || self.binary || is_image(&self.path)) {
            return div().flex_1().min_h_0().child(kind.element()).into_any_element();
        }
        if self.preview_mode && !self.preview.read(cx).is_empty() {
            return div().flex_1().min_h_0().child(self.preview.clone()).into_any_element();
        }
        if self.raw.is_some() {
            return self.code_body(cx);
        }
        let key = if self.binary || is_image(&self.path) {
            wants::contents(&self.repo, &self.rev, &self.path).key()
        } else {
            wants::blob_raw(&self.repo, &self.rev, &self.path).key()
        };
        let state = hub(cx).read(cx).engine.page_state(self.account, &key);
        let view = cx.weak_entity();
        state_box(
            self.account,
            &state,
            "This file is empty.",
            Rc::new(move |cx| {
                let _ = view.update(cx, |this, cx| this.refresh(cx));
            }),
            cx,
        )
    }
}

fn expand_ancestors(path: &str, expanded: &mut HashSet<String>) {
    let mut cur = String::new();
    let parts: Vec<&str> = path.split('/').collect();
    for part in parts.iter().take(parts.len().saturating_sub(1)) {
        if !cur.is_empty() {
            cur.push('/');
        }
        cur.push_str(part);
        expanded.insert(cur.clone());
    }
}

fn mode_pill(id: &'static str, label: &'static str, active: bool, p: &Palette) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Tab)
        .aria_label(label)
        .aria_selected(active)
        .px(px(8.))
        .py(px(2.))
        .rounded(px(4.))
        .text_size(px(12.))
        .cursor_pointer()
        .map(|d| {
            if active {
                d.bg(color(p.bg_neutral_muted)).font_weight(FontWeight::SEMIBOLD).text_color(color(p.fg_default))
            } else {
                d.text_color(color(p.fg_muted)).hover(|s| s.text_color(color(p.fg_default)))
            }
        })
        .child(label)
}

impl Render for FileView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.palette().id;
        if self.theme != theme && self.raw.is_some() {
            self.colors = None;
            self.highlighting = false;
            self.start_highlight(cx);
        }
        let p = cx.palette();
        div()
            .size_full()
            .flex()
            .flex_col()
            .on_action(cx.listener(|this, _: &FindInFile, window, cx| this.open_find(window, cx)))
            .on_action(cx.listener(|this, _: &Leave, _, cx| {
                this.close_find(cx);
            }))
            .child(self.toolbar(window, cx))
            .when(self.find_open, |d| d.child(self.find_bar(cx)))
            .children(self.wanted().and_then(|wanted| save::bar(self.account, &wanted, cx)))
            .children(self.jump.as_ref().map(|input| self.jump_bar(input, cx)))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .bg(color(p.bg_default))
                    .when(self.show_tree && self.tree_data.is_some(), |d| d.child(self.sidebar(cx)))
                    .child(div().flex_1().min_w_0().h_full().flex().flex_col().child(self.main_content(cx))),
            )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use github::code::TreeEntry;

    use super::*;

    #[test]
    fn builds_collapsible_sidebar_tree() {
        let tree = GitTree {
            sha: "abc".into(),
            truncated: false,
            tree: vec![
                TreeEntry { path: "src".into(), kind: "tree".into(), ..Default::default() },
                TreeEntry { path: "src/lib.rs".into(), kind: "blob".into(), ..Default::default() },
                TreeEntry { path: "README.md".into(), kind: "blob".into(), ..Default::default() },
            ],
        };
        let collapsed = build_sidebar_tree(&tree, &HashSet::new());
        assert_eq!(collapsed.len(), 2);
        assert!(matches!(&collapsed[0], SidebarNode::Folder { name, expanded: false, .. } if name == "src"));
        assert!(matches!(&collapsed[1], SidebarNode::File { name, .. } if name == "README.md"));

        let mut open = HashSet::new();
        open.insert("src".into());
        let expanded = build_sidebar_tree(&tree, &open);
        assert_eq!(expanded.len(), 3);
        assert!(matches!(&expanded[1], SidebarNode::File { path, depth: 1, .. } if path == "src/lib.rs"));
    }
}
