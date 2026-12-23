//! Branches, Tags, Worktrees (under Branches tab) and Stashes (under Stashes tab).

use std::path::PathBuf;

use git::Branch;
use github::models::PullFile;
use gpui_kit::{prelude::*, *};
use ui::{
    ActiveLook, Button, ButtonVariant, ButtonVariants, Disableable, DropdownMenu, Input, InputEvent, InputState,
    Octicon, PopupMenuItem, Sizable, Spinner, WindowExt, color, octicon,
};

use super::{
    BusyOp, LocalPage,
    history::to_pull_files,
    util::{ago_unix, display_path, expand_tilde},
};
use crate::{
    Route,
    bits::{counter, hstack, strong, tag, vstack},
    hub,
    patch::PatchList,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RefsSubTab {
    Branches,
    Tags,
    Worktrees,
}

pub(crate) struct RefsState {
    pub sub: RefsSubTab,
    pub new_branch: Entity<InputState>,
    pub renaming: Option<(String, Entity<InputState>)>,
    pub new_tag_name: Entity<InputState>,
    pub new_tag_msg: Entity<InputState>,
    pub new_wt_path: Entity<InputState>,
    pub new_wt_branch: Entity<InputState>,
    pub stash_msg: Entity<InputState>,
    /// The stash or snapshot whose changes show.
    pub selected_stash: Option<String>,
    pub stash_diff_loading: bool,
    pub stash_patch: Entity<PatchList>,
    stash_seq: u64,
}

impl RefsState {
    pub fn new(window: &mut Window, cx: &mut Context<LocalPage>) -> Self {
        let new_branch = cx.new(|cx| InputState::new(window, cx).placeholder("New branch name…"));
        cx.subscribe_in(&new_branch, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.create_new_branch_from_refs(window, cx);
            }
        })
        .detach();

        let new_tag_name = cx.new(|cx| InputState::new(window, cx).placeholder("Tag name (e.g. v1.0.0)"));
        let new_tag_msg = cx.new(|cx| InputState::new(window, cx).placeholder("Optional tag message…"));
        let new_wt_path = cx.new(|cx| InputState::new(window, cx).placeholder("Worktree folder path…"));
        let new_wt_branch = cx.new(|cx| InputState::new(window, cx).placeholder("Branch name…"));
        let stash_msg = cx.new(|cx| InputState::new(window, cx).placeholder("Stash message (optional)…"));
        cx.subscribe_in(&stash_msg, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.create_stash(window, cx);
            }
        })
        .detach();

        let stash_patch = cx.new(|_| PatchList::new(None));
        Self {
            sub: RefsSubTab::Branches,
            new_branch,
            renaming: None,
            new_tag_name,
            new_tag_msg,
            new_wt_path,
            new_wt_branch,
            stash_msg,
            selected_stash: None,
            stash_diff_loading: false,
            stash_patch,
            stash_seq: 0,
        }
    }
}

fn split_patch_to_pull_files(full_patch: &str) -> Vec<PullFile> {
    let mut chunks = Vec::new();
    let mut cur = String::new();
    for line in full_patch.split_inclusive('\n') {
        if line.starts_with("diff --git ") && !cur.is_empty() {
            chunks.push(std::mem::take(&mut cur));
        }
        cur.push_str(line);
    }
    if !cur.is_empty() {
        chunks.push(cur);
    }
    chunks
        .into_iter()
        .map(|patch| {
            let filename = patch
                .lines()
                .next()
                .and_then(|l| l.strip_prefix("diff --git "))
                .and_then(|rest| rest.rsplit_once(" b/"))
                .map(|(_, b)| b.to_owned())
                .unwrap_or_else(|| "stash".into());
            let mut additions = 0u64;
            let mut deletions = 0u64;
            for l in patch.lines() {
                if l.starts_with('+') && !l.starts_with("+++") {
                    additions += 1;
                } else if l.starts_with('-') && !l.starts_with("---") {
                    deletions += 1;
                }
            }
            PullFile {
                sha: String::new(),
                filename,
                previous_filename: None,
                status: "modified".into(),
                additions,
                deletions,
                changes: additions + deletions,
                patch: Some(patch),
                blob_url: String::new(),
            }
        })
        .collect()
}

impl LocalPage {
    fn create_new_branch_from_refs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.refs.new_branch.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        self.refs.new_branch.update(cx, |i, cx| i.set_value("", window, cx));
        self.run_mutation(BusyOp::Branch, false, move |repo| repo.create_branch(&name, None, true), cx);
    }

    fn start_rename_branch(&mut self, old: String, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(old.clone()));
        input.update(cx, |i, cx| i.focus(window, cx));
        cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.submit_rename_branch(window, cx);
            }
        })
        .detach();
        self.refs.renaming = Some((old, input));
        cx.notify();
    }

    fn submit_rename_branch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((old, input)) = self.refs.renaming.take() else { return };
        let new_name = input.read(cx).value().trim().to_string();
        self.focus.clone().focus(window, cx);
        if new_name.is_empty() || new_name == old {
            cx.notify();
            return;
        }
        self.run_mutation(BusyOp::Branch, false, move |repo| repo.rename_branch(&old, &new_name), cx);
    }

    fn confirm_delete_branch(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let merged = self.merged_branches.contains(&name);
        let view = cx.weak_entity();
        let title = format!("Delete branch {name}?");
        let desc = if merged {
            format!("Branch \"{name}\" is already merged into HEAD and can be safely deleted.")
        } else {
            format!(
                "Warning: \"{name}\" has commits that are NOT merged into HEAD. Deleting it will make those commits \
                 unreachable from any branch."
            )
        };
        let ok = if merged { "Delete" } else { "Delete unmerged branch" };
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            let name = name.clone();
            dialog
                .title(title.clone())
                .description(desc.clone())
                .show_cancel(true)
                .ok_text(ok)
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let name = name.clone();
                    let _ = view.update(cx, |this, cx| {
                        this.run_mutation(BusyOp::Branch, false, move |repo| repo.delete_branch(&name, !merged), cx);
                    });
                    true
                })
        });
    }

    fn create_tag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.refs.new_tag_name.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        let msg = self.refs.new_tag_msg.read(cx).value().trim().to_string();
        let msg_opt = (!msg.is_empty()).then_some(msg);
        self.refs.new_tag_name.update(cx, |i, cx| i.set_value("", window, cx));
        self.refs.new_tag_msg.update(cx, |i, cx| i.set_value("", window, cx));
        self.run_mutation(BusyOp::Tag, false, move |repo| repo.create_tag(&name, "HEAD", msg_opt.as_deref()), cx);
    }

    fn confirm_delete_tag(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            let name = name.clone();
            dialog
                .title(format!("Delete tag {name}?"))
                .description("This removes the local tag reference. The underlying commit is kept.")
                .show_cancel(true)
                .ok_text("Delete tag")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let name = name.clone();
                    let _ = view.update(cx, |this, cx| {
                        this.run_mutation(BusyOp::Tag, false, move |repo| repo.delete_tag(&name), cx);
                    });
                    true
                })
        });
    }

    fn add_worktree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw_path = self.refs.new_wt_path.read(cx).value().trim().to_string();
        let branch = self.refs.new_wt_branch.read(cx).value().trim().to_string();
        if raw_path.is_empty() || branch.is_empty() {
            self.set_plain_error("Enter both a folder path and a branch name for the new worktree.".into(), cx);
            return;
        }
        let path = expand_tilde(&raw_path, std::env::home_dir().as_deref());
        self.refs.new_wt_path.update(cx, |i, cx| i.set_value("", window, cx));
        self.refs.new_wt_branch.update(cx, |i, cx| i.set_value("", window, cx));
        self.run_mutation(BusyOp::Worktree, false, move |repo| repo.add_worktree(&path, &branch), cx);
    }

    fn confirm_remove_worktree(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let shown = display_path(&path);
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            let path = path.clone();
            dialog
                .title(format!("Remove worktree {shown}?"))
                .description("This removes the linked worktree directory from disk.")
                .show_cancel(true)
                .ok_text("Remove")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let path = path.clone();
                    let _ = view.update(cx, |this, cx| {
                        this.run_mutation(BusyOp::Worktree, false, move |repo| repo.remove_worktree(&path, false), cx);
                    });
                    true
                })
        });
    }

    fn create_stash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let msg = self.refs.stash_msg.read(cx).value().trim().to_string();
        let msg_opt = (!msg.is_empty()).then_some(msg);
        self.refs.stash_msg.update(cx, |i, cx| i.set_value("", window, cx));
        self.run_mutation(BusyOp::Stash, false, move |repo| repo.stash(msg_opt.as_deref(), true), cx);
    }

    fn confirm_drop_stash(&mut self, oid: String, message: String, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            let oid = oid.clone();
            dialog
                .title("Drop this stash?")
                .description(format!(
                    "The stashed changes in \"{message}\" will be permanently dropped from the stash list."
                ))
                .show_cancel(true)
                .ok_text("Drop stash")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let oid = oid.clone();
                    let _ = view.update(cx, |this, cx| {
                        if this.refs.selected_stash.as_ref() == Some(&oid) {
                            this.refs.selected_stash = None;
                        }
                        this.run_mutation(BusyOp::Stash, false, move |repo| repo.stash_drop(&oid), cx);
                    });
                    true
                })
        });
    }

    fn confirm_restore(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            let id = id.clone();
            dialog
                .title("Restore this snapshot?")
                .description(
                    "The files go back to how they were then. How they are now is kept as another snapshot. Branches \
                     don't move.",
                )
                .show_cancel(true)
                .ok_text("Restore")
                .on_ok(move |_, _, cx| {
                    let id = id.clone();
                    let _ = view.update(cx, |this, cx| {
                        this.run_mutation(BusyOp::Stash, false, move |repo| repo.restore_snapshot(&id), cx);
                    });
                    true
                })
        });
    }

    fn load_stash_diff(&mut self, oid: String, snapshot: bool, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else { return };
        self.refs.selected_stash = Some(oid.clone());
        self.refs.stash_diff_loading = true;
        self.refs.stash_seq += 1;
        let seq = self.refs.stash_seq;

        let work = cx.background_spawn(async move {
            if snapshot {
                return Ok(to_pull_files(repo.diff_commit(&oid)?));
            }
            Ok::<_, git::GitError>(split_patch_to_pull_files(&repo.stash_diff(&oid)?))
        });
        cx.spawn(async move |this, cx| {
            let res = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.refs.stash_seq != seq {
                    return;
                }
                this.refs.stash_diff_loading = false;
                match res {
                    Ok(files) => {
                        this.refs.stash_patch.update(cx, |p, cx| p.set_files(files, cx));
                    }
                    Err(err) => this.set_git_error(err, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_branch_row(&self, ix: usize, b: &Branch, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let busy = self.busy.is_some();
        let is_remote = b.remote.is_some();
        let full_name = match &b.remote {
            Some(r) => format!("{r}/{}", b.name),
            None => b.name.clone(),
        };
        let is_renaming = !is_remote && self.refs.renaming.as_ref().is_some_and(|(old, _)| old == &b.name);
        let merged = !is_remote && self.merged_branches.contains(&b.name);
        let ab = match (b.ahead, b.behind) {
            (0, 0) => None,
            (a, 0) => Some(format!("↑{a}")),
            (0, bh) => Some(format!("↓{bh}")),
            (a, bh) => Some(format!("↑{a} ↓{bh}")),
        };

        let view = cx.weak_entity();
        let chosen = b.clone();
        let full_mg = full_name.clone();
        let full_rb = full_name.clone();
        let name_rn = b.name.clone();
        let name_del = b.name.clone();
        let is_head = b.is_head;

        let menu = Button::new(("br-menu", ix))
            .xsmall()
            .ghost()
            .icon(Octicon::KebabHorizontal)
            .accessibility_label(format!("Actions for {full_name}"))
            .disabled(busy)
            .dropdown_menu(move |mut menu, _, _| {
                let v_sw = view.clone();
                let v_mg = view.clone();
                let v_rb = view.clone();
                let v_rn = view.clone();
                let v_del = view.clone();
                let chosen = chosen.clone();
                let full_mg = full_mg.clone();
                let full_rb = full_rb.clone();
                let name_rn = name_rn.clone();
                let name_del = name_del.clone();

                if !is_head {
                    menu = menu.item(PopupMenuItem::new("Switch to branch").icon(Octicon::GitBranch).on_click(
                        move |_, _, cx| {
                            let _ = v_sw.update(cx, |this, cx| this.switch_to(chosen.clone(), cx));
                        },
                    ));
                    menu = menu.item(PopupMenuItem::new("Merge into current").icon(Octicon::GitMerge).on_click(
                        move |_, _, cx| {
                            let target = full_mg.clone();
                            let _ = v_mg.update(cx, |this, cx| {
                                this.run_mutation(BusyOp::Branch, true, move |repo| repo.merge(&target, false), cx);
                            });
                        },
                    ));
                    menu =
                        menu.item(PopupMenuItem::new("Rebase current onto this").icon(Octicon::GitCompare).on_click(
                            move |_, _, cx| {
                                let target = full_rb.clone();
                                let _ = v_rb.update(cx, |this, cx| {
                                    this.run_mutation(BusyOp::Branch, true, move |repo| repo.rebase(&target), cx);
                                });
                            },
                        ));
                }
                if !is_remote {
                    menu = menu.separator().item(PopupMenuItem::new("Rename…").icon(Octicon::Pencil).on_click(
                        move |_, window, cx| {
                            let _ = v_rn.update(cx, |this, cx| this.start_rename_branch(name_rn.clone(), window, cx));
                        },
                    ));
                    if !is_head {
                        menu = menu.item(PopupMenuItem::new("Delete…").icon(Octicon::Trash).on_click(
                            move |_, window, cx| {
                                let _ = v_del
                                    .update(cx, |this, cx| this.confirm_delete_branch(name_del.clone(), window, cx));
                            },
                        ));
                    }
                }
                menu
            });

        hstack(10.)
            .id(("branch-row", ix))
            .px(px(16.))
            .py(px(8.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(octicon(Octicon::GitBranch, if b.is_head { p.fg_accent } else { p.fg_muted }))
            .child(if is_renaming {
                let input = self.refs.renaming.as_ref().map(|(_, i)| i.clone());
                hstack(6.)
                    .flex_1()
                    .children(input.map(|i| div().w(px(220.)).child(Input::new(&i))))
                    .child(
                        Button::new("br-ren-ok")
                            .xsmall()
                            .primary()
                            .label("Save")
                            .on_click(cx.listener(|this, _, window, cx| this.submit_rename_branch(window, cx))),
                    )
                    .child(Button::new("br-ren-cancel").xsmall().label("Cancel").on_click(cx.listener(
                        |this, _, window, cx| {
                            this.refs.renaming = None;
                            this.focus.clone().focus(window, cx);
                            cx.notify();
                        },
                    )))
                    .into_any_element()
            } else {
                vstack(2.)
                    .flex_1()
                    .min_w_0()
                    .child(
                        hstack(6.)
                            .child(strong(full_name))
                            .when(b.is_head, |d| d.child(tag("Current", p.fg_accent, p.border_accent_emphasis)))
                            .when(!is_remote && !b.is_head && !merged, |d| {
                                d.child(tag("Unmerged", p.fg_attention, p.border_attention_muted))
                            })
                            .children(ab.map(|s| {
                                div()
                                    .font_family(cx.look().code_font.clone())
                                    .text_size(px(11.))
                                    .text_color(color(p.fg_muted))
                                    .child(s)
                            })),
                    )
                    .child(div().truncate().text_size(px(12.)).text_color(color(p.fg_muted)).child(b.subject.clone()))
                    .into_any_element()
            })
            .child(div().flex_none().text_size(px(12.)).text_color(color(p.fg_muted)).child(ago_unix(b.time)))
            .child(menu)
            .into_any_element()
    }

    pub(crate) fn render_branches_tab(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let busy = self.busy.is_some();

        let sub_btn = |id: &'static str, sub: RefsSubTab, label: &'static str, count: usize| {
            let active = self.refs.sub == sub;
            hstack(6.)
                .id(id)
                .role(Role::Tab)
                .aria_label(label)
                .aria_selected(active)
                .px(px(10.))
                .py(px(5.))
                .rounded(px(6.))
                .cursor_pointer()
                .text_size(px(12.))
                .when(active, |d| {
                    d.bg(color(p.bg_accent_muted)).text_color(color(p.fg_accent)).font_weight(FontWeight::SEMIBOLD)
                })
                .when(!active, |d| {
                    d.text_color(color(p.fg_muted)).hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.refs.sub = sub;
                    cx.notify();
                }))
                .child(label)
                .child(counter(count, p))
        };

        let sub_bar = hstack(6.)
            .px(px(16.))
            .py(px(8.))
            .border_b_1()
            .border_color(color(p.border_default))
            .bg(color(p.bg_default))
            .child(sub_btn("refs-sub-branches", RefsSubTab::Branches, "Branches", self.branches.len()))
            .child(sub_btn("refs-sub-tags", RefsSubTab::Tags, "Tags", self.tags.len()))
            .child(sub_btn("refs-sub-worktrees", RefsSubTab::Worktrees, "Worktrees", self.worktrees.len()));

        let content: AnyElement = match self.refs.sub {
            RefsSubTab::Branches => {
                let local: Vec<Branch> = self.branches.iter().filter(|b| b.remote.is_none()).cloned().collect();
                let remote: Vec<Branch> = self.branches.iter().filter(|b| b.remote.is_some()).cloned().collect();
                let mut rows = vstack(0.)
                    .child(
                        hstack(8.)
                            .px(px(16.))
                            .py(px(10.))
                            .border_b_1()
                            .border_color(color(p.border_muted))
                            .child(div().w(px(260.)).child(Input::new(&self.refs.new_branch)))
                            .child(
                                Button::new("refs-create-branch")
                                    .small()
                                    .primary()
                                    .icon(Octicon::Plus)
                                    .label("New branch")
                                    .loading(self.busy == Some(BusyOp::Branch))
                                    .disabled(busy)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.create_new_branch_from_refs(window, cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .px(px(16.))
                            .py(px(6.))
                            .bg(color(p.bg_muted))
                            .border_b_1()
                            .border_color(color(p.border_muted))
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("Local ({})", local.len())),
                    );
                for (i, b) in local.iter().enumerate() {
                    rows = rows.child(self.render_branch_row(i, b, cx));
                }
                if !remote.is_empty() {
                    rows = rows.child(
                        div()
                            .px(px(16.))
                            .py(px(6.))
                            .bg(color(p.bg_muted))
                            .border_b_1()
                            .border_color(color(p.border_muted))
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("Remote ({})", remote.len())),
                    );
                    for (i, b) in remote.iter().enumerate() {
                        rows = rows.child(self.render_branch_row(local.len() + i, b, cx));
                    }
                }
                div().id("branches-scroll").flex_1().min_h_0().overflow_y_scroll().child(rows).into_any_element()
            }
            RefsSubTab::Tags => {
                let tags = self.tags.clone();
                let mut rows = vstack(0.).child(
                    hstack(8.)
                        .px(px(16.))
                        .py(px(10.))
                        .border_b_1()
                        .border_color(color(p.border_muted))
                        .child(div().w(px(180.)).child(Input::new(&self.refs.new_tag_name)))
                        .child(div().flex_1().max_w(px(300.)).child(Input::new(&self.refs.new_tag_msg)))
                        .child(
                            Button::new("refs-create-tag")
                                .small()
                                .primary()
                                .icon(Octicon::Tag)
                                .label("Create tag at HEAD")
                                .loading(self.busy == Some(BusyOp::Tag))
                                .disabled(busy)
                                .on_click(cx.listener(|this, _, window, cx| this.create_tag(window, cx))),
                        ),
                );
                if tags.is_empty() {
                    rows =
                        rows.child(div().p(px(24.)).text_color(color(p.fg_muted)).child("No tags in this repository."));
                } else {
                    for (i, t) in tags.iter().enumerate() {
                        let short = &t.oid[..t.oid.len().min(7)];
                        let del_name = t.name.clone();
                        rows = rows.child(
                            hstack(10.)
                                .id(("tag-row", i))
                                .px(px(16.))
                                .py(px(8.))
                                .border_b_1()
                                .border_color(color(p.border_muted))
                                .child(octicon(Octicon::Tag, p.fg_attention))
                                .child(
                                    vstack(2.)
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            hstack(8.).child(strong(t.name.clone())).child(
                                                div()
                                                    .font_family(cx.look().code_font.clone())
                                                    .text_size(px(11.))
                                                    .text_color(color(p.fg_muted))
                                                    .child(short.to_string()),
                                            ),
                                        )
                                        .children(t.message.clone().filter(|m| !m.is_empty()).map(|m| {
                                            div().truncate().text_size(px(12.)).text_color(color(p.fg_muted)).child(m)
                                        })),
                                )
                                .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(ago_unix(t.time)))
                                .child(
                                    Button::new(("tag-del", i))
                                        .xsmall()
                                        .ghost()
                                        .icon(Octicon::Trash)
                                        .accessibility_label(format!("Delete tag {}", t.name))
                                        .disabled(busy)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.confirm_delete_tag(del_name.clone(), window, cx);
                                        })),
                                ),
                        );
                    }
                }
                div().id("tags-scroll").flex_1().min_h_0().overflow_y_scroll().child(rows).into_any_element()
            }
            RefsSubTab::Worktrees => {
                let wts = self.worktrees.clone();
                let mut rows = vstack(0.).child(
                    hstack(8.)
                        .px(px(16.))
                        .py(px(10.))
                        .border_b_1()
                        .border_color(color(p.border_muted))
                        .child(div().flex_1().max_w(px(280.)).child(Input::new(&self.refs.new_wt_path)))
                        .child(div().w(px(180.)).child(Input::new(&self.refs.new_wt_branch)))
                        .child(
                            Button::new("refs-add-wt")
                                .small()
                                .primary()
                                .icon(Octicon::Plus)
                                .label("Add worktree")
                                .loading(self.busy == Some(BusyOp::Worktree))
                                .disabled(busy)
                                .on_click(cx.listener(|this, _, window, cx| this.add_worktree(window, cx))),
                        ),
                );
                for (i, wt) in wts.iter().enumerate() {
                    let is_current = wt.path == self.path;
                    let open_path = wt.path.clone();
                    let rm_path = wt.path.clone();
                    let short = wt.oid.as_deref().map(|o| &o[..o.len().min(7)]).unwrap_or("");
                    rows = rows.child(
                        hstack(10.)
                            .id(("wt-row", i))
                            .px(px(16.))
                            .py(px(8.))
                            .border_b_1()
                            .border_color(color(p.border_muted))
                            .child(octicon(Octicon::FileDirectory, p.fg_muted))
                            .child(
                                vstack(2.)
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        hstack(6.)
                                            .child(strong(wt.branch.clone().unwrap_or_else(|| "detached".into())))
                                            .when(is_current, |d| {
                                                d.child(tag("Current", p.fg_accent, p.border_accent_emphasis))
                                            })
                                            .when(wt.locked, |d| {
                                                d.child(tag("Locked", p.fg_attention, p.border_attention_muted))
                                            })
                                            .child(
                                                div()
                                                    .font_family(cx.look().code_font.clone())
                                                    .text_size(px(11.))
                                                    .text_color(color(p.fg_muted))
                                                    .child(short.to_string()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .font_family(cx.look().code_font.clone())
                                            .text_size(px(12.))
                                            .text_color(color(p.fg_muted))
                                            .child(display_path(&wt.path)),
                                    ),
                            )
                            .when(!is_current, |d| {
                                d.child(Button::new(("wt-open", i)).xsmall().label("Open").on_click(move |_, _, cx| {
                                    hub(cx).clone().update(cx, |h, cx| {
                                        h.open(0, Route::Local { path: open_path.clone() }, false, cx);
                                    });
                                }))
                                .child(
                                    Button::new(("wt-rm", i))
                                        .xsmall()
                                        .ghost()
                                        .icon(Octicon::Trash)
                                        .accessibility_label("Remove worktree")
                                        .disabled(busy)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.confirm_remove_worktree(rm_path.clone(), window, cx);
                                        })),
                                )
                            }),
                    );
                }
                div().id("worktrees-scroll").flex_1().min_h_0().overflow_y_scroll().child(rows).into_any_element()
            }
        };

        vstack(0.).size_full().child(sub_bar).child(content).into_any_element()
    }

    pub(crate) fn render_stashes_tab(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let busy = self.busy.is_some();
        let stashes = self.stashes.clone();

        let create_bar = hstack(8.)
            .px(px(12.))
            .py(px(10.))
            .bg(color(p.bg_muted))
            .border_b_1()
            .border_color(color(p.border_default))
            .child(div().flex_1().child(Input::new(&self.refs.stash_msg)))
            .child(
                Button::new("stash-create")
                    .small()
                    .primary()
                    .icon(Octicon::Archive)
                    .label("Stash")
                    .loading(self.busy == Some(BusyOp::Stash))
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.create_stash(window, cx))),
            );

        let mut list_col = vstack(0.).id("stashes-list").flex_1().min_h_0().overflow_y_scroll();
        if stashes.is_empty() {
            list_col =
                list_col.child(div().p(px(24.)).text_center().text_color(color(p.fg_muted)).child("No stashes saved."));
        } else {
            for s in &stashes {
                let idx = s.index;
                let [show, apply, pop, dropped] = std::array::from_fn(|_| s.oid.clone());
                let active = self.refs.selected_stash.as_ref() == Some(&s.oid);
                let msg_drop = s.message.clone();
                list_col = list_col.child(
                    vstack(4.)
                        .id(("stash-row", idx))
                        .role(Role::ListItem)
                        .aria_label(format!("Stash {idx}: {}", s.message))
                        .aria_selected(active)
                        .px(px(12.))
                        .py(px(8.))
                        .border_b_1()
                        .border_color(color(p.border_muted))
                        .cursor_pointer()
                        .when(active, |d| d.bg(color(p.control_transparent_bg_selected)))
                        .hover(|st| st.bg(color(p.control_transparent_bg_hover)))
                        .on_click(cx.listener(move |this, _, _, cx| this.load_stash_diff(show.clone(), false, cx)))
                        .child(
                            hstack(6.)
                                .child(
                                    div()
                                        .font_family(cx.look().code_font.clone())
                                        .text_size(px(11.))
                                        .text_color(color(p.fg_accent))
                                        .child(format!("stash@{{{idx}}}")),
                                )
                                .child(div().flex_1())
                                .child(div().text_size(px(11.)).text_color(color(p.fg_muted)).child(ago_unix(s.time))),
                        )
                        .child(div().truncate().text_size(px(12.)).child(s.message.clone()))
                        .child(
                            hstack(4.)
                                .pt(px(2.))
                                .child(
                                    Button::new(("stash-apply", idx)).xsmall().label("Apply").disabled(busy).on_click(
                                        cx.listener(move |this, _, _, cx| {
                                            let oid = apply.clone();
                                            this.run_mutation(
                                                BusyOp::Stash,
                                                false,
                                                move |repo| repo.stash_apply(&oid, false),
                                                cx,
                                            );
                                        }),
                                    ),
                                )
                                .child(Button::new(("stash-pop", idx)).xsmall().label("Pop").disabled(busy).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        let oid = pop.clone();
                                        this.run_mutation(
                                            BusyOp::Stash,
                                            false,
                                            move |repo| repo.stash_apply(&oid, true),
                                            cx,
                                        );
                                    }),
                                ))
                                .child(
                                    Button::new(("stash-drop", idx))
                                        .xsmall()
                                        .ghost()
                                        .icon(Octicon::Trash)
                                        .accessibility_label(format!("Drop stash@{{{idx}}}"))
                                        .disabled(busy)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.confirm_drop_stash(dropped.clone(), msg_drop.clone(), window, cx);
                                        })),
                                ),
                        ),
                );
            }
        }

        if !self.snapshots.is_empty() {
            list_col = list_col.child(
                vstack(2.)
                    .px(px(12.))
                    .py(px(8.))
                    .bg(color(p.bg_muted))
                    .border_b_1()
                    .border_color(color(p.border_muted))
                    .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child("Snapshots"))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(color(p.fg_muted))
                            .child("Kept before changes were thrown away. The last 20 stay."),
                    ),
            );
        }
        for (i, s) in self.snapshots.iter().enumerate() {
            let active = self.refs.selected_stash.as_ref() == Some(&s.oid);
            let (show, id) = (s.oid.clone(), s.id.clone());
            let what = s.message.strip_prefix("oxel snapshot: ").unwrap_or(&s.message);
            let mut chars = what.chars();
            let what: String = chars.next().into_iter().flat_map(char::to_uppercase).chain(chars).collect();
            list_col = list_col.child(
                hstack(6.)
                    .id(("snapshot-row", i))
                    .role(Role::ListItem)
                    .aria_label(format!("Snapshot: {what}"))
                    .aria_selected(active)
                    .px(px(12.))
                    .py(px(6.))
                    .border_b_1()
                    .border_color(color(p.border_muted))
                    .cursor_pointer()
                    .when(active, |d| d.bg(color(p.control_transparent_bg_selected)))
                    .hover(|st| st.bg(color(p.control_transparent_bg_hover)))
                    .on_click(cx.listener(move |this, _, _, cx| this.load_stash_diff(show.clone(), true, cx)))
                    .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).child(what))
                    .child(div().flex_none().text_size(px(11.)).text_color(color(p.fg_muted)).child(ago_unix(s.time)))
                    .child(Button::new(("snapshot-restore", i)).xsmall().label("Restore…").disabled(busy).on_click(
                        cx.listener(move |this, _, window, cx| this.confirm_restore(id.clone(), window, cx)),
                    )),
            );
        }

        let left = vstack(0.)
            .w(px(320.))
            .flex_none()
            .h_full()
            .border_r_1()
            .border_color(color(p.border_default))
            .child(create_bar)
            .child(list_col);

        let right: AnyElement = if self.refs.selected_stash.is_none() {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(color(p.fg_muted))
                .child("Select a stash or snapshot to see its changes.")
                .into_any_element()
        } else if self.refs.stash_diff_loading {
            vstack(8.).flex_1().items_center().justify_center().child(Spinner::new()).into_any_element()
        } else {
            div().flex_1().min_w_0().h_full().child(self.refs.stash_patch.clone()).into_any_element()
        };

        div().flex().size_full().child(left).child(right).into_any_element()
    }
}
