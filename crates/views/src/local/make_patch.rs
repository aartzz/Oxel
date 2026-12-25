//! Making patches from commits or uncommitted changes: copy to clipboard or save to disk.

use std::path::PathBuf;

use git::{Commit, GitError};
use gpui_kit::{prelude::*, *};
use ui::{Button, ButtonVariants, Disableable, DropdownMenu, Octicon, PopupMenu, WindowExt, menu_item};

use super::LocalPage;

const NON_UTF8_ERROR: &str = "This patch is not valid UTF-8 and cannot be copied. Save it to a file instead.";

fn default_save_dir() -> PathBuf {
    std::env::home_dir().unwrap_or_default().join("Downloads")
}

/// Turns a commit subject into a safe `.patch` filename.
fn patch_filename(subject: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = false;
    for ch in subject.trim().chars() {
        if ch.is_alphanumeric() || ch == '_' {
            slug.push(ch);
            last_dash = false;
        } else if !last_dash && !slug.is_empty() {
            slug.push('-');
            last_dash = true;
        }
        if slug.chars().count() >= 52 {
            break;
        }
    }
    let slug = slug.trim_matches(['-', '.']);
    let stem = if slug.is_empty() { "commit" } else { slug };
    format!("{stem}.patch")
}

fn patch_count_notice(verb: &str, count: usize) -> String {
    if count == 1 { format!("{verb} 1 patch.") } else { format!("{verb} {count} patches.") }
}

impl LocalPage {
    /// Adds patch export entries to a commit's menu. Merge commits are omitted.
    pub(super) fn commit_patch_items(menu: PopupMenu, view: &WeakEntity<Self>, commit: &Commit) -> PopupMenu {
        if commit.parents.len() > 1 {
            return menu;
        }
        let oid = commit.oid.clone();
        let subject = commit.subject.clone();

        let (oid_cp, v_cp) = (oid.clone(), view.clone());
        let (oid_sv, subj_sv, v_sv) = (oid.clone(), subject, view.clone());
        let (oid_cup, v_cup) = (oid.clone(), view.clone());
        let (oid_sup, v_sup) = (oid, view.clone());

        menu.item(menu_item("Copy as patch", Octicon::Copy).on_click(move |_, window, cx| {
            let oid = oid_cp.clone();
            let _ = v_cp.update(cx, |this, cx| this.copy_commit_patch(oid, window, cx));
        }))
        .item(menu_item("Save as patch…", Octicon::Download).on_click(move |_, window, cx| {
            let (oid, subject) = (oid_sv.clone(), subj_sv.clone());
            let _ = v_sv.update(cx, |this, cx| this.save_commit_patch(oid, subject, window, cx));
        }))
        .item(menu_item("Copy patches from here up", Octicon::Copy).on_click(move |_, window, cx| {
            let oid = oid_cup.clone();
            let _ = v_cup.update(cx, |this, cx| this.copy_patches_up_from(oid, window, cx));
        }))
        .item(menu_item("Save patches from here up…", Octicon::Download).on_click(move |_, window, cx| {
            let oid = oid_sup.clone();
            let _ = v_sup.update(cx, |this, cx| this.save_patches_up_from(oid, window, cx));
        }))
    }

    /// Menu in the Changes tab for finding a fixup target, making a patch, or applying one.
    pub(super) fn changes_patch_menu(&self, has_changes: bool, cx: &Context<Self>) -> impl IntoElement {
        let view = cx.weak_entity();
        let show_find =
            super::fixup::can_find_target(super::fixup::has_staged(self.status.as_ref()), self.operation.is_some());
        Button::new("changes-patch-menu")
            .xsmall()
            .ghost()
            .icon(Octicon::KebabHorizontal)
            .accessibility_label("More for changes")
            .disabled(self.busy.is_some())
            .dropdown_menu(move |menu, _, _| {
                let menu = if show_find {
                    let v_find = view.clone();
                    menu.item(menu_item("Find the right commit…", Octicon::Search).on_click(move |_, window, cx| {
                        let _ = v_find.update(cx, |this, cx| this.find_fixup_target(window, cx));
                    }))
                    .separator()
                } else {
                    menu
                };
                let v_copy = view.clone();
                let v_save = view.clone();
                let v_apply = view.clone();
                menu.item(menu_item("Copy changes as patch", Octicon::Copy).disabled(!has_changes).on_click(
                    move |_, window, cx| {
                        let _ = v_copy.update(cx, |this, cx| this.copy_changes_patch(window, cx));
                    },
                ))
                .item(menu_item("Save changes as patch…", Octicon::Download).disabled(!has_changes).on_click(
                    move |_, window, cx| {
                        let _ = v_save.update(cx, |this, cx| this.save_changes_patch(window, cx));
                    },
                ))
                .separator()
                .item(menu_item("Apply a patch…", Octicon::FileDiff).on_click(
                    move |_, window, cx| {
                        let _ = v_apply.update(cx, |this, cx| this.open_apply_patch(window, cx));
                    },
                ))
            })
    }

    fn copy_commit_patch(&mut self, oid: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else { return };
        let work = cx.background_spawn(async move { repo.patch_of_commits(&[oid.as_str()]) });
        cx.spawn_in(window, async move |this, cx| {
            let res = work.await;
            let _ = this.update_in(cx, |this, window, cx| match res {
                Ok(bytes) => this.copy_patch_bytes(bytes, "Copied patch.".into(), window, cx),
                Err(err) => this.set_git_error(err, cx),
            });
        })
        .detach();
    }

    fn save_commit_patch(&mut self, oid: String, subject: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else { return };
        let suggested = patch_filename(&subject);
        let chosen = cx.prompt_for_new_path(&default_save_dir(), Some(&suggested));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(dest))) = chosen.await else { return };
            let work = cx.background_executor().spawn(async move {
                let bytes = repo.patch_of_commits(&[oid.as_str()])?;
                std::fs::write(&dest, bytes).map_err(GitError::Io)?;
                Ok::<_, GitError>(())
            });
            let res = work.await;
            let _ = this.update_in(cx, |this, window, cx| match res {
                Ok(()) => window.push_notification(ui::Notification::success("Saved patch."), cx),
                Err(err) => this.set_git_error(err, cx),
            });
        })
        .detach();
    }

    fn copy_patches_up_from(&mut self, oid: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else { return };
        let work = cx.background_spawn(async move {
            let commits = repo.commits_up_from(&oid)?;
            let refs: Vec<&str> = commits.iter().map(String::as_str).collect();
            let bytes = repo.patch_of_commits(&refs)?;
            Ok::<_, GitError>((bytes, commits.len()))
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = work.await;
            let _ = this.update_in(cx, |this, window, cx| match res {
                Ok((bytes, count)) => this.copy_patch_bytes(bytes, patch_count_notice("Copied", count), window, cx),
                Err(err) => this.set_git_error(err, cx),
            });
        })
        .detach();
    }

    fn save_patches_up_from(&mut self, oid: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else { return };
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose folder for patches".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else { return };
            let Some(folder) = paths.into_iter().next() else { return };
            let work = cx.background_executor().spawn(async move {
                let commits = repo.commits_up_from(&oid)?;
                let refs: Vec<&str> = commits.iter().map(String::as_str).collect();
                let saved = repo.save_patches(&refs, &folder)?;
                Ok::<_, GitError>(saved.len())
            });
            let res = work.await;
            let _ = this.update_in(cx, |this, window, cx| match res {
                Ok(count) => {
                    window.push_notification(ui::Notification::success(patch_count_notice("Saved", count)), cx);
                }
                Err(err) => this.set_git_error(err, cx),
            });
        })
        .detach();
    }

    fn copy_changes_patch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else { return };
        let work = cx.background_spawn(async move { repo.patch_of_changes(false) });
        cx.spawn_in(window, async move |this, cx| {
            let res = work.await;
            let _ = this.update_in(cx, |this, window, cx| match res {
                Ok(bytes) => this.copy_patch_bytes(bytes, "Copied changes as patch.".into(), window, cx),
                Err(err) => this.set_git_error(err, cx),
            });
        })
        .detach();
    }

    fn save_changes_patch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else { return };
        let chosen = cx.prompt_for_new_path(&default_save_dir(), Some("changes.patch"));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(dest))) = chosen.await else { return };
            let work = cx.background_executor().spawn(async move {
                let bytes = repo.patch_of_changes(false)?;
                std::fs::write(&dest, bytes).map_err(GitError::Io)?;
                Ok::<_, GitError>(())
            });
            let res = work.await;
            let _ = this.update_in(cx, |this, window, cx| match res {
                Ok(()) => window.push_notification(ui::Notification::success("Saved changes as patch."), cx),
                Err(err) => this.set_git_error(err, cx),
            });
        })
        .detach();
    }

    fn copy_patch_bytes(&mut self, bytes: Vec<u8>, notice: String, window: &mut Window, cx: &mut Context<Self>) {
        match String::from_utf8(bytes) {
            Ok(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                window.push_notification(ui::Notification::success(notice), cx);
            }
            Err(_) => {
                self.set_plain_error(NON_UTF8_ERROR.into(), cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn suggested_filename_sanitizes_subject_and_falls_back() {
        assert_eq!(patch_filename("Fix login: handle / and spaces!"), "Fix-login-handle-and-spaces.patch");
        assert_eq!(patch_filename("Add Grüße für äöü"), "Add-Grüße-für-äöü.patch");
        assert_eq!(patch_filename("   ///   "), "commit.patch");
        assert_eq!(patch_filename(""), "commit.patch");
        let long = "a".repeat(80);
        assert_eq!(patch_filename(&long), format!("{}.patch", "a".repeat(52)));
    }
}
