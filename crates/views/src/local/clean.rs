//! Ignoring untracked files and moving picked ones to the Trash.

use super::{BusyOp, LocalPage, changelists::move_menu, remotes::counted};
use crate::{
    bits::{hstack, vstack},
    code::format_bytes,
};
use git::{Ignore, IgnoreFor, Repo, Untracked};
use gpui_kit::{prelude::*, *};
use std::{collections::HashSet, path::Path};
use ui::{
    Button, ButtonVariants, Checkbox, ContextMenuExt, Disableable, PopupMenu, WindowExt, menu_item,
    trash::move_to_trash,
};

fn choices(path: &str) -> Vec<(String, Ignore)> {
    let mut items = vec![("Ignore this file".into(), Ignore::File(path.into()))];
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    if let Some((stem, ext)) = name.rsplit_once('.')
        && !stem.is_empty()
        && !ext.is_empty()
    {
        items.push((format!("Ignore all .{ext} files"), Ignore::Ending(path.into())));
    }
    if !folder.is_empty() {
        let name = folder.rsplit('/').next().unwrap_or(folder);
        items.push((format!("Ignore the folder {name}"), Ignore::Folder(folder.into())));
    }
    items
}

fn ignores(mut menu: PopupMenu, path: &str, who: IgnoreFor, page: &WeakEntity<LocalPage>) -> PopupMenu {
    for (label, what) in choices(path) {
        let page = page.clone();
        menu = menu.item(menu_item(label, None).on_click(move |_, _, cx| {
            let what = what.clone();
            let _ = page.update(cx, |this, cx| {
                this.run_mutation(BusyOp::Clean, false, move |repo| repo.ignore(&what, who).map(drop), cx)
            });
        }));
    }
    menu
}

impl LocalPage {
    pub(super) fn ignore_menu(&self, row: Stateful<Div>, path: String, cx: &Context<Self>) -> AnyElement {
        let page = cx.weak_entity();
        row.context_menu(move |menu, window, cx| {
            let (page, path) = (page.clone(), path.clone());
            let (own_page, own_path) = (page.clone(), path.clone());
            let menu = ignores(menu, &path, IgnoreFor::Everyone, &page).submenu(
                ui::mac!("Only on this Mac"),
                window,
                cx,
                move |menu, _, _| ignores(menu, &own_path, IgnoreFor::Me, &own_page),
            );
            let menu = LocalPage::file_items(menu, &page, &path, git::Kind::Untracked, false, false);
            move_menu(menu, page, path, window, cx)
        })
        .into_any_element()
    }

    pub(super) fn ask_clean(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.look_first(
            BusyOp::Clean,
            Repo::untracked,
            |files, window, cx| {
                let page = cx.weak_entity();
                let picked = first_ticks(&files);
                let form = cx.new(|_| Clean { files, picked, page, busy: false, failed: vec![] });
                window.open_dialog(cx, move |dialog, _, _| {
                    dialog.title("Clean untracked files").w(px(560.)).child(form.clone())
                });
            },
            window,
            cx,
        );
    }
}

fn first_ticks(files: &[Untracked]) -> Vec<bool> {
    files.iter().map(|f| !f.is_repository()).collect()
}

struct Clean {
    files: Vec<Untracked>,
    picked: Vec<bool>,
    page: WeakEntity<LocalPage>,
    busy: bool,
    failed: Vec<String>,
}

impl Clean {
    fn go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let paths: Vec<_> =
            self.files.iter().zip(&self.picked).filter(|(_, on)| **on).map(|(f, _)| f.path.clone()).collect();
        let Some(page) = self.page.upgrade() else { return };
        let Some(repo) = page.read(cx).repo.clone().filter(|_| page.read(cx).busy.is_none()) else {
            self.failed = vec!["Git is busy. Try again.".into()];
            cx.notify();
            return;
        };
        page.update(cx, |page, cx| {
            page.busy = Some(BusyOp::Clean);
            cx.notify()
        });
        self.busy = true;
        cx.notify();
        let work = cx.background_spawn(async move { (repo.clean(&paths, &move_to_trash), paths) });
        cx.spawn_in(window, async move |form, cx| {
            let (result, paths) = work.await;
            page.update(cx, |page, cx| {
                page.busy = None;
                page.refresh(cx);
                cx.notify()
            });
            let _ = form.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(done) if done.failed.is_empty() => window.close_dialog(cx),
                    Ok(done) => {
                        this.failed = done.failed.iter().map(|(path, why)| format!("{path}: {why}")).collect();
                        let paths: HashSet<_> = paths.into_iter().collect();
                        // A whole folder can have gone to the Trash in one move.
                        let failed: HashSet<_> = done.failed.iter().map(|(p, _)| Path::new(p)).collect();
                        this.files.retain(|f| {
                            !paths.contains(&f.path) || Path::new(&f.path).ancestors().any(|p| failed.contains(p))
                        });
                        this.picked = this.files.iter().map(|f| paths.contains(&f.path)).collect();
                    }
                    Err(e) => this.failed = vec![e.to_string()],
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for Clean {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut rows = vstack(6.).id("untracked").max_h(px(300.)).overflow_y_scroll();
        let (mut n, mut size) = (0, 0);
        for (i, f) in self.files.iter().enumerate() {
            if self.picked[i] {
                n += 1;
                size += f.size;
            }
            let label = if f.is_repository() { format!("{} (repository)", f.path) } else { f.path.clone() };
            let tick = Checkbox::new(("file", i)).label(label).checked(self.picked[i]).disabled(self.busy).on_change(
                cx.listener(move |this, on: &bool, _, cx| {
                    this.picked[i] = *on;
                    cx.notify()
                }),
            );
            rows = rows.child(hstack(8.).child(div().flex_1().min_w_0().child(tick)).child(format_bytes(f.size)));
        }
        let pick = |label: &'static str, on| {
            Button::new(label).small().label(label).disabled(self.busy).on_click(cx.listener(move |this, _, _, cx| {
                this.picked.fill(on);
                cx.notify()
            }))
        };
        vstack(12.)
            .child(
                hstack(8.)
                    .child(pick("All", true))
                    .child(pick("None", false))
                    .child(format!("Total: {}", format_bytes(size))),
            )
            .child(rows)
            .child(vstack(4.).id("failed").max_h(px(120.)).overflow_y_scroll().children(self.failed.clone()))
            .child(
                hstack(8.)
                    .justify_end()
                    .child(
                        Button::new("cancel")
                            .label("Cancel")
                            .disabled(self.busy)
                            .on_click(|_, w, cx| w.close_dialog(cx)),
                    )
                    .child(
                        Button::new("trash")
                            .danger()
                            .label(ui::words::here(format!("Move {} to the Trash", counted(n, "file", "files"))))
                            .disabled(self.busy || n == 0)
                            .on_click(cx.listener(|this, _, w, cx| this.go(w, cx))),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn only_real_endings_and_parent_folders_are_offered() {
        for path in ["README", ".env", "nothing."] {
            assert_eq!(choices(path).len(), 1);
        }
        assert_eq!(
            choices("a/b/file.rs"),
            vec![
                ("Ignore this file".into(), Ignore::File("a/b/file.rs".into())),
                ("Ignore all .rs files".into(), Ignore::Ending("a/b/file.rs".into())),
                ("Ignore the folder b".into(), Ignore::Folder("a/b".into()))
            ]
        );
    }

    #[test]
    fn repositories_start_unticked() {
        let files = ["new", "nested/", "dir/file"].map(|path| Untracked { path: path.into(), size: 0 });
        assert_eq!(first_ticks(&files), [true, false, true]);
    }
}
