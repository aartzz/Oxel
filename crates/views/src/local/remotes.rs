//! The remotes of a clone: where it fetches from and pushes to.

use git::{RemovedRemote, other_protocol, without_passwords};
use gpui_kit::{prelude::*, *};
use ui::{
    ActiveLook, Button, ButtonVariant, ButtonVariants, Disableable, DropdownMenu, Octicon, WindowExt, color, menu_item,
    octicon,
};

use super::{BusyOp, LocalPage, gone::Gone};
use crate::{
    bits::{hstack, strong, tag, vstack},
    hub,
    releases::{Field, ask_for},
    repos::git_address,
};

pub(super) const AT_WORK: &str = "Something else is at work in this clone. Try again in a moment.";

/// What is wrong with a name or an address, before git is asked.
fn wrong(name: &str, url: &str, taken: bool) -> Option<&'static str> {
    if name.is_empty() || name.starts_with('-') || name.contains(char::is_whitespace) {
        return Some("Git doesn't take this name for a remote.");
    }
    if taken {
        return Some("There is a remote with this name already.");
    }
    if url.is_empty() || url.starts_with('-') {
        return Some("Say where the remote is, such as https://github.com/owner/name.git.");
    }
    None
}

/// What a dialog's address changes. The dialog shows it without a password, so an untouched one stays as it is.
fn changed(typed: &str, now: Option<&str>) -> bool {
    typed != now.map(without_passwords).unwrap_or_default()
}

impl LocalPage {
    fn add_remote(&mut self, name: &str, url: String, window: &mut Window, cx: &mut Context<Self>) {
        let fields = vec![
            Field { label: "Name", hint: "upstream", value: name.into() },
            Field { label: "Address", hint: "https://github.com/owner/name.git", value: url },
        ];
        let view = cx.weak_entity();
        let go = move |values: &[String], cx: &mut App| {
            let [name, url] = values else { return None };
            let (name, url) = (name.clone(), url.clone());
            let done = view.update(cx, |this, cx| {
                if this.busy.is_some() {
                    return Some(AT_WORK);
                }
                let why = wrong(&name, &url, this.remotes.iter().any(|r| r.name == name));
                if why.is_none() {
                    let add = move |repo: &git::Repo, p: &mut dyn FnMut(git::Progress)| {
                        repo.add_remote(&name, &url)?;
                        repo.fetch(&name, p)
                    };
                    this.run_progress_mutation(BusyOp::Fetch, false, add, cx);
                }
                why
            });
            done.unwrap_or(None)
        };
        ask_for("Add a remote", "Add and fetch", fields, go, window, cx);
    }

    fn edit_remote(&mut self, old: git::Remote, window: &mut Window, cx: &mut Context<Self>) {
        let shown = |url: Option<&str>| url.map(without_passwords).unwrap_or_default();
        let fields = vec![
            Field { label: "Name", hint: "origin", value: old.name.clone() },
            Field { label: "Address", hint: "https://github.com/owner/name.git", value: shown(Some(&old.url)) },
            Field {
                label: "Address for pushing",
                hint: "Empty pushes to the address above.",
                value: shown(old.push_url.as_deref()),
            },
        ];
        let view = cx.weak_entity();
        let go = move |values: &[String], cx: &mut App| {
            let [name, url, push] = values else { return None };
            let (old, name, url, push) = (old.clone(), name.clone(), url.clone(), push.clone());
            let done = view.update(cx, |this, cx| {
                if this.busy.is_some() {
                    return Some(AT_WORK);
                }
                let taken = name != old.name && this.remotes.iter().any(|r| r.name == name);
                if let Some(why) = wrong(&name, &url, taken) {
                    return Some(why);
                }
                let change = move |repo: &git::Repo| {
                    if changed(&url, Some(&old.url)) {
                        repo.set_remote_url(&old.name, &url)?;
                    }
                    if changed(&push, old.push_url.as_deref()) {
                        repo.set_push_url(&old.name, Some(push.as_str()).filter(|p| !p.is_empty()))?;
                    }
                    if name != old.name { repo.rename_remote(&old.name, &name) } else { Ok(()) }
                };
                this.run_mutation(BusyOp::Remote, false, change, cx);
                None
            });
            done.unwrap_or(None)
        };
        ask_for("Change the remote", "Save", fields, go, window, cx);
    }

    fn confirm_remove_remote(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let start = format!("{name}/");
        let follows = |b: &&git::Branch| b.upstream.as_deref().is_some_and(|u| u.starts_with(&start));
        let followers: Vec<_> = self.branches.iter().filter(follows).map(|b| b.name.clone()).collect();
        let mut text = "Its branches go from this clone. Nothing changes on the server.".to_owned();
        if !followers.is_empty() {
            text += &format!(" {} would follow nothing any more.", listed(&followers, 5));
        }
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (view, name) = (view.clone(), name.clone());
            dialog
                .title(format!("Remove the remote {name}?"))
                .description(text.clone())
                .show_cancel(true)
                .ok_text("Remove")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let name = name.clone();
                    let _ = view.update(cx, |this, cx| {
                        this.take_away(BusyOp::Remote, move |repo| repo.remove_remote(&name).map(Gone::Remote), cx);
                    });
                    true
                })
        });
    }

    /// Asks the server which branches are gone, then the user whether to forget them.
    fn ask_to_prune(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let remote = name.clone();
        let look = move |repo: &git::Repo| repo.gone_branches(&remote);
        let then = move |gone: Vec<String>, window: &mut Window, cx: &mut Context<Self>| {
            if gone.is_empty() {
                let text = format!("Every branch of {name} here is still on the server.");
                window.push_notification(ui::Notification::success(text), cx);
                return;
            }
            let view = cx.weak_entity();
            window.open_alert_dialog(cx, move |dialog, _, _| {
                let (view, name) = (view.clone(), name.clone());
                let text = format!("Gone on the server: {}. Your own branches stay.", listed(&gone, 8));
                dialog
                    .title(format!("Forget {} of {name}?", counted(gone.len(), "branch", "branches")))
                    .description(text)
                    .show_cancel(true)
                    .ok_text("Forget")
                    .on_ok(move |_, _, cx| {
                        let name = name.clone();
                        let _ = view.update(cx, |this, cx| {
                            this.take_away(BusyOp::Remote, move |repo| repo.prune_remote(&name).map(Gone::Pruned), cx);
                        });
                        true
                    })
            });
        };
        self.look_first(BusyOp::Remote, look, then, window, cx);
    }

    /// The repository this one was forked from, if that is known and no remote leads there yet.
    fn missing_upstream(&self, cx: &App) -> Option<String> {
        let repo = self.github_repo()?;
        let hub = hub(cx).read(cx);
        let head = hub.accounts.iter().find_map(|a| hub.repo_head(a.id, &repo))?;
        let parent = head.parent.clone().filter(|_| head.is_fork)?.name_with_owner;
        let there = |r: &git::Remote| r.github.as_deref().is_some_and(|g| g.eq_ignore_ascii_case(&parent));
        (!self.remotes.iter().any(there)).then_some(parent)
    }

    pub(super) fn render_remotes(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let busy = self.busy.is_some();
        let upstream = self.missing_upstream(cx).filter(|_| !self.remotes.iter().any(|r| r.name == "upstream"));
        let head = hstack(8.)
            .flex_wrap()
            .px(px(16.))
            .py(px(10.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(
                Button::new("add-remote")
                    .primary()
                    .icon(Octicon::Plus)
                    .label("Add a remote")
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.add_remote("", String::new(), window, cx))),
            )
            .children(upstream.map(|parent| {
                Button::new("add-upstream")
                    .icon(Octicon::RepoForked)
                    .label(format!("Add {parent} as upstream"))
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let ssh = this.remotes.iter().any(|r| r.name == "origin" && !r.url.contains("://"));
                        this.add_remote("upstream", git_address(&parent, ssh), window, cx);
                    }))
            }))
            .child(div().flex_1())
            .child(
                Button::new("fetch-all")
                    .icon(Octicon::Sync)
                    .label("Fetch all")
                    .loading(self.busy == Some(BusyOp::Fetch))
                    .disabled(busy || self.remotes.is_empty())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.run_progress_mutation(BusyOp::Fetch, false, |repo, p| repo.fetch_all(p), cx);
                    })),
            );
        let rows = self.remotes.iter().enumerate().map(|(i, remote)| self.render_remote(i, remote, cx));
        let rows: Vec<_> = rows.collect();
        let empty = rows.is_empty().then(|| {
            div()
                .p(px(24.))
                .text_color(color(p.fg_muted))
                .child(ui::mac!("No remotes. This repository is only on this Mac."))
        });
        let list = vstack(0.).child(head).children(rows).children(empty);
        div().id("remotes-scroll").size_full().overflow_y_scroll().child(list).into_any_element()
    }

    fn render_remote(&self, i: usize, remote: &git::Remote, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let busy = self.busy.is_some();
        let count = self.branches.iter().filter(|b| b.remote.as_deref() == Some(remote.name.as_str())).count();
        let address = |words: &'static str, url: &str| {
            hstack(6.)
                .text_size(px(12.))
                .text_color(color(p.fg_muted))
                .child(div().flex_none().w(px(44.)).child(words))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(cx.look().code_font.clone())
                        .child(without_passwords(url)),
                )
        };
        let asks = self.needs_password.contains(&remote.name);
        let (view, menu_of) = (cx.weak_entity(), remote.clone());
        let fetch = remote.name.clone();
        let edit = remote.clone();
        hstack(10.)
            .px(px(16.))
            .py(px(8.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(octicon(Octicon::Server, p.fg_muted))
            .child(
                vstack(2.)
                    .flex_1()
                    .min_w_0()
                    .child(
                        hstack(6.)
                            .child(strong(remote.name.clone()))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(color(p.fg_muted))
                                    .child(counted(count, "branch", "branches")),
                            )
                            .when(asks, |d| {
                                let words = "Not fetched in the background: it asks";
                                d.child(tag(words, p.fg_attention, p.border_attention_muted))
                            }),
                    )
                    .child(address("Fetch", &remote.url))
                    .child(address("Push", remote.push_url.as_deref().unwrap_or(&remote.url))),
            )
            .child(Button::new(("remote-fetch", i)).xsmall().label("Fetch").disabled(busy).on_click(cx.listener(
                move |this, _, _, cx| {
                    let name = fetch.clone();
                    this.run_progress_mutation(BusyOp::Fetch, false, move |repo, p| repo.fetch(&name, p), cx);
                },
            )))
            .child(
                Button::new(("remote-edit", i))
                    .xsmall()
                    .label("Edit")
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, window, cx| this.edit_remote(edit.clone(), window, cx))),
            )
            .child(
                Button::new(("remote-menu", i))
                    .xsmall()
                    .ghost()
                    .icon(Octicon::KebabHorizontal)
                    .accessibility_label("More for this remote")
                    .disabled(busy)
                    .dropdown_menu(move |mut menu, _, _| {
                        // An address of its own for pushing stays, it was chosen on purpose.
                        if let Some(other) = other_protocol(&menu_of.url) {
                            let words = if other.starts_with("git@") { "Use SSH" } else { "Use HTTPS" };
                            let (view, name) = (view.clone(), menu_of.name.clone());
                            menu = menu.item(menu_item(words, Octicon::ArrowSwitch).on_click(move |_, _, cx| {
                                let (name, other) = (name.clone(), other.clone());
                                let _ = view.update(cx, |this, cx| {
                                    let change = move |repo: &git::Repo| repo.set_remote_url(&name, &other);
                                    this.run_mutation(BusyOp::Remote, false, change, cx);
                                });
                            }));
                        }
                        let (prune, remove) = (view.clone(), view.clone());
                        let (prune_name, remove_name) = (menu_of.name.clone(), menu_of.name.clone());
                        menu.item(menu_item("Forget branches that are gone…", Octicon::GitBranch).on_click(
                            move |_, window, cx| {
                                let name = prune_name.clone();
                                let _ = prune.update(cx, |this, cx| this.ask_to_prune(name, window, cx));
                            },
                        ))
                        .item(menu_item("Remove…", Octicon::Trash).on_click(
                            move |_, window, cx| {
                                let name = remove_name.clone();
                                let _ = remove.update(cx, |this, cx| this.confirm_remove_remote(name, window, cx));
                            },
                        ))
                    }),
            )
    }
}

/// "1 branch" or "3 branches".
pub(super) fn counted(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The first few names, and how many more there are.
pub(super) fn listed(names: &[String], most: usize) -> String {
    let shown = names.iter().take(most).map(String::as_str).collect::<Vec<_>>().join(", ");
    match names.len().saturating_sub(most) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

/// What the banner says after a remote or its old branches went away.
pub(super) fn gone_words(removed: &RemovedRemote, whole: bool) -> String {
    let branches = counted(removed.branches().len(), "branch", "branches");
    match whole {
        true => format!("Removed the remote {} with {branches}.", removed.name),
        false => format!("Forgot {branches} of {}.", removed.name),
    }
}
