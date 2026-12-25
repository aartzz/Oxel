//! Changelists: named groups of changed files that are committed one by one.

use std::{collections::HashSet, path::Path};

use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Button, ButtonVariants, Disableable, DropdownMenu, Octicon, PopupMenu, color, menu_item};

use super::{
    BusyOp, LocalPage,
    changes::{FileEntry, GroupedFiles},
    commit_form::strs,
    stashes::{Prompt, ask_name},
};
use crate::{
    bits::{counter, hstack},
    hub,
};

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Changelists {
    pub lists: Vec<Changelist>,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Changelist {
    pub name: String,
    pub paths: Vec<String>,
}

impl Changelists {
    fn validate(&self, name: &str, old: Option<&str>) -> Result<String, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Enter a changelist name.".into());
        }
        if self.lists.iter().any(|l| Some(l.name.as_str()) != old && l.name.to_lowercase() == name.to_lowercase()) {
            return Err("A changelist with that name already exists.".into());
        }
        Ok(name.into())
    }

    fn add(&mut self, name: &str) -> Result<(), String> {
        let name = self.validate(name, None)?;
        self.lists.push(Changelist { name, paths: vec![] });
        Ok(())
    }

    fn rename(&mut self, old: &str, name: &str) -> Result<(), String> {
        let name = self.validate(name, Some(old))?;
        let list = self.lists.iter_mut().find(|l| l.name == old).ok_or("Changelist no longer exists.")?;
        list.name = name;
        Ok(())
    }

    fn remove(&mut self, name: &str) {
        self.lists.retain(|l| l.name != name);
    }

    fn move_paths(&mut self, paths: &[String], to: Option<&str>) {
        if to.is_some_and(|name| !self.lists.iter().any(|l| l.name == name)) {
            return;
        }
        for list in &mut self.lists {
            list.paths.retain(|p| !paths.contains(p));
            if Some(list.name.as_str()) == to {
                for p in paths {
                    if !list.paths.contains(p) {
                        list.paths.push(p.clone())
                    }
                }
            }
        }
    }

    /// Takes the files of the lists out of "Staged" and "Changes".
    pub(super) fn sort_out(&self, mut files: GroupedFiles) -> GroupedFiles {
        for list in &self.lists {
            let ours = |e: &mut FileEntry| list.paths.contains(&e.path);
            let mut rows: Vec<_> = files.staged.extract_if(.., ours).collect();
            rows.extend(files.unstaged.extract_if(.., ours));
            rows.sort_by(|a, b| a.path.cmp(&b.path));
            files.lists.push((list.name.clone(), rows));
        }
        files
    }

    fn list_of(&self, path: &str) -> Option<&str> {
        self.lists.iter().find(|l| l.paths.iter().any(|p| p == path)).map(|l| l.name.as_str())
    }

    fn after_commit(&mut self, name: &str, still_changed: &[String]) -> Option<String> {
        let changed = still_changed.iter().collect::<HashSet<_>>();
        let index = self.lists.iter().position(|l| l.name == name)?;
        self.lists[index].paths.retain(|p| changed.contains(p));
        let next = self.lists[index + 1..]
            .iter()
            .chain(&self.lists[..index])
            .find(|l| l.paths.iter().any(|p| changed.contains(p)))
            .map(|l| l.name.clone());
        if self.lists[index].paths.is_empty() {
            self.lists.remove(index);
        }
        next
    }
}

fn key(path: &Path) -> String {
    format!("changelists:{}", path.display())
}

pub(super) fn load(path: &Path, cx: &App) -> Changelists {
    hub(cx).read(cx).store.setting(&key(path)).ok().flatten().unwrap_or_default()
}

impl GroupedFiles {
    pub(super) fn commit_paths(&self, target: Option<&str>, amend: bool) -> Result<Option<Vec<String>>, &'static str> {
        if let Some(name) = target {
            let paths =
                self.lists.iter().find(|(n, _)| n == name).map(|(_, rows)| unique_paths(rows)).unwrap_or_default();
            if paths.is_empty() {
                return Err("No changes in this list");
            }
            return Ok(Some(paths.into_iter().map(str::to_owned).collect()));
        }
        let hidden = self.lists.iter().any(|(_, rows)| rows.iter().any(|r| r.staged));
        if self.staged.is_empty() {
            if !amend {
                return Err("Stage at least one file before committing.");
            }
            if hidden {
                return Err("Staged files are in changelists. Unstage them, or commit their list first.");
            }
        }
        Ok(hidden.then(|| self.staged.iter().map(|r| r.path.clone()).collect()))
    }
}

/// A name for a button.
pub(super) fn short(name: &str) -> String {
    if name.chars().count() <= 24 {
        name.to_owned()
    } else {
        format!("{}…", name.chars().take(23).collect::<String>())
    }
}

fn unique_paths(rows: &[FileEntry]) -> Vec<&str> {
    let mut seen = HashSet::new();
    rows.iter().map(|r| r.path.as_str()).filter(|p| seen.insert(*p)).collect()
}

impl LocalPage {
    pub(super) fn lists_enabled(&self) -> bool {
        matches!(self.operation, None | Some(git::Operation::Bisect))
    }

    fn save_lists(&self, cx: &mut Context<Self>) {
        let store = &hub(cx).read(cx).store;
        let key = key(&self.path);
        if self.changelists.lists.is_empty() {
            let _ = store.forget_setting(&key);
        } else {
            let _ = store.set_setting(&key, &self.changelists);
        }
        cx.notify();
    }

    pub(super) fn committed_list(&mut self, name: &str, changed: &[String], cx: &mut Context<Self>) {
        self.next_list = self.changelists.after_commit(name, changed);
        if !self.changelists.lists.iter().any(|l| l.name == name) && self.target.as_deref() == Some(name) {
            self.target = None;
        }
        self.save_lists(cx);
    }

    pub(super) fn set_target(&mut self, name: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() || !self.lists_enabled() {
            return;
        }
        self.target = name;
        self.next_list = None;
        self.sync_form(window, cx);
        cx.notify();
    }

    fn edit_list(&mut self, old: &str, new: Option<String>, cx: &mut Context<Self>) {
        if !self.lists_enabled() || self.busy.is_some() {
            return;
        }
        if let Some(name) = &new {
            if name == old {
                return;
            }
            if let Err(e) = self.changelists.rename(old, name) {
                self.set_plain_error(e, cx);
                return;
            }
        } else {
            self.changelists.remove(old)
        }
        self.move_list_draft(old, new.as_deref(), cx);
        if self.target.as_deref() == Some(old) {
            self.target = new.clone();
        }
        cx.notify();
        if self.next_list.as_deref() == Some(old) {
            self.next_list = new;
        }
        self.save_lists(cx);
    }

    pub(super) fn new_list(&self, path: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        ask_name(
            Prompt::NewList,
            move |this, name, cx| {
                if !this.lists_enabled() {
                    return;
                }
                if let Err(e) = this.changelists.add(&name) {
                    this.set_plain_error(e, cx);
                    return;
                }
                if let Some(path) = path {
                    this.changelists.move_paths(&[path], Some(&name));
                }
                this.save_lists(cx);
            },
            window,
            cx,
        )
    }

    /// Stages what is under "Changes", or unstages what is under "Staged". Files in lists aren't meant.
    pub(super) fn stage_shown(&mut self, staged: bool, cx: &mut Context<Self>) {
        let grouped = self.grouped_files();
        let listed = grouped.lists.iter().any(|(_, rows)| !rows.is_empty());
        let shown = if staged { grouped.staged } else { grouped.unstaged };
        // A rename is two files to git.
        let paths: Vec<String> = shown.into_iter().flat_map(|e| e.old_path.into_iter().chain([e.path])).collect();
        self.run_mutation(
            BusyOp::Stage,
            false,
            move |repo| match (listed, staged) {
                (false, true) => repo.unstage_all(),
                (false, false) => repo.stage_all(),
                (true, true) => repo.unstage(&strs(&paths)),
                (true, false) => repo.stage(&strs(&paths)),
            },
            cx,
        );
    }

    /// Says in the form that only a list is committed.
    pub(super) fn render_target(&self, grouped: &GroupedFiles, cx: &mut Context<Self>) -> Option<Div> {
        let name = self.target.as_ref()?;
        let p = cx.palette();
        let count = grouped.lists.iter().find(|(n, _)| n == name).map_or(0, |(_, rows)| unique_paths(rows).len());
        let files = if count == 1 { "1 file".into() } else { format!("{count} files") };
        Some(
            hstack(6.)
                .px(px(8.))
                .py(px(2.))
                .rounded(px(6.))
                .bg(color(p.bg_accent_muted))
                .child(div().min_w_0().truncate().child(format!("Only “{name}”")))
                .child(div().flex_1().flex_none().text_color(color(p.fg_muted)).child(files))
                .child(
                    Button::new("no-target")
                        .xsmall()
                        .ghost()
                        .icon(Octicon::X)
                        .tooltip("Commit what is staged instead")
                        .accessibility_label("Commit what is staged instead")
                        .disabled(self.busy.is_some())
                        .on_click(cx.listener(|this, _, window, cx| this.set_target(None, window, cx))),
                ),
        )
    }

    pub(super) fn list_header(&self, i: usize, name: &str, rows: &[FileEntry], cx: &Context<Self>) -> Div {
        let p = cx.palette();
        let busy = self.busy.is_some();
        let target = name.to_owned();
        let old = target.clone();
        let page = cx.weak_entity();
        hstack(6.)
            .px(px(16.))
            .py(px(6.))
            .bg(color(if self.target.as_deref() == Some(name) { p.bg_accent_muted } else { p.bg_muted }))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name.to_owned()),
            )
            .child(counter(unique_paths(rows).len(), p))
            .child(
                Button::new(("commit-list", i)).xsmall().ghost().label("Commit…").disabled(busy).on_click(
                    cx.listener(move |this, _, window, cx| this.set_target(Some(target.clone()), window, cx)),
                ),
            )
            .child(
                Button::new(("list-menu", i))
                    .xsmall()
                    .ghost()
                    .icon(Octicon::KebabHorizontal)
                    .accessibility_label("More for this changelist")
                    .disabled(busy)
                    .dropdown_menu(move |menu, _, _| {
                        let rename = old.clone();
                        let delete = old.clone();
                        let view = page.clone();
                        let other = page.clone();
                        menu.item(menu_item("Rename…", None).on_click(move |_, window, cx| {
                            let old = rename.clone();
                            let _ = view.update(cx, |_, cx| {
                                ask_name(
                                    Prompt::RenameList(old.clone()),
                                    move |this, name, cx| this.edit_list(&old, Some(name), cx),
                                    window,
                                    cx,
                                )
                            });
                        }))
                        .item(menu_item("Delete changelist", None).on_click(
                            move |_, _, cx| {
                                let _ = other.update(cx, |this, cx| this.edit_list(&delete, None, cx));
                            },
                        ))
                    }),
            )
    }
}

pub(super) fn move_menu(
    menu: PopupMenu,
    page: WeakEntity<LocalPage>,
    path: String,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(view) = page.upgrade() else { return menu };
    let this = view.read(cx);
    if !this.lists_enabled() || this.busy.is_some() {
        return menu;
    }
    let names = this.changelists.lists.iter().map(|l| l.name.clone()).collect::<Vec<_>>();
    let listed = this.changelists.list_of(&path).is_some();
    menu.submenu("Move to changelist", window, cx, move |mut menu, _, _| {
        let item = |label: String, to: Option<String>| {
            let page = page.clone();
            let path = path.clone();
            menu_item(label, None).on_click(move |_, _, cx| {
                let _ = page.update(cx, |this, cx| {
                    if this.lists_enabled() && this.busy.is_none() {
                        this.changelists.move_paths(std::slice::from_ref(&path), to.as_deref());
                        this.save_lists(cx);
                    }
                });
            })
        };
        for name in &names {
            menu = menu.item(item(name.clone(), Some(name.clone())));
        }
        let view = page.clone();
        let file = path.clone();
        menu = menu.item(menu_item("New changelist…", None).on_click(move |_, window, cx| {
            let _ = view.update(cx, |this, cx| this.new_list(Some(file.clone()), window, cx));
        }));
        if listed {
            menu = menu.item(item("None".into(), None));
        }
        menu
    })
}

#[cfg(test)]
mod tests {
    use super::{Changelist, Changelists, short};
    use crate::local::changes::{GroupedFiles, group_files};
    use git::{FileStatus, Kind};

    fn lists(all: &[(&str, &[&str])]) -> Changelists {
        let list = |(name, paths): &(&str, &[&str])| Changelist {
            name: (*name).into(),
            paths: paths.iter().map(|p| (*p).into()).collect(),
        };
        Changelists { lists: all.iter().map(list).collect() }
    }

    fn shown(l: &Changelists) -> Vec<(&str, String)> {
        l.lists.iter().map(|l| (l.name.as_str(), l.paths.join(" "))).collect()
    }

    fn owned(paths: &[&str]) -> Vec<String> {
        paths.iter().map(|p| (*p).into()).collect()
    }

    /// `S` is staged, `U` has other changes, `B` both.
    fn files(all: &[(&str, char)]) -> GroupedFiles {
        let one = Some(Kind::Modified);
        let files: Vec<_> = all
            .iter()
            .map(|(path, how)| FileStatus {
                path: (*path).into(),
                old_path: None,
                staged: one.filter(|_| *how != 'U'),
                unstaged: one.filter(|_| *how != 'S'),
                conflicted: false,
            })
            .collect();
        group_files(&files)
    }

    #[test]
    fn names_are_there_once() {
        let mut l = Changelists::default();
        l.add(" Fix ").unwrap();
        l.add("Docs").unwrap();
        for bad in ["", "  ", "fix", "DOCS "] {
            assert!(l.add(bad).is_err(), "{bad}");
        }
        assert!(l.rename("Fix", "docs").is_err());
        l.rename("Fix", "fix").unwrap();
        assert!(l.rename("Fix", "x").is_err());
        assert_eq!(shown(&l), [("fix", String::new()), ("Docs", String::new())]);
    }

    #[test]
    fn a_file_is_in_one_list() {
        let mut l = lists(&[("a", &["1", "2"]), ("b", &[])]);
        l.move_paths(&owned(&["2", "3"]), Some("b"));
        l.move_paths(&owned(&["3"]), Some("b"));
        assert_eq!(shown(&l), [("a", "1".into()), ("b", "2 3".into())]);
        l.move_paths(&owned(&["1"]), Some("gone"));
        assert_eq!(l.list_of("1"), Some("a"));
        l.move_paths(&owned(&["1"]), None);
        assert_eq!(l.list_of("1"), None);
        l.remove("b");
        assert_eq!(l.list_of("2"), None);
    }

    #[test]
    fn a_committed_list_goes_and_names_the_next() {
        let mut l = lists(&[("a", &["1"]), ("b", &["2", "3"]), ("c", &["4"])]);
        // Only one file is done, and the next list has no changes.
        assert_eq!(l.after_commit("b", &owned(&["1", "3"])), Some("a".into()));
        assert_eq!(shown(&l), [("a", "1".into()), ("b", "3".into()), ("c", "4".into())]);
        assert_eq!(l.after_commit("b", &owned(&["1", "4"])), Some("c".into()));
        assert_eq!(shown(&l), [("a", "1".into()), ("c", "4".into())]);
        assert_eq!(l.after_commit("a", &[]), None);
        assert_eq!(shown(&l), [("c", "4".into())]);
    }

    #[test]
    fn a_commit_takes_what_is_shown() {
        let all = files(&[("1", 'S'), ("2", 'U'), ("3", 'B'), ("4", 'S'), ("5", 'U')]);
        let l = lists(&[("a", &["2", "3"]), ("empty", &["9"])]);
        let g = l.sort_out(all.clone());
        assert_eq!(g.commit_paths(Some("a"), false), Ok(Some(owned(&["2", "3"]))));
        assert!(g.commit_paths(Some("empty"), false).is_err());
        // "3" is staged too, but it's shown in the list.
        assert_eq!(g.commit_paths(None, false), Ok(Some(owned(&["1", "4"]))));
        // Nothing staged is in a list, so it's an ordinary commit.
        assert_eq!(lists(&[("a", &["2"])]).sort_out(all.clone()).commit_paths(None, false), Ok(None));
        assert_eq!(Changelists::default().sort_out(all).commit_paths(None, false), Ok(None));

        let g = l.sort_out(files(&[("3", 'S'), ("5", 'U')]));
        assert!(g.commit_paths(None, false).is_err());
        assert!(g.commit_paths(None, true).unwrap_err().contains("in changelists"));
        assert_eq!(files(&[("5", 'U')]).commit_paths(None, true), Ok(None));
    }

    #[test]
    fn long_names_are_cut_for_the_button() {
        assert_eq!(short("Fix"), "Fix");
        assert_eq!(short(&"ä".repeat(30)).chars().count(), 24);
    }
}
