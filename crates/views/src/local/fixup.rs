//! Adding staged changes to an earlier commit, and finding which commit they belong to.

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use git::{FixupTarget, GitError, Repo, Status, UndoEntry};
use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Button, ButtonVariant, WindowExt, color};

use super::{
    BusyOp, LocalPage, LocalTab,
    remotes::{counted, listed},
};
use crate::bits::{hstack, one_line, tag, vstack};

const NO_TARGET_NOTICE: &str = "No commit on this branch fits. The lines are new, or older than the last merge.";
const SEVERAL_TARGETS_NOTE: &str =
    "The changes fit several commits. To split them, stage the files of one commit at a time.";
const MAX_TARGETS: usize = 10;
const SUBJECT_LIMIT: usize = 72;

pub(super) fn has_staged(status: Option<&Status>) -> bool {
    status.is_some_and(|s| s.files.iter().any(|f| f.staged.is_some()))
}

pub(super) fn can_add_to_commit(has_staged: bool, in_operation: bool, parent_count: usize) -> bool {
    has_staged && !in_operation && parent_count <= 1
}

pub(super) fn can_find_target(has_staged: bool, in_operation: bool) -> bool {
    has_staged && !in_operation
}

pub(super) fn undo_banner_text(entry: &UndoEntry) -> String {
    let also = if entry.also.is_empty() {
        String::new()
    } else {
        format!(", and {} moved along", counted(entry.also.len(), "branch", "branches"))
    };
    format!("Added the staged changes to an earlier commit on {}{also}. Undo keeps them staged.", entry.branch)
}

pub(super) fn show_undo_push(what: &str, next: bool, has_upstream: bool, ahead: usize) -> bool {
    if !next {
        return false;
    }
    if what == "fixup" { !has_upstream } else { !(has_upstream && ahead == 0) }
}

pub(super) fn show_undo_pull(what: &str, next: bool) -> bool {
    next && what != "fixup"
}

fn should_open_changes_on_error(op_started: bool, err: &GitError) -> bool {
    op_started || matches!(err, GitError::Conflict(_))
}

fn short_oid(oid: &str) -> &str {
    oid.char_indices().nth(7).map_or(oid, |(i, _)| &oid[..i])
}

fn cut_subject(subject: &str, max_chars: usize) -> String {
    let clean = one_line(subject);
    let mut chars = clean.chars();
    let kept: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() { format!("{}…", kept.trim_end()) } else { kept }
}

fn confirm_title(oid: &str) -> String {
    format!("Add the staged changes to {}?", short_oid(oid))
}

fn confirm_description(subject: &str, pushed: Option<&str>) -> String {
    let subject = one_line(subject);
    let mut text = if subject.is_empty() {
        "This commit and the ones after it are rewritten. Undo brings back how it was.".to_owned()
    } else if subject.ends_with('.') {
        format!("{subject} This commit and the ones after it are rewritten. Undo brings back how it was.")
    } else {
        format!("{subject}. This commit and the ones after it are rewritten. Undo brings back how it was.")
    };
    if let Some(remote) = pushed {
        text.push_str(&format!(
            "\n\nIt is on {remote} already. Pushing needs a force push then, and others who have it get both versions."
        ));
    }
    text
}

fn confirm_ok_text(pushed: bool) -> &'static str {
    if pushed { "Rewrite anyway" } else { "Add to that commit" }
}

fn target_places(places: usize, files: &[String]) -> String {
    let count = counted(places, "place", "places");
    if files.is_empty() { count } else { format!("{count} in {}", listed(files, 3)) }
}

fn pushed_label(remote: &str) -> String {
    format!("on {remote}")
}

impl LocalPage {
    /// Checks whether the commit is already pushed, then asks before adding staged changes to it.
    pub(super) fn ask_add_to_commit(
        &mut self,
        oid: String,
        subject: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let look_oid = oid.clone();
        self.look_first(
            BusyOp::Rebase,
            move |repo| repo.pushed_to(&look_oid),
            move |pushed, window, cx| {
                Self::confirm_add_to_commit(oid, subject, pushed, window, cx);
            },
            window,
            cx,
        );
    }

    /// Finds earlier commits that the staged changes belong to and lets the user pick one.
    pub(super) fn find_fixup_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.look_first(
            BusyOp::Rebase,
            Repo::fixup_targets,
            |targets, window, cx| {
                if targets.is_empty() {
                    window.push_notification(ui::Notification::info(NO_TARGET_NOTICE), cx);
                } else {
                    Self::open_fixup_picker(targets, window, cx);
                }
            },
            window,
            cx,
        );
    }

    fn open_fixup_picker(targets: Vec<FixupTarget>, window: &mut Window, cx: &mut Context<Self>) {
        let page = cx.weak_entity();
        let several = targets.len() > 1;
        let shown: Vec<FixupTarget> = targets.into_iter().take(MAX_TARGETS).collect();
        window.open_dialog(cx, move |dialog, _, cx| {
            let p = cx.palette();
            let code_font = cx.look().code_font.clone();
            let mut rows = vstack(4.).id("fixup-targets").max_h(px(360.)).overflow_y_scroll();
            for (i, target) in shown.iter().enumerate() {
                let short = short_oid(&target.oid).to_owned();
                let subject = cut_subject(&target.subject, SUBJECT_LIMIT);
                let places = target_places(target.places, &target.files);
                let pushed = target.pushed.clone();
                let aria = format!("{short} {subject}");
                let (page, oid, full_subject, pushed_click) =
                    (page.clone(), target.oid.clone(), target.subject.clone(), pushed.clone());
                let head = hstack(8.)
                    .w_full()
                    .child(
                        div()
                            .flex_none()
                            .font_family(code_font.clone())
                            .text_size(px(12.))
                            .text_color(color(p.fg_muted))
                            .child(short),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(subject))
                    .children(
                        pushed.map(|remote| tag(pushed_label(&remote), p.fg_attention, p.border_attention_muted)),
                    );
                rows = rows.child(
                    vstack(2.)
                        .id(("fixup-target", i))
                        .role(Role::Button)
                        .aria_label(aria)
                        .w_full()
                        .px(px(10.))
                        .py(px(8.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(color(p.border_default))
                        .cursor_pointer()
                        .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                        .on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            let (page, oid, subject, pushed) =
                                (page.clone(), oid.clone(), full_subject.clone(), pushed_click.clone());
                            window.defer(cx, move |window, cx| {
                                let _ = page.update(cx, |_, cx| {
                                    Self::confirm_add_to_commit(oid, subject, pushed, window, cx);
                                });
                            });
                        })
                        .child(head)
                        .child(
                            div().w_full().truncate().text_size(px(12.)).text_color(color(p.fg_muted)).child(places),
                        ),
                );
            }
            let buttons = hstack(8.)
                .justify_end()
                .child(Button::new("cancel").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)));
            dialog.title("Where do the staged changes belong?").w(px(560.)).child(
                vstack(12.)
                    .py(px(8.))
                    .when(several, |d| d.child(div().text_color(color(p.fg_muted)).child(SEVERAL_TARGETS_NOTE)))
                    .child(rows)
                    .child(buttons),
            )
        });
    }

    fn confirm_add_to_commit(
        oid: String,
        subject: String,
        pushed: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.weak_entity();
        let title = confirm_title(&oid);
        let description = confirm_description(&subject, pushed.as_deref());
        let ok = confirm_ok_text(pushed.is_some());
        let danger = pushed.is_some();
        let once = Rc::new(RefCell::new(Some(oid)));
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (view, once) = (view.clone(), once.clone());
            let dialog = dialog.title(title.clone()).description(description.clone()).show_cancel(true).ok_text(ok);
            let dialog = if danger { dialog.ok_variant(ButtonVariant::Danger) } else { dialog };
            dialog.on_ok(move |_, _, cx| {
                if let Some(oid) = once.borrow_mut().take() {
                    let _ = view.update(cx, |this, cx| this.run_add_to_commit(oid, cx));
                }
                true
            })
        });
    }

    fn run_add_to_commit(&mut self, oid: String, cx: &mut Context<Self>) {
        let started_op = Arc::new(AtomicBool::new(false));
        let started_flag = started_op.clone();
        self.run_mutation_then(
            BusyOp::Rebase,
            true,
            move |repo| {
                let res = repo.add_to_commit(&oid);
                if res.is_err() && repo.operation().ok().flatten().is_some() {
                    started_flag.store(true, Ordering::Relaxed);
                }
                res
            },
            move |this, res, _cx| {
                if let Err(err) = res
                    && should_open_changes_on_error(started_op.load(Ordering::Relaxed), err)
                {
                    this.tab = LocalTab::Changes;
                    this.branch_picker_open = false;
                }
                false
            },
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use git::{FileStatus, Head, Kind, Moved};

    use super::*;

    fn status_with(staged: Option<Kind>) -> Status {
        Status {
            head: Head {
                branch: Some("main".into()),
                oid: Some("1a2b3c4".into()),
                upstream: None,
                ahead: 0,
                behind: 0,
            },
            files: vec![FileStatus {
                path: "a.txt".into(),
                old_path: None,
                staged,
                unstaged: Some(Kind::Modified),
                conflicted: false,
            }],
        }
    }

    #[test]
    fn detects_staged_changes_in_status() {
        assert!(!has_staged(None));
        assert!(!has_staged(Some(&status_with(None))));
        assert!(has_staged(Some(&status_with(Some(Kind::Modified)))));
    }

    #[test]
    fn allows_add_to_commit_only_when_staged_idle_and_not_merge() {
        assert!(can_add_to_commit(true, false, 0));
        assert!(can_add_to_commit(true, false, 1));
        assert!(!can_add_to_commit(false, false, 1));
        assert!(!can_add_to_commit(true, true, 1));
        assert!(!can_add_to_commit(true, false, 2));
    }

    #[test]
    fn allows_find_target_only_when_staged_and_idle() {
        assert!(can_find_target(true, false));
        assert!(!can_find_target(false, false));
        assert!(!can_find_target(true, true));
    }

    #[test]
    fn formats_confirmation_title_description_and_button() {
        assert_eq!(confirm_title("1a2b3c4567890abcdef"), "Add the staged changes to 1a2b3c4?");
        assert_eq!(confirm_title("abc"), "Add the staged changes to abc?");

        assert_eq!(
            confirm_description("Fix parser", None),
            "Fix parser. This commit and the ones after it are rewritten. Undo brings back how it was."
        );
        assert_eq!(
            confirm_description("Fix parser.", None),
            "Fix parser. This commit and the ones after it are rewritten. Undo brings back how it was."
        );
        assert_eq!(
            confirm_description("  ", None),
            "This commit and the ones after it are rewritten. Undo brings back how it was."
        );
        assert_eq!(
            confirm_description("Fix parser", Some("origin/main")),
            "Fix parser. This commit and the ones after it are rewritten. Undo brings back how it was.\n\nIt is on \
             origin/main already. Pushing needs a force push then, and others who have it get both versions."
        );

        assert_eq!(confirm_ok_text(false), "Add to that commit");
        assert_eq!(confirm_ok_text(true), "Rewrite anyway");
    }

    #[test]
    fn cuts_long_subjects_with_ellipsis() {
        assert_eq!(cut_subject("Short subject", 20), "Short subject");
        assert_eq!(cut_subject("Fix   spaces\ninside", 30), "Fix spaces inside");
        assert_eq!(cut_subject("One two three four", 10), "One two th…");
        assert_eq!(cut_subject("One two   three", 8), "One two…");
    }

    #[test]
    fn formats_target_places_and_pushed_label() {
        assert_eq!(target_places(1, &["a.txt".into()]), "1 place in a.txt");
        assert_eq!(target_places(3, &["a.txt".into(), "b.txt".into()]), "3 places in a.txt, b.txt");
        assert_eq!(
            target_places(5, &["a.txt".into(), "b.txt".into(), "c.txt".into(), "d.txt".into()]),
            "5 places in a.txt, b.txt, c.txt and 1 more"
        );
        assert_eq!(target_places(2, &[]), "2 places");
        assert_eq!(pushed_label("origin/main"), "on origin/main");
    }

    #[test]
    fn opens_changes_tab_after_conflict_or_started_operation() {
        assert!(should_open_changes_on_error(true, &GitError::InvalidInput("x".into())));
        assert!(should_open_changes_on_error(false, &GitError::Conflict("a.txt".into())));
        assert!(!should_open_changes_on_error(false, &GitError::InvalidInput("x".into())));
    }

    #[test]
    fn formats_fixup_undo_banner_with_and_without_moved_branches() {
        let mut entry = UndoEntry {
            what: "fixup".into(),
            branch: "main".into(),
            old_oid: "111".into(),
            new_oid: "222".into(),
            time: 0,
            also: vec![],
            with_staged: None,
        };
        assert_eq!(
            undo_banner_text(&entry),
            "Added the staged changes to an earlier commit on main. Undo keeps them staged."
        );
        entry.also.push(Moved { branch: "feat".into(), old_oid: "a".into(), new_oid: "b".into() });
        assert_eq!(
            undo_banner_text(&entry),
            "Added the staged changes to an earlier commit on main, and 1 branch moved along. Undo keeps them staged."
        );
        entry.also.push(Moved { branch: "feat-2".into(), old_oid: "c".into(), new_oid: "d".into() });
        assert_eq!(
            undo_banner_text(&entry),
            "Added the staged changes to an earlier commit on main, and 2 branches moved along. Undo keeps them staged."
        );
    }

    #[test]
    fn hides_pull_and_upstream_push_buttons_for_fixup_banner() {
        assert!(!show_undo_pull("fixup", true));
        assert!(show_undo_pull("commit", true));
        assert!(!show_undo_pull("commit", false));

        assert!(show_undo_push("fixup", true, false, 0));
        assert!(!show_undo_push("fixup", true, true, 0));
        assert!(!show_undo_push("fixup", true, true, 2));
        assert!(!show_undo_push("fixup", false, false, 0));

        assert!(show_undo_push("commit", true, true, 1));
        assert!(!show_undo_push("commit", true, true, 0));
        assert!(show_undo_push("amend", true, false, 0));
    }
}
