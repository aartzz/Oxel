//! Putting files of this Mac into a repository, without a clone.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
};

use github::code::GitTree;
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{
    Priority, code as pages,
    commit::{Content, FileChange, MAX_UPLOAD},
};
use ui::{ActiveLook, Button, Octicon, Scrollbar, color, octicon};

use super::{Changes, CommitChanges, Desk, Landed, buttons, note, text::name_of};
use crate::{
    Page, Route,
    bits::{gutter, hstack, icon_button, list_box, page_column, strong, tag, vstack},
    code::format_bytes,
    hub,
    repos::small_note,
};

const ROW: f32 = 41.;
/// All of them wait in memory while they are sent.
const MAX_FILES: usize = 300;
const MAX_TOTAL: u64 = 100_000_000;

/// A file that waits to be sent.
#[derive(Debug, Clone, PartialEq)]
struct Waiting {
    file: PathBuf,
    /// Where it goes, from the root of the repository.
    path: String,
    size: u64,
    /// Whether this Mac runs it as a program.
    program: bool,
}

/// The files that were chosen, with everything in the folders among them. Links and what git or the
/// Finder keep for themselves stay out.
fn collect(chosen: &[PathBuf], folder: &str) -> Vec<Waiting> {
    fn walk(file: &Path, path: String, all: &mut Vec<Waiting>) {
        let name = name_of(&path);
        // One more than fits, to see that there are too many.
        if all.len() > MAX_FILES || [".git", ".DS_Store"].contains(&name) {
            return;
        }
        let Ok(meta) = std::fs::symlink_metadata(file) else { return };
        if meta.is_dir() {
            let Ok(entries) = std::fs::read_dir(file) else { return };
            let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
            entries.sort();
            for entry in entries {
                if let Some(name) = entry.file_name().and_then(|n| n.to_str()) {
                    walk(&entry, format!("{path}/{name}"), all);
                }
            }
        } else if meta.is_file() {
            #[cfg(unix)]
            let program = std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o111 != 0;
            #[cfg(not(unix))]
            let program = false;
            all.push(Waiting { file: file.into(), path, size: meta.len(), program });
        }
    }
    let mut all = vec![];
    for file in chosen {
        let Some(name) = file.file_name().and_then(|n| n.to_str()) else { continue };
        let path = if folder.is_empty() { name.into() } else { format!("{folder}/{name}") };
        walk(file, path, &mut all);
    }
    all
}

pub struct UploadPage {
    desk: Desk,
    files: Vec<Waiting>,
    /// What the repository has already, with git's modes.
    there: HashMap<String, String>,
    /// Folders are being read.
    reading: usize,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
}

impl UploadPage {
    pub fn new(
        account: u64,
        repo: String,
        rev: String,
        folder: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.subscribe_in(&hub(cx).clone(), window, |this, _, change: &Change, _, cx| match change {
            change if this.desk.is_about(change) => {
                this.desk.read(cx);
                this.want_tree(cx);
                cx.notify();
            }
            Change::Page(account, key) if *account == this.desk.account && *key == this.tree().key() => {
                this.read_tree(cx);
            }
            _ => {}
        })
        .detach();
        let mut this = Self {
            desk: Desk::new(account, repo, rev, String::new(), folder),
            files: vec![],
            there: HashMap::new(),
            reading: 0,
            scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
        };
        this.desk.ask(0, cx);
        this.desk.read(cx);
        this.want_tree(cx);
        let dropped = hub(cx).clone().update(cx, |hub, _| std::mem::take(&mut hub.dropped));
        this.add(dropped, cx);
        this
    }

    fn tree(&self) -> sync::Want {
        pages::tree(&self.desk.repo, &self.desk.branch, true)
    }

    fn want_tree(&mut self, cx: &mut Context<Self>) {
        if self.desk.head().is_some() {
            hub(cx).read(cx).engine.want(self.desk.account, self.tree(), Priority::Now, 0);
            self.read_tree(cx);
        }
    }

    fn read_tree(&mut self, cx: &mut Context<Self>) {
        let saved = hub(cx).read(cx).saved::<GitTree>(self.desk.account, &self.tree());
        let entries = saved.iter().flat_map(|tree| &tree.tree);
        self.there = entries.filter(|e| e.kind == "blob").map(|e| (e.path.clone(), e.mode.clone())).collect();
        cx.notify();
    }

    fn add(&mut self, chosen: Vec<PathBuf>, cx: &mut Context<Self>) {
        if chosen.is_empty() {
            return;
        }
        self.reading += 1;
        let folder = self.desk.folder.clone();
        let work = cx.background_spawn(async move { collect(&chosen, &folder) });
        cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                this.reading -= 1;
                // The same file again is a newer version of it.
                let new: HashSet<&str> = found.iter().map(|w| &*w.path).collect();
                this.files.retain(|w| !new.contains(&*w.path));
                this.files.extend(found);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn choose(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: true,
            multiple: true,
            prompt: Some("Upload".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else { return };
            let _ = this.update(cx, |this, cx| this.add(paths, cx));
        })
        .detach();
    }

    /// Why these files can't be sent.
    fn trouble(&self) -> Option<String> {
        let total: u64 = self.files.iter().map(|w| w.size).sum();
        if self.files.len() > MAX_FILES {
            return Some(format!("Up to {MAX_FILES} files fit into one commit here. Use a clone for more."));
        }
        if self.files.iter().any(|w| w.size > MAX_UPLOAD) {
            return Some("GitHub takes files of up to 25 MB this way. Remove the larger ones, or use Git LFS.".into());
        }
        (total > MAX_TOTAL).then(|| "Up to 100 MB fit into one commit here. Send them in parts.".into())
    }

    fn is_ready(&self) -> bool {
        self.desk.head().is_some() && self.reading == 0 && !self.files.is_empty() && self.trouble().is_none()
    }

    fn row(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let Some(waiting) = self.files.get(i) else { return div().into_any_element() };
        let shown = waiting.path.strip_prefix(&self.desk.folder).unwrap_or(&waiting.path).trim_start_matches('/');
        let remove = icon_button(("remove", i), Octicon::X, "Don't upload it", p);
        hstack(8.)
            .w_full()
            .h(px(ROW))
            .pl(px(16.))
            .pr(px(8.))
            .when(i > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
            .child(octicon(Octicon::File, p.fg_muted))
            .child(div().min_w_0().truncate().child(shown.to_string()))
            .when(self.there.contains_key(&waiting.path), |d| d.child(tag("Replaces", p.fg_muted, p.border_default)))
            .when(waiting.size > MAX_UPLOAD, |d| d.child(tag("Too large", p.fg_danger, p.border_danger_muted)))
            .child(div().flex_1())
            .child(small_note(format_bytes(waiting.size), cx).flex_none())
            .child(remove.on_click(cx.listener(move |this, _, _, cx| {
                if i < this.files.len() {
                    this.files.remove(i);
                }
                cx.notify();
            })))
            .into_any_element()
    }
}

impl Changes for UploadPage {
    fn desk(&mut self) -> &mut Desk {
        &mut self.desk
    }

    fn back(&self) -> Route {
        let Desk { repo, branch, folder, .. } = &self.desk;
        Route::Code { repo: repo.clone(), rev: branch.clone(), path: folder.clone() }
    }

    fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_ready() {
            return;
        }
        let one = |waiting: &Waiting| FileChange {
            path: waiting.path.clone(),
            was: None,
            content: Content::Upload(waiting.file.clone()),
            mode: self.there.get(&waiting.path).cloned().or(waiting.program.then(|| "100755".into())),
        };
        let files: Vec<_> = self.files.iter().map(one).collect();
        let says = match &files[..] {
            [file] => format!("Add {}", name_of(&file.path)),
            _ => "Add files via upload".into(),
        };
        self.open_commit(files, says, window, cx);
    }

    fn done(&mut self, landed: Landed, _: &mut Window, cx: &mut Context<Self>) {
        self.desk.leave(&landed, self.desk.folder.clone(), cx);
    }

    /// What is uploaded wins, now that the user knows about the others.
    fn moved_on(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.desk.ask(0, cx);
        cx.notify();
    }
}

impl Focusable for UploadPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for UploadPage {
    fn title(&self, _: &App) -> SharedString {
        Route::UploadFiles { repo: self.desk.repo.clone(), rev: String::new(), folder: String::new() }.title().into()
    }

    fn heading(&self, _: &App) -> SharedString {
        format!("{} / upload", self.desk.repo).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Upload, cx.palette().fg_muted)
    }
}

impl Render for UploadPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let view = cx.weak_entity();
        let retry = Rc::new(move |cx: &mut App| {
            let _ = view.update(cx, |this, cx| {
                this.desk.ask(0, cx);
                cx.notify();
            });
        });
        let page = div()
            .id("upload-page")
            .key_context("ChangeFiles")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &CommitChanges, window, cx| this.commit(window, cx)));
        if let Some(instead) = self.desk.instead(retry, cx) {
            return page.child(instead);
        }
        let head = hstack(16.)
            .child(
                hstack(8.)
                    .flex_1()
                    .min_w_0()
                    .child(self.desk.crumbs(&self.desk.folder, cx))
                    .child(self.desk.on_branch(cx)),
            )
            .child(buttons(self.is_ready(), cx));
        let choose = Button::new("choose-files").label("Choose files…");
        let zone = vstack(8.)
            .id("drop-zone")
            .flex_none()
            .items_center()
            .justify_center()
            .h(px(if self.files.is_empty() { 240. } else { 120. }))
            .rounded(px(6.))
            .border_1()
            .border_dashed()
            .border_color(color(p.border_default))
            .drag_over::<ExternalPaths>(move |s, _, _, _| {
                s.bg(color(p.bg_accent_muted)).border_color(color(p.border_accent_emphasis))
            })
            .on_drop(cx.listener(|this, dropped: &ExternalPaths, _, cx| this.add(dropped.paths().to_vec(), cx)))
            .when(self.files.is_empty(), |d| d.child(octicon(Octicon::Upload, p.fg_muted).size(px(24.))))
            .child(strong(if self.reading > 0 { "Reading…" } else { "Drop files or folders here" }))
            .child(choose.on_click(cx.listener(|this, _, _, cx| this.choose(cx))));
        let list = (!self.files.is_empty()).then(|| {
            let rows = uniform_list(
                "uploads",
                self.files.len(),
                cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                    range.map(|i| this.row(i, cx)).collect()
                }),
            );
            list_box(ROW * self.files.len() as f32, p)
                .relative()
                .child(rows.track_scroll(&self.scroll).size_full())
                .child(Scrollbar::vertical(&self.scroll))
        });
        let trouble = self.trouble().map(|text| crate::repos::trouble(text, cx));
        let total = self.files.iter().map(|w| w.size).sum();
        let count = match self.files.len() {
            1 => format!("1 file, {}", format_bytes(total)),
            n => format!("{n} files, {}", format_bytes(total)),
        };
        let count = (!self.files.is_empty()).then(|| strong(count));
        let column =
            page_column(window).flex_1().min_h_0().flex().flex_col().gap(px(16.)).pt(px(16.)).pb(gutter(window));
        let more = note(
            Octicon::Info,
            ui::mac!("Folders come with everything in them, except .git and hidden files of the Finder."),
            cx,
        );
        page.child(
            column
                .child(head)
                .children(self.desk.fork_note(cx))
                .child(zone)
                .children(trouble)
                .children(count)
                .children(list)
                .when(self.files.is_empty(), |d| d.child(more)),
        )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn folders_come_with_what_is_in_them() {
        let home = std::env::temp_dir().join(format!("oxel-upload-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("site/.git")).unwrap();
        std::fs::create_dir_all(home.join("site/img")).unwrap();
        for name in ["site/index.html", "site/.DS_Store", "site/.git/config", "site/img/a.png", "run.sh"] {
            std::fs::write(home.join(name), "abc").unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(home.join("run.sh"), PermissionsExt::from_mode(0o755)).unwrap();
            std::os::unix::fs::symlink("/etc/hosts", home.join("site/hosts")).unwrap();
        }
        let found = collect(&[home.join("run.sh"), home.join("site"), home.join("gone")], "docs");
        let names: Vec<_> = found.iter().map(|w| (&*w.path, w.size, w.program)).collect();
        let site = [("docs/site/img/a.png", 3, false), ("docs/site/index.html", 3, false)];
        assert_eq!(names, [&[("docs/run.sh", 3, cfg!(unix))][..], &site].concat());
        assert_eq!(collect(&[home.join("run.sh")], "")[0].path, "run.sh");
        std::fs::remove_dir_all(home).unwrap();
    }
}
