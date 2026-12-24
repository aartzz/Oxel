//! Pictures and videos in a text: pasted, dropped or picked, and the rows that show them.

use std::{path::PathBuf, sync::Arc};

use github::models::Repository;
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{
    Priority,
    attachments::{Attachment, CanAttach, FileFacts, MOST_FILES, SCHEME, Shelf, attachments, reference},
    code,
    wiki::Picture,
};
use ui::{ActiveLook, Button, Input, InputEvent, InputState, Octicon, Palette, color, octicon};

use super::{EditResult, MarkdownEditor, clamp_range};
use crate::{
    bits::{hstack, vstack},
    code::format_bytes,
    hub,
    refused::{command_for, why},
};

/// Whether files can go where a text goes.
enum Place {
    Takes,
    /// Pictures become files of the repository's wiki.
    Wiki,
    /// GitHub's `gh` has no command for it. `url` is where it can be done.
    Refuses {
        what: &'static str,
        url: String,
    },
}

/// A file that the text names.
struct Row {
    file: Attachment,
    /// `None` if it's gone.
    facts: Option<FileFacts>,
    alt: Entity<InputState>,
}

pub(super) struct Files {
    place: Place,
    shelf: Option<Arc<Shelf>>,
    rows: Vec<Row>,
    /// What keeps files from being added, apart from the place.
    trouble: Option<String>,
    /// What went wrong last.
    note: Option<String>,
    /// Files that are being copied.
    arriving: usize,
    /// The pictures that wait in the wiki's clone.
    kept: Vec<Picture>,
}

impl Default for Files {
    fn default() -> Self {
        let place = Place::Refuses { what: "here", url: String::new() };
        Self { place, shelf: None, rows: vec![], trouble: None, note: None, arriving: 0, kept: vec![] }
    }
}

/// What a paste, a drop or the dialog brought.
enum New {
    File(PathBuf),
    Picture { kind: &'static str, bytes: Vec<u8> },
}

/// Puts files into a text, each on its own line. A video needs a paragraph of its own to play.
fn insert_files(text: &str, range: std::ops::Range<usize>, files: &[(String, bool)]) -> EditResult {
    let range = clamp_range(text, range);
    let (before, after) = (&text[..range.start], &text[range.end..]);
    let mut out = before.to_string();
    let break_line = |out: &mut String, lines: usize| {
        let there = out.len() - out.trim_end_matches('\n').len();
        if !out.is_empty() {
            out.extend(std::iter::repeat_n('\n', lines.saturating_sub(there)));
        }
    };
    let mut gap = 1;
    for (file, video) in files {
        break_line(&mut out, if *video { 2 } else { gap });
        out.push_str(file);
        gap = if *video { 2 } else { 1 };
    }
    let rest = after.trim_start_matches('\n');
    let there = after.len() - rest.len();
    out.extend(std::iter::repeat_n('\n', if rest.is_empty() { gap } else { gap.max(there) }));
    let cursor = out.len();
    out.push_str(rest);
    EditResult { text: out, selection: cursor..cursor }
}

/// The text without a file, and without the empty lines it leaves.
fn without(text: &str, url: &str) -> String {
    let mut out = text.to_string();
    while let Some(file) = attachments(&out).into_iter().find(|f| f.url() == url) {
        let before = out[..file.at.start].trim_end_matches('\n');
        let after = out[file.at.end..].trim_start_matches('\n');
        let own_line = out[..file.at.start].ends_with('\n') || file.at.start == 0;
        let gap = if !own_line || before.is_empty() || after.is_empty() { "" } else { "\n\n" };
        out = format!("{}{gap}{after}", if own_line { before } else { &out[..file.at.start] });
    }
    out
}

/// The text with something else in place of every mention of one file.
fn replace(text: &str, url: &str, new: impl Fn(&Attachment) -> String) -> String {
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for file in attachments(text).iter().filter(|f| f.url() == url) {
        out.push_str(&text[from..file.at.start]);
        out.push_str(&new(file));
        from = file.at.end;
    }
    out + &text[from..]
}

/// What a file is called until someone describes it.
fn first_alt(url: &str) -> String {
    let name = url.rsplit('/').next().unwrap_or_default();
    name.rsplit_once('.').map_or(name, |(stem, _)| stem).replace(['-', '_', '.'], " ")
}

impl MarkdownEditor {
    /// A line below the text about what didn't work.
    pub(super) fn note(&mut self, text: String, cx: &mut Context<Self>) {
        self.files.note = Some(text);
        cx.notify();
    }

    /// Files can be added to this text, if `gh` is there and the user may write to the repository.
    pub fn take_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.files.place = Place::Takes;
        let repository = code::repository(&self.repo);
        let key = repository.key();
        let hub_ent = hub(cx).clone();
        hub_ent.read(cx).engine.want(self.account, repository, Priority::Now, 3600);
        cx.subscribe(&hub_ent, move |this, _, change: &Change, cx| {
            let news = match change {
                Change::Status(_) => true,
                Change::Page(account, page) => *account == this.account && *page == key,
                _ => false,
            };
            if news && this.look_for_trouble(cx) {
                cx.notify();
            }
        })
        .detach();
        self.look_for_trouble(cx);
        self.show_files(window, cx);
    }

    /// Says why there can't be files, in a sentence that ends with `what`: "to review comments".
    pub fn refuse_files(&mut self, what: &'static str, url: String) {
        self.files.place = Place::Refuses { what, url };
    }

    /// Whether it changed.
    fn look_for_trouble(&mut self, cx: &App) -> bool {
        let hub = hub(cx).read(cx);
        let repository: Option<Repository> =
            hub.store.page_as(self.account, &code::repository(&self.repo).key()).ok().flatten();
        let trouble = match hub.engine.can_attach(self.account) {
            _ if repository.is_some_and(|r| !r.permissions.push) => {
                Some(format!("only people who can write to {} can add files", self.repo))
            }
            CanAttach::Yes | CanAttach::Looking => None,
            CanAttach::No(why) => Some(why),
        };
        let changed = self.files.trouble != trouble;
        self.files.trouble = trouble;
        changed
    }

    /// Pictures go into the wiki of the repository, together with the page this is the text of.
    pub fn take_wiki_pictures(&mut self, kept: Vec<Picture>) {
        self.files.place = Place::Wiki;
        self.files.kept = kept;
    }

    /// The pictures added here that the text still shows.
    pub fn wiki_pictures(&self, cx: &App) -> Vec<Picture> {
        let text = self.value(cx);
        self.files.kept.iter().filter(|kept| text.contains(&kept.path)).cloned().collect()
    }

    fn add_wiki_pictures(&mut self, new: Vec<New>, window: &mut Window, cx: &mut Context<Self>) {
        let count = new.len();
        self.files.arriving += count;
        let (engine, account, repo) = (hub(cx).read(cx).engine.clone(), self.account, self.repo.clone());
        let kept = cx.background_spawn(async move {
            let keep = |new: New| {
                let (name, bytes) = match new {
                    New::File(path) => {
                        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                        let size = path.metadata().map_err(|e| format!("Could not read {name}: {e}"))?.len();
                        if size > sync::wiki::LARGEST_PICTURE as u64 {
                            return Err(format!("{name} is larger than 10 MB."));
                        }
                        let bytes = std::fs::read(&path).map_err(|e| format!("Could not read {name}: {e}"))?;
                        (name, bytes)
                    }
                    New::Picture { kind, bytes } => (format!("image.{kind}"), bytes),
                };
                let kept = engine.keep_wiki_picture(account, &repo, &name, &bytes);
                let alt = name.rsplit_once('.').map_or(&*name, |(stem, _)| stem).replace(['-', '_', '.'], " ");
                kept.map(|picture| (alt, picture)).map_err(|e| format!("Could not add {name}: {e}"))
            };
            new.into_iter().map(keep).collect::<Vec<Result<_, String>>>()
        });
        cx.spawn_in(window, async move |this, cx| {
            let kept = kept.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.files.arriving -= count;
                let (mut files, mut problems) = (vec![], vec![]);
                for result in kept {
                    match result {
                        Ok((alt, picture)) => {
                            files.push((reference(&alt, &picture.path), false));
                            this.files.kept.push(picture);
                        }
                        Err(why) => problems.push(why),
                    }
                }
                this.files.note = (!problems.is_empty()).then(|| problems.join(" "));
                if !files.is_empty() {
                    let (text, range) = this.current_selection(window, cx);
                    this.apply_result(insert_files(&text, range, &files), window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Why files can't be added now.
    fn no_files(&self) -> Option<String> {
        match &self.files.place {
            Place::Takes => self.files.trouble.clone(),
            Place::Wiki => None,
            Place::Refuses { what, .. } => Some(format!("GitHub only lets you add files {what} on its website")),
        }
    }

    /// Whether this took what is in the clipboard. Text goes into the field as usual.
    pub(super) fn paste_files(&mut self, item: &ClipboardItem, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let mut new = vec![];
        for entry in item.entries() {
            match entry {
                ClipboardEntry::Image(image) => {
                    let kind = match image.format {
                        ImageFormat::Png => "png",
                        ImageFormat::Jpeg => "jpg",
                        ImageFormat::Webp => "webp",
                        ImageFormat::Gif => "gif",
                        ImageFormat::Svg => "svg",
                        // It becomes a PNG.
                        _ => "",
                    };
                    new.push(New::Picture { kind, bytes: image.bytes.clone() });
                }
                ClipboardEntry::ExternalPaths(paths) => new.extend(paths.paths().iter().cloned().map(New::File)),
                ClipboardEntry::String(_) => {}
            }
        }
        // Some apps put a picture of the text beside it.
        let only_pictures = new.iter().all(|n| matches!(n, New::Picture { .. }));
        if new.is_empty() || (only_pictures && item.text().is_some_and(|text| !text.trim().is_empty())) {
            return false;
        }
        self.add_files(new, window, cx);
        true
    }

    pub(super) fn drop_files(&mut self, paths: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        self.add_files(paths.paths().iter().cloned().map(New::File).collect(), window, cx);
    }

    fn pick_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(why) = self.no_files() {
            self.files.note = Some(why);
            cx.notify();
            return;
        }
        let prompt = Some("Add".into());
        let answer = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = answer.await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                this.add_files(paths.into_iter().map(New::File).collect(), window, cx);
            });
        })
        .detach();
    }

    fn add_files(&mut self, new: Vec<New>, window: &mut Window, cx: &mut Context<Self>) {
        self.files.note = self.no_files().or_else(|| {
            let many = self.files.rows.len() + self.files.arriving + new.len() > MOST_FILES;
            many.then(|| format!("GitHub takes up to {MOST_FILES} files at once"))
        });
        cx.notify();
        if self.files.note.is_some() {
            return;
        }
        if matches!(self.files.place, Place::Wiki) {
            return self.add_wiki_pictures(new, window, cx);
        }
        let shelf = self.files.shelf.get_or_insert_with(|| hub(cx).read(cx).engine.shelf().into()).clone();
        let count = new.len();
        self.files.arriving += count;
        let copies = cx.background_spawn(async move {
            let add = |new: New| match new {
                New::File(path) => shelf.add_file(&path),
                New::Picture { kind, bytes } => shelf.add_picture(kind, &bytes),
            };
            new.into_iter().map(add).collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |this, cx| {
            let added = copies.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.files.arriving -= count;
                let (mut files, mut problems) = (vec![], vec![]);
                for result in added {
                    match result {
                        Ok(url) => {
                            let file = reference(&first_alt(&url), &url);
                            let video = attachments(&file).first().is_some_and(Attachment::is_video);
                            files.push((file, video));
                        }
                        Err(why) => problems.push(why),
                    }
                }
                this.files.note = (!problems.is_empty()).then(|| problems.join(" "));
                if !files.is_empty() {
                    let (text, range) = this.current_selection(window, cx);
                    this.apply_result(insert_files(&text, range, &files), window, cx);
                    this.show_files(window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Forgets the folder once the text went out, so that the next one gets its own.
    pub(super) fn files_left(&mut self, text: &str) {
        self.files.note = None;
        if !text.contains(SCHEME) {
            self.files.shelf = None;
        }
    }

    /// Follows the text: it says which files there are.
    pub(super) fn show_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.value(cx);
        if !text.contains(SCHEME) {
            self.files.rows.clear();
            return;
        }
        let engine = hub(cx).read(cx).engine.clone();
        // A draft from before has files in a folder of its own.
        self.files.shelf.get_or_insert_with(|| engine.shelf().into()).hold(&text);
        let mut old = std::mem::take(&mut self.files.rows);
        let mut rows: Vec<Row> = vec![];
        for file in attachments(&text) {
            if rows.iter().any(|row| row.file.url() == file.url()) {
                continue;
            }
            if let Some(at) = old.iter().position(|row| row.file.url() == file.url()) {
                let mut row = old.swap_remove(at);
                if row.file.alt != file.alt && row.alt.read(cx).value() != file.alt.as_str() {
                    row.alt.update(cx, |input, cx| input.set_value(file.alt.clone(), window, cx));
                }
                row.file = file;
                rows.push(row);
                continue;
            }
            let alt = cx.new(|cx| {
                InputState::new(window, cx).placeholder("Describe this picture").default_value(file.alt.clone())
            });
            cx.subscribe_in(&alt, window, |this, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.describe(input, window, cx);
                }
            })
            .detach();
            rows.push(Row { facts: engine.file_facts(&file), file, alt });
        }
        self.files.rows = rows;
    }

    /// The description of a picture goes into the text.
    fn describe(&mut self, input: &Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.files.rows.iter().find(|row| row.alt == *input) else { return };
        let (url, alt) = (row.file.url(), input.read(cx).value());
        if row.file.alt != alt.as_str() {
            let text = replace(&self.value(cx), &url, |_| reference(&alt, &url));
            self.change_quietly(text, window, cx);
        }
    }

    fn remove_file(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = without(&self.value(cx), url);
        self.change_quietly(text, window, cx);
    }

    fn halve(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.files.rows.get(at) else { return };
        let file = row.file.clone();
        let engine = hub(cx).read(cx).engine.clone();
        let small = cx.background_spawn({
            let file = file.clone();
            async move { engine.halve(&file) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = small.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(new) => {
                        let text = replace(&this.value(cx), &file.url(), |file| reference(&file.alt, &new));
                        this.change_quietly(text, window, cx);
                    }
                    Err(why) => this.files.note = Some(why),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn file_button(&self, cx: &Context<Self>) -> Stateful<Div> {
        let p = cx.palette();
        let refused = self.no_files();
        let tip: SharedString = match &refused {
            Some(why) => format!("{}.", first_upper(why)).into(),
            None if matches!(self.files.place, Place::Wiki) => "Add pictures, or paste them".into(),
            None => "Add pictures or videos, or paste them".into(),
        };
        let icon = octicon(Octicon::Paperclip, if refused.is_some() { p.fg_disabled } else { p.fg_muted });
        div()
            .id("fmt-files")
            .role(Role::Button)
            .aria_label("Add files")
            .size(px(26.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .cursor_pointer()
            .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
            .tooltip(move |window, cx| ui::Tooltip::new(tip.clone()).build(window, cx))
            .on_click(cx.listener(|this, _, window, cx| this.pick_files(window, cx)))
            .child(icon.size(px(14.)))
    }

    /// The files below the text, and what went wrong with others.
    pub(super) fn file_rows(&self, cx: &mut Context<Self>) -> Option<Div> {
        let p = cx.palette();
        // A draft can have files from a time when `gh` was still there.
        let trouble = self.files.trouble.as_ref().filter(|_| !self.files.rows.is_empty());
        let note = self.files.note.as_ref().or(trouble);
        if self.files.rows.is_empty() && note.is_none() && self.files.arriving == 0 {
            return None;
        }
        let line = |d: Div| d.px(px(10.)).py(px(8.)).border_t_1().border_color(color(p.border_muted));
        let rows: Vec<_> = (0..self.files.rows.len()).map(|at| line(self.file_row(at, p, cx))).collect();
        let arriving = (self.files.arriving > 0)
            .then(|| line(div()).text_size(px(12.)).text_color(color(p.fg_muted)).child("Copying…"));
        let note = note.map(|note| line(self.file_note(note, p, cx)));
        Some(vstack(0.).w_full().children(rows).children(arriving).children(note))
    }

    fn file_row(&self, at: usize, p: &'static Palette, cx: &mut Context<Self>) -> Div {
        let Row { file, facts, alt } = &self.files.rows[at];
        let url = file.url();
        let corner = div().size(px(48.)).flex_none().rounded(px(4.)).overflow_hidden().bg(color(p.bg_neutral_muted));
        let corner = corner.flex().items_center().justify_center();
        let picture = hub(cx).read(cx).engine.image(self.account, &url).filter(|_| !file.is_video());
        let corner = match picture {
            Some(picture) => corner.child(img(picture.file).size_full().object_fit(ObjectFit::Cover)),
            None => {
                let icon = if file.is_video() { Octicon::Video } else { Octicon::Image };
                corner.child(octicon(icon, p.fg_muted).size(px(16.)))
            }
        };
        let about = match facts {
            Some(FileFacts { bytes, size: Some((w, h)), .. }) => format!("{} · {w} × {h}", format_bytes(*bytes)),
            Some(FileFacts { bytes, .. }) => format!("{} · plays without a description", format_bytes(*bytes)),
            None => "No longer on this Mac. Add it again".into(),
        };
        let about_color = if facts.is_some() { p.fg_muted } else { p.fg_danger };
        let name = div().min_w_0().truncate().child(file.name.clone());
        let about = div().flex_none().text_color(color(about_color)).child(about);
        let describe = (!file.is_video()).then(|| Input::new(alt).aria_label("Description"));
        let words = vstack(4.)
            .flex_1()
            .min_w_0()
            .child(hstack(8.).w_full().text_size(px(12.)).child(name).child(about))
            .children(describe);
        let half = facts.as_ref().is_some_and(|f| f.can_be_half).then(|| {
            let button = Button::new(("half", at)).small().label("Half size");
            let button = if file.is_half() { button.icon(Octicon::Check) } else { button };
            button
                .tooltip("Screenshots of a Retina display are twice as large as what they show")
                .on_click(cx.listener(move |this, _, window, cx| this.halve(at, window, cx)))
        });
        hstack(8.).w_full().child(corner).child(words).children(half).child(
            crate::bits::icon_button(("remove-file", at), Octicon::X, "Remove this file", p)
                .on_click(cx.listener(move |this, _, window, cx| this.remove_file(&url, window, cx))),
        )
    }

    fn file_note(&self, note: &str, p: &'static Palette, cx: &mut Context<Self>) -> Div {
        let website = match &self.files.place {
            Place::Refuses { url, .. } if !url.is_empty() => {
                let url = url.clone();
                Some(crate::outside("files-on-github", "Open on GitHub", crate::Gap::Attachments, url).small())
            }
            _ => None,
        };
        let hide = self.files.note.is_some().then(|| {
            crate::bits::icon_button("hide-note", Octicon::X, "Hide", p).on_click(cx.listener(|this, _, _, cx| {
                this.files.note = None;
                cx.notify();
            }))
        });
        let text = first_upper(&why(note));
        let text = if text.ends_with('.') { text } else { format!("{text}.") };
        hstack(8.)
            .w_full()
            .child(octicon(Octicon::Alert, p.fg_attention).size(px(14.)))
            .child(div().flex_1().min_w_0().text_size(px(12.)).child(text))
            .children(command_for(note))
            .children(website)
            .children(hide)
    }
}

/// `gh` keeps its name.
fn first_upper(text: &str) -> String {
    let mut letters = text.chars();
    match letters.next() {
        Some(first) if !text.starts_with("gh ") => first.to_uppercase().chain(letters).collect(),
        _ => text.into(),
    }
}

#[cfg(test)]
pub(super) mod tests {
    use core::prelude::v1::test;

    use super::*;

    const HOME: &str = "oxel-attachment:0123456789abcdef";

    #[test]
    fn files_get_lines_of_their_own() {
        let one = |text: &str, at: usize, video| {
            let result = insert_files(text, at..at, &[("F".into(), video)]);
            assert_eq!(result.selection.start, result.selection.end);
            (result.text, result.selection.start)
        };
        assert_eq!(one("", 0, false), ("F\n".into(), 2));
        assert_eq!(one("Look:", 5, false), ("Look:\nF\n".into(), 8));
        assert_eq!(one("Look: there", 6, true), ("Look: \n\nF\n\nthere".into(), 11));
        assert_eq!(one("a\n\nb", 1, false), ("a\nF\n\nb".into(), 5));
        let two = insert_files("", 0..0, &[("A".into(), false), ("B".into(), true)]);
        assert_eq!(two.text, "A\n\nB\n\n");
    }

    #[test]
    fn a_file_leaves_no_gap_behind() {
        let url = format!("{HOME}/a.png");
        let file = reference("a", &url);
        assert_eq!(without(&format!("One\n\n{file}\n\nTwo"), &url), "One\n\nTwo");
        assert_eq!(without(&format!("See {file} there"), &url), "See  there");
        assert_eq!(without(&format!("{file}\n"), &url), "");
        assert_eq!(without(&format!("One\n{file}"), &format!("{HOME}/b.png")), format!("One\n{file}"));
    }

    #[test]
    fn a_description_changes_only_its_own_file() {
        let (a, b) = (format!("{HOME}/login-page.png"), format!("{HOME}/b.png"));
        let text = format!("{} {} {}", reference("x", &a), reference("x", &b), reference("x", &a));
        let new = replace(&text, &a, |_| reference("y", &a));
        assert_eq!(new, format!("{} {} {}", reference("y", &a), reference("x", &b), reference("y", &a)));
        assert_eq!(first_alt(&a), "login page");
    }

    /// An editor in a window, with a cache and an engine that reach nothing.
    pub(in crate::editor) fn editor(dir: &std::path::Path, cx: &mut TestAppContext) -> WindowHandle<MarkdownEditor> {
        let store = Arc::new(store::Store::open(&dir.join("oxel.db")).unwrap());
        let mut config = sync::Config::new(dir.into());
        (config.web, config.api) = ("http://127.0.0.1:1".into(), "http://127.0.0.1:1".into());
        // Never started here: only its answer about files counts.
        config.gh = Some("/nowhere/gh".into());
        let vault = Arc::new(github::vault::MemoryVault::default());
        let engine = Arc::new(sync::Engine::start(store.clone(), vault, config));
        cx.update(|cx| {
            gpui_kit::init(cx);
            ui::theme::apply(ui::Look::default(), WindowAppearance::Light, cx);
            crate::Hub::install(store, engine, settings::SettingsFile::open(dir.join("settings.toml")), cx);
        });
        cx.add_window(|window, cx| {
            let mut editor = MarkdownEditor::new(1, "acme/rocket".into(), "", "", (3, 9), window, cx);
            editor.files.place = Place::Takes;
            editor.focus(window, cx);
            editor
        })
    }

    fn picture() -> gpui_kit::Image {
        let mut png = std::io::Cursor::new(vec![]);
        image::RgbImage::new(8, 4).write_to(&mut png, image::ImageFormat::Png).unwrap();
        gpui_kit::Image::from_bytes(ImageFormat::Png, png.into_inner())
    }

    #[gpui_kit::test]
    fn a_pasted_picture_is_kept_described_and_taken_out(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let window = editor(dir.path(), cx);
        let text = |cx: &mut TestAppContext| window.update(cx, |e, _, cx| e.value(cx).to_string()).unwrap();
        cx.write_to_clipboard(ClipboardItem::new_image(&picture()));
        cx.simulate_keystrokes(window.into(), "secondary-v");
        cx.run_until_parked();
        let pasted = text(cx);
        let file = attachments(&pasted).remove(0);
        assert_eq!((file.alt.as_str(), file.name.as_str()), ("image", "image.png"));

        window
            .update(cx, |editor, window, cx| {
                let row = &editor.files.rows[0];
                assert_eq!(row.facts.as_ref().unwrap().size, Some((8, 4)));
                let input = row.alt.clone();
                input.update(cx, |input, cx| input.set_value("The [new] page", window, cx));
                editor.describe(&input, window, cx);
                editor.halve(0, window, cx);
            })
            .unwrap();
        cx.run_until_parked();
        let file = attachments(&text(cx)).remove(0);
        assert_eq!((file.alt.as_str(), file.name.as_str()), ("The [new] page", "image-half.png"));

        window.update(cx, |editor, window, cx| editor.remove_file(&file.url(), window, cx)).unwrap();
        cx.run_until_parked();
        assert_eq!(text(cx), "");
        // It comes back with undo, and is still there.
        cx.simulate_keystrokes(window.into(), "secondary-z");
        cx.run_until_parked();
        assert_eq!(attachments(&text(cx)).remove(0).url(), file.url());
        window.update(cx, |editor, _, _| assert!(editor.files.rows[0].facts.is_some())).unwrap();
    }

    #[gpui_kit::test]
    fn text_is_pasted_and_files_are_refused_where_there_is_no_way(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let window = editor(dir.path(), cx);
        window.update(cx, |editor, _, _| editor.refuse_files("to comments on code", "https://x".into())).unwrap();
        cx.write_to_clipboard(ClipboardItem::new_string("words".into()));
        cx.simulate_keystrokes(window.into(), "secondary-v");
        cx.write_to_clipboard(ClipboardItem::new_image(&picture()));
        cx.simulate_keystrokes(window.into(), "secondary-v");
        cx.run_until_parked();
        window
            .update(cx, |editor, _, cx| {
                assert_eq!(editor.value(cx), "words");
                let note = editor.files.note.as_deref().unwrap();
                assert_eq!(note, "GitHub only lets you add files to comments on code on its website");
            })
            .unwrap();
    }
}
