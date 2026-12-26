//! Making a repository, hiding a clone and moving one to the Trash.

use super::{
    ClonesPage,
    remotes::{counted, listed},
    util::display_path,
};
use crate::{
    CloneGone, ClonesChanged, Route,
    bits::{hstack, vstack},
    hub,
    releases::{Field, ask_for},
};
use git::{OnlyHere, Repo};
use gpui_kit::{prelude::*, *};
use std::path::{Path, PathBuf};
use ui::{Button, ButtonVariants, Disableable, DropdownMenu, Octicon, WindowExt, menu_item, trash::move_to_trash};

/// `whose` stands above the list.
pub(super) fn losses(seen: &OnlyHere, whose: &str) -> String {
    if !seen.worktrees.is_empty() {
        let folders = seen.worktrees.iter().map(|p| display_path(p)).collect::<Vec<_>>();
        return format!("These worktrees need this folder:\n{}", folders.join("\n"));
    }
    let mut lines = vec![];
    for (branch, n) in &seen.branches {
        let name = if branch.is_empty() { "commits on no branch" } else { branch };
        lines.push(format!("{name}: {}", counted(*n, "commit", "commits")));
    }
    if !seen.tags.is_empty() {
        lines.push(format!("Tags: {}", seen.tags.join(", ")));
    }
    if seen.stashes > 0 {
        lines.push(counted(seen.stashes, "stash", "stashes"));
    }
    if !seen.files.is_empty() {
        lines.push(format!("Changed files: {}", listed(&seen.files, 8)));
    }
    if !seen.ignored.is_empty() {
        lines.push(format!("Ignored files: {}", seen.ignored.join(", ")));
    }
    if lines.is_empty() {
        lines.push("Nothing was found only here.".into());
    } else {
        lines.insert(0, whose.into());
    }
    if seen.submodules {
        lines.push("Submodules aren't looked into".into());
    }
    lines.join("\n")
}

fn hide(path: &Path, hidden: bool, cx: &mut App) {
    hub(cx).clone().update(cx, |h, cx| {
        let mut paths = h.settings.git.hidden.clone();
        paths.retain(|p| Path::new(p) != path);
        if hidden {
            paths.push(path.to_string_lossy().into_owned());
        }
        h.set(&["git", "hidden"], settings::Value::from_iter(paths.iter().map(String::as_str)), cx);
    });
}

impl ClonesPage {
    pub(super) fn hidden_line(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let paths = &hub(cx).read(cx).settings.git.hidden;
        if paths.is_empty() {
            return None;
        }
        let line = hstack(8.).child(counted(paths.len(), "clone is hidden", "clones are hidden")).child(
            Button::new("hidden").small().label(if self.show_hidden { "Hide them" } else { "Show them" }).on_click(
                cx.listener(|this, _, _, cx| {
                    this.show_hidden = !this.show_hidden;
                    cx.notify()
                }),
            ),
        );
        Some(
            vstack(6.)
                .flex_1()
                .child(line)
                .when(self.show_hidden, |d| {
                    d.child(vstack(4.).id("hidden-paths").max_h(px(160.)).overflow_y_scroll().children(
                        paths.iter().enumerate().map(|(i, p)| {
                            let path = PathBuf::from(p);
                            hstack(8.).child(div().flex_1().min_w_0().truncate().child(display_path(&path))).child(
                                Button::new(("restore", i))
                                    .small()
                                    .label("Put back in the list")
                                    .on_click(move |_, _, cx| hide(&path, false, cx)),
                            )
                        }),
                    ))
                })
                .into_any_element(),
        )
    }

    pub(super) fn clone_menu(&self, i: usize, path: PathBuf, cx: &Context<Self>) -> impl IntoElement + use<> {
        let page = cx.weak_entity();
        Button::new(("clone-menu", i))
            .small()
            .ghost()
            .icon(Octicon::KebabHorizontal)
            .accessibility_label("Clone options")
            .dropdown_menu(move |menu, _, _| {
                let (remove, path, page) = (path.clone(), path.clone(), page.clone());
                menu.item(menu_item("Remove from the list", None).on_click(move |_, _, cx| hide(&remove, true, cx)))
                    .item(menu_item(ui::mac!("Move to the Trash…"), Octicon::Trash).on_click(move |_, window, cx| {
                        let _ = page.update(cx, |this, cx| this.ask_trash(path.clone(), window, cx));
                    }))
            })
    }

    fn ask_trash(&self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let work = cx.background_spawn(async move {
            let repo = Repo::open(&path)?;
            let seen = repo.only_here()?;
            Ok::<_, git::GitError>((repo, seen))
        });
        cx.spawn_in(window, async move |page, cx| {
            let result = work.await;
            let _ = page.update_in(cx, |this, window, cx| match result {
                Err(e) => this.clone_error(e, cx),
                Ok((repo, seen)) => {
                    let title = ui::words::here(format!("Move {} to the Trash?", display_path(repo.path())));
                    let form = cx.new(|_| TrashClone { repo, seen, error: None, busy: false });
                    window.open_dialog(cx, move |dialog, _, _| {
                        dialog.title(title.clone()).w(px(560.)).child(form.clone())
                    });
                }
            });
        })
        .detach();
    }

    pub(super) fn choose_repository(&self, window: &mut Window, cx: &mut Context<Self>) {
        let branch = hub(cx).read(cx).settings.git.initial_branch.clone();
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose a folder".into()),
        });
        cx.spawn_in(window, async move |page, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Some(folder) = paths.into_iter().next() else { return };
            let value = if branch.is_empty() {
                cx.background_spawn(async { Repo::usual_first_branch() }).await
            } else {
                branch
            };
            let _ = page.update_in(cx, |_, window, cx| {
                let page = cx.weak_entity();
                let branch = Field { label: "Branch", hint: "main", value };
                ask_for(
                    "Make a repository of a folder",
                    "Make repository",
                    vec![branch],
                    move |values, cx| {
                        let name = values[0].trim().to_owned();
                        if name.is_empty() {
                            return Some("Give the branch a name.");
                        }
                        let folder = folder.clone();
                        let _ = page.update(cx, |_, cx| {
                            let work = cx.background_spawn(async move { Repo::init_on(&folder, &name) });
                            cx.spawn(async move |page, cx| {
                                let result = work.await;
                                let _ = page.update(cx, |this, cx| match result {
                                    Err(e) => this.clone_error(e, cx),
                                    Ok(repo) => hub(cx).clone().update(cx, |h, cx| {
                                        h.register_clone(repo.path().into(), cx);
                                        h.open(0, Route::Local { path: repo.path().into() }, false, cx);
                                    }),
                                });
                            })
                            .detach();
                        });
                        None
                    },
                    window,
                    cx,
                );
            });
        })
        .detach();
    }
}

struct TrashClone {
    repo: Repo,
    seen: OnlyHere,
    error: Option<String>,
    busy: bool,
}

impl TrashClone {
    fn go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || !self.seen.worktrees.is_empty() {
            return;
        }
        self.busy = true;
        cx.notify();
        let (repo, seen) = (self.repo.clone(), self.seen.clone());
        let path = repo.path().to_owned();
        let work = cx.background_spawn(async move { repo.trash_clone(&seen, &move_to_trash) });
        cx.spawn_in(window, async move |form, cx| match work.await {
            Err(e) => {
                let _ = form.update(cx, |this, cx| {
                    this.busy = false;
                    this.error = Some(e.to_string());
                    cx.notify()
                });
            }
            Ok(_) => {
                let _ = cx.update(|window, cx| {
                    if form.upgrade().is_some() {
                        window.close_dialog(cx);
                    }
                    hub(cx).clone().update(cx, |h, cx| {
                        h.clones.retain(|c| c.path != path);
                        cx.emit(ClonesChanged);
                        h.refresh_clones(cx);
                        cx.emit(CloneGone(path));
                    });
                });
            }
        })
        .detach();
    }
}

impl Render for TrashClone {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        vstack(12.)
            .child(
                div().id("losses").max_h(px(320.)).overflow_y_scroll().child(losses(&self.seen, "Only in this clone:")),
            )
            .children(self.error.clone())
            .child(
                hstack(8.)
                    .justify_end()
                    .child(
                        Button::new("cancel")
                            .label("Cancel")
                            .disabled(self.busy)
                            .on_click(|_, w, cx| w.close_dialog(cx)),
                    )
                    .when(self.seen.worktrees.is_empty(), |d| {
                        d.child(
                            Button::new("trash")
                                .danger()
                                .label(ui::mac!("Move to the Trash"))
                                .disabled(self.busy)
                                .on_click(cx.listener(|this, _, w, cx| this.go(w, cx))),
                        )
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn the_question_names_every_kind_of_local_work() {
        let seen = OnlyHere {
            branches: vec![("main".into(), 1), (String::new(), 2)],
            tags: vec!["v1".into()],
            stashes: 2,
            files: (0..10).map(|i| format!("f{i}")).collect(),
            ignored: vec!["cache".into()],
            submodules: true,
            ..Default::default()
        };
        assert_eq!(
            losses(&seen, "Only in this clone:"),
            "Only in this clone:\nmain: 1 commit\ncommits on no branch: 2 commits\nTags: v1\n2 stashes\nChanged files: f0, f1, f2, f3, f4, f5, f6, f7 and 2 more\nIgnored files: cache\nSubmodules aren't looked into"
        );
    }

    #[test]
    fn worktrees_leave_only_the_reason_to_stop() {
        let seen = OnlyHere { worktrees: vec!["/code/fix".into()], stashes: 1, ..Default::default() };
        assert_eq!(losses(&seen, "Only in this clone:"), "These worktrees need this folder:\n/code/fix");
    }
}
