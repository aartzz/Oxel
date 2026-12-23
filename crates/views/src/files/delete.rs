//! Deleting a file, or a folder with everything in it.

use std::rc::Rc;

use github::code::GitTree;
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{
    Priority, code as pages,
    commit::{Content, FileChange},
};
use ui::{ActiveLook, Octicon, Scrollbar, color, octicon};

use super::{
    Changes, CommitChanges, Desk, Landed, buttons, note,
    text::{folder_of, name_of},
};
use crate::{
    Page, Route,
    bits::{gutter, hstack, list_box, page_column, strong, vstack},
    code::state_box,
    hub,
};

const ROW: f32 = 41.;

pub struct DeletePage {
    desk: Desk,
    /// Everything that goes. `None` until GitHub said what is there.
    files: Option<Vec<String>>,
    /// GitHub names only a part of a very large repository.
    cut: bool,
    says: Option<&'static str>,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
}

/// The files at a path: itself, or what is in it.
fn files_at(tree: &GitTree, path: &str) -> Vec<String> {
    let inside = format!("{path}/");
    let here = |name: &str| name == path || name.starts_with(&inside);
    tree.tree.iter().filter(|e| e.kind != "tree" && here(&e.path)).map(|e| e.path.clone()).collect()
}

impl DeletePage {
    pub fn new(
        account: u64,
        repo: String,
        rev: String,
        path: String,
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
        let folder = folder_of(&path).to_string();
        let mut this = Self {
            desk: Desk::new(account, repo, rev, path, folder),
            files: None,
            cut: false,
            says: None,
            scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
        };
        this.desk.ask(0, cx);
        this.desk.read(cx);
        this.want_tree(cx);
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
        let hub = hub(cx).read(cx);
        if hub.engine.page_state(self.desk.account, &self.tree().key()).loading {
            return;
        }
        if let Some(tree) = hub.saved::<GitTree>(self.desk.account, &self.tree()) {
            self.files = Some(files_at(&tree, &self.desk.path));
            self.cut = tree.truncated;
        }
        cx.notify();
    }

    fn is_ready(&self) -> bool {
        !self.cut && self.desk.head().is_some() && self.files.as_ref().is_some_and(|files| !files.is_empty())
    }
}

impl Changes for DeletePage {
    fn desk(&mut self) -> &mut Desk {
        &mut self.desk
    }

    fn back(&self) -> Route {
        let Desk { repo, branch, path, .. } = &self.desk;
        Route::Code { repo: repo.clone(), rev: branch.clone(), path: path.clone() }
    }

    fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(files) = self.files.as_ref().filter(|_| self.is_ready()) else { return };
        let gone = |path: &String| FileChange { path: path.clone(), was: None, content: Content::Gone, mode: None };
        let files = files.iter().map(gone).collect();
        self.open_commit(files, format!("Delete {}", name_of(&self.desk.path)), window, cx);
    }

    fn done(&mut self, landed: Landed, _: &mut Window, cx: &mut Context<Self>) {
        self.desk.leave(&landed, self.desk.folder.clone(), cx);
    }

    fn moved_on(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.says = Some("Somebody changed what you want to delete. Look at the list again before you go on.");
        self.desk.ask(0, cx);
        cx.notify();
    }
}

impl Focusable for DeletePage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for DeletePage {
    fn title(&self, _: &App) -> SharedString {
        let (repo, path) = (self.desk.repo.clone(), self.desk.path.clone());
        Route::DeleteFile { repo, rev: String::new(), path }.title().into()
    }

    fn heading(&self, _: &App) -> SharedString {
        format!("{} / {}", self.desk.repo, self.desk.path).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Trash, cx.palette().fg_muted)
    }
}

impl Render for DeletePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let view = cx.weak_entity();
        let retry = Rc::new(move |cx: &mut App| {
            let _ = view.update(cx, |this, cx| {
                this.desk.ask(0, cx);
                this.want_tree(cx);
                cx.notify();
            });
        });
        let page = div()
            .id("delete-page")
            .key_context("ChangeFiles")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &CommitChanges, window, cx| this.commit(window, cx)));
        if let Some(instead) = self.desk.instead(retry.clone(), cx) {
            return page.child(instead);
        }
        let Some(files) = &self.files else {
            let state = hub(cx).read(cx).engine.page_state(self.desk.account, &self.tree().key());
            return page.child(state_box(self.desk.account, &state, "GitHub named no files.", retry, cx));
        };
        if files.is_empty() && !self.cut {
            let up = Route::Code {
                repo: self.desk.repo.clone(),
                rev: self.desk.branch.clone(),
                path: self.desk.folder.clone(),
            };
            let text = format!("There is no {} on this branch.", self.desk.path);
            return page.child(self.desk.sorry(text, Some(("Go to the folder", up)), cx));
        }
        let place = hstack(8.)
            .flex_1()
            .min_w_0()
            .child(self.desk.crumbs(&self.desk.folder, cx))
            .child(strong(name_of(&self.desk.path).to_string()).text_size(px(16.)))
            .child(self.desk.on_branch(cx));
        let what = match (files.len(), files.first() == Some(&self.desk.path)) {
            (1, true) => "This file goes away. Earlier commits still have it.".to_string(),
            (1, false) => "1 file goes away with this folder. Earlier commits still have it.".into(),
            (n, _) => format!("{n} files go away with this folder. Earlier commits still have them."),
        };
        let cut = "GitHub names only a part of this repository's files, because there are so many. Delete this folder \
                   in a clone.";
        let count = files.len();
        let rows = uniform_list(
            "deleted",
            count,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let p = cx.palette();
                let names = this.files.as_deref().unwrap_or_default();
                let row = |i: usize| {
                    hstack(8.)
                        .w_full()
                        .h(px(ROW))
                        .px(px(16.))
                        .when(i > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
                        .child(octicon(Octicon::FileRemoved, p.fg_danger))
                        .child(div().min_w_0().truncate().child(names.get(i).cloned().unwrap_or_default()))
                };
                range.map(row).collect()
            }),
        );
        let list = list_box(ROW * count as f32, p)
            .relative()
            .child(rows.track_scroll(&self.scroll).size_full())
            .child(Scrollbar::vertical(&self.scroll));
        let column =
            page_column(window).flex_1().min_h_0().flex().flex_col().gap(px(16.)).pt(px(16.)).pb(gutter(window));
        page.child(
            column
                .child(hstack(16.).child(place).child(buttons(self.is_ready(), cx)))
                .children(self.desk.fork_note(cx))
                .children(self.says.map(|text| note(Octicon::Info, text, cx)))
                .when(self.cut, |d| d.child(crate::repos::trouble(cut, cx)))
                .child(vstack(0.).child(what))
                .child(list),
        )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use github::code::TreeEntry;

    use super::*;

    #[test]
    fn a_folder_goes_with_all_of_it() {
        let entry = |path: &str, kind: &str| TreeEntry { path: path.into(), kind: kind.into(), ..TreeEntry::default() };
        let all =
            [("docs", "tree"), ("docs/a.md", "blob"), ("docs/b/c.md", "blob"), ("docs.md", "blob"), ("lib", "commit")];
        let tree = GitTree { tree: all.map(|(path, kind)| entry(path, kind)).to_vec(), ..GitTree::default() };
        assert_eq!(files_at(&tree, "docs"), ["docs/a.md", "docs/b/c.md"]);
        assert_eq!(files_at(&tree, "docs.md"), ["docs.md"]);
        assert_eq!(files_at(&tree, "lib"), ["lib"]);
    }
}
