//! The repositories inside a clone: at which commit each is, bringing them there, adding and removing them.

use super::{
    BusyOp, LocalPage,
    remotes::{AT_WORK, counted},
};
use crate::{
    Route,
    bits::{hstack, strong, tag, vstack},
    hub,
    releases::{Field, ask_for},
};
use git::{OnlyHere, Stop, Submodule, parse_github_url, without_passwords};
use gpui_kit::{prelude::*, *};
use ui::{
    ActiveLook, Button, ButtonVariant, ButtonVariants, Disableable, DropdownMenu, Octicon, WindowExt, color, menu_item,
    octicon, trash::move_to_trash,
};

#[derive(Default)]
pub(super) struct Submodules {
    pub(super) list: Vec<Submodule>,
    stop: Stop,
    /// Another branch was checked out here, and submodules stayed where they were.
    pub(super) left_behind: bool,
}

fn short(oid: &str) -> &str {
    &oid[..oid.len().min(7)]
}

/// Where it is, compared with what this branch wants.
fn place(sub: &Submodule) -> String {
    let Some(present) = &sub.present else { return "Its folder is empty, nothing was fetched yet".into() };
    let at = short(present);
    if !sub.is_behind() {
        return format!("At {at}, as this branch wants it");
    }
    let wanted = short(&sub.wanted);
    match sub.apart {
        Some((there, 0)) => format!("At {at}, {} behind {wanted}", counted(there, "commit", "commits")),
        Some((0, here)) => format!("At {at}, {} ahead of {wanted}", counted(here, "commit", "commits")),
        Some((there, here)) => {
            let ahead = counted(here, "commit", "commits");
            format!("At {at}, {ahead} ahead of {wanted} and {there} behind")
        }
        None => format!("At {at}, but this branch wants {wanted}, which wasn't fetched yet"),
    }
}

/// What the next commit changes about it.
fn staged_move(sub: &Submodule) -> Option<String> {
    match &sub.committed {
        None => Some("New with the next commit".into()),
        Some(old) if *old != sub.wanted => Some(format!("Staged: from {} to {}", short(old), short(&sub.wanted))),
        Some(_) => None,
    }
}

/// Whether git has to ask a server that this clone has nothing to do with.
fn asks_elsewhere(sub: &Submodule, newest: bool) -> bool {
    sub.elsewhere && (newest || sub.present.is_none() || sub.is_behind() && sub.apart.is_none())
}

fn losses(seen: Option<&OnlyHere>) -> String {
    let mut text = ui::mac!(
        "Its folder moves to the Trash, and its entry in .gitmodules goes. Both are staged, so the \
                    next commit removes it for everyone."
    )
    .to_owned();
    let Some(seen) = seen else { return text };
    if !seen.files.is_empty() || !seen.ignored.is_empty() {
        let files = OnlyHere { files: seen.files.clone(), ignored: seen.ignored.clone(), ..Default::default() };
        text += &format!("\n\n{}", super::away::losses(&files, "Only in this folder:"));
    }
    let commits = OnlyHere { files: vec![], ignored: vec![], worktrees: vec![], ..seen.clone() };
    if commits.any() {
        let what = super::away::losses(&commits, "Never pushed:");
        text += &format!("\n\n{what}\n\nThey stay in .git/modules of this clone, but Oxel doesn't show them there.");
    }
    text
}

impl LocalPage {
    /// `subs` are the rows as they were shown.
    fn ask_update(&mut self, subs: Vec<Submodule>, newest: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mut from: Vec<_> =
            subs.iter().filter(|s| asks_elsewhere(s, newest)).map(|s| without_passwords(&s.address)).collect();
        from.sort();
        from.dedup();
        if from.is_empty() {
            return self.update_subs(subs, newest, cx);
        }
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (view, subs) = (view.clone(), subs.clone());
            dialog
                .title("Fetch from another server?")
                .description(format!(
                    "The file .gitmodules names these addresses. They aren't on the server of this clone:\n\n{}",
                    from.join("\n")
                ))
                .show_cancel(true)
                .ok_text("Fetch")
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.update_subs(subs.clone(), newest, cx));
                    true
                })
        });
    }

    fn update_subs(&mut self, subs: Vec<Submodule>, newest: bool, cx: &mut Context<Self>) {
        let stop = self.new_stop();
        let run = move |repo: &git::Repo, heard: &mut dyn FnMut(git::Progress)| {
            repo.update_submodules(&subs, newest, &stop, heard).map(drop)
        };
        self.run_progress_mutation(BusyOp::Submodule, false, run, cx);
    }

    /// The one that runs keeps its own.
    fn new_stop(&mut self) -> Stop {
        let stop = Stop::default();
        if self.busy.is_none() {
            self.submodules.stop = stop.clone();
        }
        stop
    }

    fn ask_new_address(&mut self, sub: Submodule, window: &mut Window, cx: &mut Context<Self>) {
        let Some(to) = sub.moved_to.clone() else { return };
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (view, sub) = (view.clone(), sub.clone());
            dialog
                .title(format!("Use the new address of {}?", sub.path))
                .description(format!(
                    "Now: {}\nIn .gitmodules: {}\n\nNothing is fetched yet.",
                    without_passwords(&sub.address),
                    without_passwords(&to)
                ))
                .show_cancel(true)
                .ok_text("Use new address")
                .on_ok(move |_, _, cx| {
                    let sub = sub.clone();
                    let _ = view.update(cx, |this, cx| {
                        this.run_mutation(BusyOp::Submodule, false, move |repo| repo.sync_submodule(&sub), cx)
                    });
                    true
                })
        });
    }

    fn ask_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        let go = move |values: &[String], cx: &mut App| {
            let [url, path] = values else { return None };
            let name = url.trim_end_matches('/').trim_end_matches(".git").rsplit(['/', ':']).next().unwrap_or_default();
            let path = if path.is_empty() { name.to_owned() } else { path.clone() };
            if url.is_empty() || path.is_empty() || url.starts_with('-') || path.starts_with('-') {
                return Some("Say where it comes from, and the folder for it.");
            }
            let url = url.clone();
            let add = |this: &mut Self, cx: &mut Context<Self>| {
                if this.busy.is_some() {
                    return Some(AT_WORK);
                }
                let stop = this.new_stop();
                let run = move |repo: &git::Repo, heard: &mut dyn FnMut(git::Progress)| {
                    repo.add_submodule(&url, &path, &stop, heard).map(drop)
                };
                this.run_progress_mutation(BusyOp::Submodule, false, run, cx);
                None
            };
            view.update(cx, add).unwrap_or(None)
        };
        let fields = vec![
            Field { label: "Address", hint: "https://github.com/octo/engine.git", value: String::new() },
            Field { label: "Folder", hint: "Empty for the name of the repository", value: String::new() },
        ];
        ask_for("Add a submodule", "Add", fields, go, window, cx);
    }

    /// Looks what is only there, then asks.
    fn ask_remove_sub(&mut self, sub: Submodule, window: &mut Window, cx: &mut Context<Self>) {
        let path = sub.path.clone();
        let then = move |seen: Option<OnlyHere>, window: &mut Window, cx: &mut Context<Self>| {
            let view = cx.weak_entity();
            let text = losses(seen.as_ref());
            window.open_alert_dialog(cx, move |dialog, _, _| {
                let (view, sub, seen) = (view.clone(), sub.clone(), seen.clone());
                dialog
                    .title(format!("Remove {}?", sub.path))
                    .description(text.clone())
                    .show_cancel(true)
                    .ok_text(ui::mac!("Move to the Trash"))
                    .ok_variant(ButtonVariant::Danger)
                    .on_ok(move |_, _, cx| {
                        let (sub, seen) = (sub.clone(), seen.clone());
                        let remove = move |repo: &git::Repo| {
                            repo.remove_submodule(&sub, seen.as_ref(), &move_to_trash).map(drop)
                        };
                        let _ = view.update(cx, |this, cx| this.run_mutation(BusyOp::Submodule, false, remove, cx));
                        true
                    })
            });
        };
        self.look_first(BusyOp::Submodule, move |repo| repo.only_in_submodule(&path), then, window, cx);
    }

    /// Those that a switch of branches left where they were. One that was never fetched isn't missed.
    fn left_behind(&self) -> Vec<Submodule> {
        self.submodules.list.iter().filter(|s| s.present.is_some() && s.is_behind()).cloned().collect()
    }

    pub(super) fn render_left_behind(&self, cx: &mut Context<Self>) -> Option<Div> {
        let behind = self.left_behind();
        if !self.submodules.left_behind || behind.is_empty() {
            return None;
        }
        let p = cx.palette();
        let words = match &behind[..] {
            [one] => format!("The submodule {} is still at the commit of the other branch.", one.path),
            more => format!("{} submodules are still at the commits of the other branch.", more.len()),
        };
        let update = Button::new("update-left-behind")
            .small()
            .label("Update")
            .disabled(self.busy.is_some())
            .on_click(cx.listener(move |this, _, window, cx| this.ask_update(behind.clone(), false, window, cx)));
        let close =
            Button::new("leave-behind").small().ghost().icon(Octicon::X).accessibility_label("Leave them").on_click(
                cx.listener(|this, _, _, cx| {
                    this.submodules.left_behind = false;
                    cx.notify();
                }),
            );
        let banner = hstack(8.)
            .px(px(16.))
            .py(px(6.))
            .bg(color(p.bg_accent_muted))
            .border_b_1()
            .border_color(color(p.border_accent_muted))
            .child(octicon(Octicon::FileSubmodule, p.fg_accent))
            .child(div().flex_1().min_w_0().child(words))
            .children(self.stop_button(cx))
            .child(update)
            .child(close);
        Some(banner)
    }

    fn stop_button(&self, cx: &mut Context<Self>) -> Option<Button> {
        if self.busy != Some(BusyOp::Submodule) {
            return None;
        }
        let asked = self.submodules.stop.is_asked();
        let button = Button::new("stop-submodules").small().label(if asked { "Stopping…" } else { "Stop" });
        Some(button.disabled(asked).on_click(cx.listener(|this, _, _, cx| {
            this.submodules.stop.stop();
            cx.notify();
        })))
    }

    pub(super) fn render_submodules(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let busy = self.busy.is_some();
        let list = &self.submodules.list;
        let behind: Vec<_> = list.iter().filter(|s| s.is_behind()).cloned().collect();
        let head = hstack(8.)
            .px(px(16.))
            .py(px(10.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(
                Button::new("add-submodule")
                    .primary()
                    .icon(Octicon::Plus)
                    .label("Add submodule…")
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.ask_add(window, cx))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(12.))
                    .text_color(color(p.fg_muted))
                    .child("Other repositories inside this one, each at one commit."),
            )
            .children(self.stop_button(cx))
            .when(!behind.is_empty(), |d| {
                let label = format!("Update {}", behind.len());
                d.child(
                    Button::new("update-submodules")
                        .label(if behind.len() == 1 { "Update".into() } else { label })
                        .tooltip("Brings each to the commit that this branch wants")
                        .disabled(busy)
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.ask_update(behind.clone(), false, window, cx)),
                        ),
                )
            });
        let rows: Vec<_> = list.iter().enumerate().map(|(i, sub)| self.render_submodule(i, sub, cx)).collect();
        let list = vstack(0.).child(head).children(rows);
        div().id("submodules-scroll").size_full().overflow_y_scroll().child(list).into_any_element()
    }

    fn render_submodule(&self, i: usize, sub: &Submodule, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let small = |text: String| div().text_size(px(12.)).text_color(color(p.fg_muted)).child(text);
        let title = hstack(6.)
            .min_w_0()
            .flex_wrap()
            .child(strong(sub.path.clone()))
            .children(sub.branch.clone().map(|branch| tag(branch, p.fg_muted, p.border_default)))
            .when(sub.present.is_none(), |d| d.child(tag("Not fetched", p.fg_attention, p.border_attention_muted)))
            .when(sub.moved_to.is_some(), |d| d.child(tag("New address", p.fg_attention, p.border_attention_muted)))
            .when(sub.elsewhere, |d| d.child(tag("Another server", p.fg_muted, p.border_default)));
        let mut facts = place(sub);
        if sub.changed > 0 {
            facts += &format!(" · {}", counted(sub.changed, "changed file", "changed files"));
        }
        let staged = staged_move(sub).map(|words| {
            let github = parse_github_url(&sub.address).zip(sub.committed.clone()).filter(|_| sub.committed.is_some());
            let wanted = sub.wanted.clone();
            hstack(6.).child(small(words)).children(github.map(|(repo, old)| {
                Button::new(("sub-compare", i)).xsmall().ghost().label("Compare").on_click(move |_, _, cx| {
                    let route = Route::Compare { repo: repo.clone(), range: format!("{old}...{wanted}") };
                    hub(cx).clone().update(cx, |hub, cx| {
                        let account = hub.main_account().map_or(0, |a| a.id);
                        hub.open(account, route, false, cx)
                    });
                })
            }))
        });
        let address = small(without_passwords(&sub.address)).truncate().font_family(cx.look().code_font.clone());
        let (one, view, menu_of) = (sub.clone(), cx.weak_entity(), sub.clone());
        let folder = self.path.join(&sub.path);
        hstack(10.)
            .px(px(16.))
            .py(px(8.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(octicon(Octicon::FileSubmodule, p.fg_muted))
            .child(vstack(2.).flex_1().min_w_0().child(title).child(address).child(small(facts)).children(staged))
            .when(sub.is_behind(), |d| {
                let label = if sub.present.is_none() { "Fetch" } else { "Update" };
                d.child(Button::new(("sub-update", i)).xsmall().label(label).disabled(self.busy.is_some()).on_click(
                    cx.listener(move |this, _, window, cx| this.ask_update(vec![one.clone()], false, window, cx)),
                ))
            })
            .when(sub.present.is_some(), |d| {
                d.child(Button::new(("sub-open", i)).xsmall().label("Open").on_click(move |_, _, cx| {
                    let route = Route::Local { path: folder.clone() };
                    hub(cx).clone().update(cx, |hub, cx| hub.open(0, route, false, cx));
                }))
            })
            .child(
                Button::new(("sub-menu", i))
                    .xsmall()
                    .ghost()
                    .icon(Octicon::KebabHorizontal)
                    .accessibility_label("More for this submodule")
                    .disabled(self.busy.is_some())
                    .dropdown_menu(move |mut menu, _, _| {
                        let (newest, new_address, remove) = (view.clone(), view.clone(), view.clone());
                        let (a, b, c) = (menu_of.clone(), menu_of.clone(), menu_of.clone());
                        menu = menu.item(menu_item("Update to the newest", Octicon::Download).on_click(
                            move |_, window, cx| {
                                let subs = vec![a.clone()];
                                let _ = newest.update(cx, |this, cx| this.ask_update(subs, true, window, cx));
                            },
                        ));
                        if menu_of.moved_to.is_some() {
                            menu = menu.item(menu_item("Use new address…", Octicon::Link).on_click(
                                move |_, window, cx| {
                                    let sub = b.clone();
                                    let _ = new_address.update(cx, |this, cx| this.ask_new_address(sub, window, cx));
                                },
                            ));
                        }
                        menu.item(menu_item("Remove…", Octicon::Trash).on_click(move |_, window, cx| {
                            let sub = c.clone();
                            let _ = remove.update(cx, |this, cx| this.ask_remove_sub(sub, window, cx));
                        }))
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn sub() -> Submodule {
        Submodule {
            name: "engine".into(),
            path: "engine".into(),
            address: "https://example.com/engine.git".into(),
            moved_to: None,
            elsewhere: true,
            wanted: "a".repeat(40),
            committed: Some("a".repeat(40)),
            present: Some("a".repeat(40)),
            branch: None,
            changed: 0,
            apart: Some((0, 0)),
        }
    }

    #[test]
    fn where_a_submodule_is() {
        let mut sub = sub();
        assert_eq!(place(&sub), "At aaaaaaa, as this branch wants it");
        assert_eq!(staged_move(&sub), None);
        sub.present = Some("b".repeat(40));
        for (apart, words) in [
            (Some((12, 0)), "At bbbbbbb, 12 commits behind aaaaaaa"),
            (Some((0, 1)), "At bbbbbbb, 1 commit ahead of aaaaaaa"),
            (Some((2, 3)), "At bbbbbbb, 3 commits ahead of aaaaaaa and 2 behind"),
            (None, "At bbbbbbb, but this branch wants aaaaaaa, which wasn't fetched yet"),
        ] {
            sub.apart = apart;
            assert_eq!(place(&sub), words);
        }
        sub.committed = Some("c".repeat(40));
        assert_eq!(staged_move(&sub).unwrap(), "Staged: from ccccccc to aaaaaaa");
        sub.committed = None;
        assert_eq!(staged_move(&sub).unwrap(), "New with the next commit");
    }

    #[test]
    fn another_server_is_only_asked_about_when_git_goes_there() {
        let mut sub = sub();
        assert!(!asks_elsewhere(&sub, false));
        assert!(asks_elsewhere(&sub, true));
        sub.present = Some("b".repeat(40));
        assert!(!asks_elsewhere(&sub, false), "the commit is already here");
        sub.apart = None;
        assert!(asks_elsewhere(&sub, false));
        sub.present = None;
        assert!(asks_elsewhere(&sub, false));
        sub.elsewhere = false;
        assert!(!asks_elsewhere(&sub, true));
    }

    #[test]
    fn the_dialog_names_what_is_only_there() {
        assert!(!losses(None).contains("Only in"));
        let seen = OnlyHere {
            branches: vec![("draft".into(), 2)],
            files: vec!["notes.txt".into()],
            worktrees: vec!["/code/other".into()],
            ..Default::default()
        };
        let text = losses(Some(&seen));
        assert!(text.contains("Only in this folder:\nChanged files: notes.txt"), "{text}");
        assert!(text.contains("Never pushed:\ndraft: 2 commits"), "{text}");
    }
}
