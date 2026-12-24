//! Which files show: by name, by type, by who owns them.

use std::{collections::BTreeSet, rc::Rc};

use gpui_kit::{prelude::*, *};
use ui::{Button, DropdownMenu, PopupMenuItem};

use super::File;
use crate::thread::ThreadPage;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Filter {
    /// Part of the path, in lower case.
    pub name: String,
    /// Types that don't show.
    pub without: BTreeSet<String>,
    /// Only files the user owns.
    pub mine: bool,
    pub hide_viewed: bool,
    pub hide_removed: bool,
}

/// ".rs", or the whole name of a file without a dot in it.
pub(super) fn kind(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rfind('.').filter(|at| *at > 0).map_or(name, |at| &name[at..])
}

impl Filter {
    pub fn passes(&self, file: &File, viewed: bool) -> bool {
        let path = &file.info.filename;
        (self.name.is_empty() || path.to_lowercase().contains(&self.name))
            && !(self.hide_viewed && viewed)
            && !(self.hide_removed && file.info.status == "removed")
            && !(self.mine && !file.mine)
            && (self.without.is_empty() || !self.without.contains(kind(path)))
    }

    /// Whether the menu says something. The name has its own field.
    fn is_set(&self) -> bool {
        *self != Self { name: self.name.clone(), ..Default::default() }
    }
}

impl ThreadPage {
    pub(super) fn change_filter(&mut self, change: impl FnOnce(&mut Filter), cx: &mut Context<Self>) {
        if let Some(state) = &mut self.files {
            change(&mut state.filter);
            self.arrange_files(cx);
        }
    }

    pub(super) fn filter_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let state = self.files.as_ref().expect("drawing files");
        let (filter, kinds) = (state.filter.clone(), state.kinds.clone());
        let mine = state.has_owners;
        let view = cx.entity().downgrade();
        let label = if filter.is_set() { "Filter: on" } else { "Filter" };
        Button::new("filter-menu").small().label(label).dropdown_caret(true).dropdown_menu(move |mut menu, _, _| {
            let item = |label: SharedString, checked: bool, change: Rc<dyn Fn(&mut Filter)>| {
                let view = view.clone();
                PopupMenuItem::new(label).checked(checked).on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.change_filter(&*change, cx));
                })
            };
            menu = menu.scrollable(true).max_h(px(480.));
            menu = menu
                .item(item("Hide viewed files".into(), filter.hide_viewed, Rc::new(|f| f.hide_viewed ^= true)))
                .item(item("Hide deleted files".into(), filter.hide_removed, Rc::new(|f| f.hide_removed ^= true)))
                .item(
                    item("Only files I own".into(), filter.mine, Rc::new(|f| f.mine ^= true))
                        .disabled(!mine && !filter.mine),
                );
            if kinds.len() > 1 {
                menu = menu.separator().label("Types");
                for (kind, count) in kinds.iter() {
                    let (name, label) = (kind.clone(), format!("{kind}  ({count})"));
                    let toggle = move |f: &mut Filter| {
                        if !f.without.remove(&name) {
                            f.without.insert(name.clone());
                        }
                    };
                    menu = menu.item(item(label.into(), !filter.without.contains(kind), Rc::new(toggle)));
                }
            }
            if filter.is_set() {
                let clear = |f: &mut Filter| *f = Filter { name: std::mem::take(&mut f.name), ..Default::default() };
                menu = menu.separator().item(item("Show all files".into(), false, Rc::new(clear)));
            }
            menu
        })
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn types_come_from_the_name() {
        for (path, expected) in [
            ("src/main.rs", ".rs"),
            ("web/schema.gen.ts", ".ts"),
            ("Makefile", "Makefile"),
            (".gitignore", ".gitignore"),
            ("a.b/LICENSE", "LICENSE"),
        ] {
            assert_eq!(kind(path), expected);
        }
    }

    #[test]
    fn every_part_of_the_filter_has_to_agree() {
        let mut file = super::super::tests::file("src/Main.rs");
        let passes = |filter: Filter, file: &File, viewed: bool| filter.passes(file, viewed);
        assert!(passes(Filter { name: "main".into(), ..Default::default() }, &file, true));
        assert!(!passes(Filter { name: "other".into(), ..Default::default() }, &file, false));
        assert!(!passes(Filter { hide_viewed: true, ..Default::default() }, &file, true));
        assert!(!passes(Filter { without: [".rs".to_string()].into(), ..Default::default() }, &file, false));
        let mine = Filter { mine: true, ..Default::default() };
        assert!(!passes(mine.clone(), &file, false));
        file.mine = true;
        assert!(passes(mine, &file, false));
        file.info.status = "removed".into();
        assert!(!passes(Filter { hide_removed: true, ..Default::default() }, &file, false));
    }
}
