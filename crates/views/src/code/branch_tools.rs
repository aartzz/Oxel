//! Making, renaming, deleting and restoring branches, from the page that lists them.

use gpui_kit::{prelude::*, *};
use sync::{
    Action,
    branches::{BranchChange, clean_name},
    code as wants,
};
use ui::{
    ActiveLook, Button, ButtonVariant, ButtonVariants, Disableable, DropdownMenu, Input, InputEvent, InputState,
    Octicon, WindowExt, color, menu_item,
};

use super::{refs::BranchesPage, short_sha};
use crate::{
    bits::{hstack, vstack},
    branch_rules::{self, Why},
    hub,
};

/// What a dialog about a name does with it.
#[derive(Clone)]
enum Making {
    /// A branch from another one, or from a commit.
    New,
    Rename(String),
}

struct BranchForm {
    account: u64,
    repo: String,
    base: String,
    /// The branches there are, and their commits.
    known: Vec<(String, String)>,
    making: Making,
    name: Entity<InputState>,
    source: Entity<InputState>,
    page: WeakEntity<BranchesPage>,
}

/// The commit that a branch's name or a full commit id stands for.
fn commit_of(known: &[(String, String)], source: &str) -> Option<String> {
    let source = source.trim();
    let branch = known.iter().find(|(name, _)| name == source).map(|(_, sha)| sha.clone());
    branch.or_else(|| wants::is_full_sha(source).then(|| source.to_lowercase()))
}

impl BranchForm {
    fn trouble(&self, cx: &App) -> Option<String> {
        let typed = self.name.read(cx).value();
        if typed.trim().is_empty() {
            return None;
        }
        let Some(name) = clean_name(&typed) else { return Some("Git doesn't allow this name.".into()) };
        let same = matches!(&self.making, Making::Rename(from) if *from == name);
        if !same && self.known.iter().any(|(known, _)| *known == name) {
            return Some(format!("There is a branch called {name} already."));
        }
        let source = self.source.read(cx).value();
        let new = matches!(self.making, Making::New);
        (new && !source.trim().is_empty() && commit_of(&self.known, &source).is_none())
            .then(|| "Start from the name of a branch, or from a commit's full id.".into())
    }

    fn change(&self, cx: &App) -> Option<BranchChange> {
        if self.trouble(cx).is_some() {
            return None;
        }
        let name = clean_name(&self.name.read(cx).value())?;
        match &self.making {
            Making::New => {
                let sha = commit_of(&self.known, &self.source.read(cx).value())?;
                Some(BranchChange::Create { name, sha })
            }
            Making::Rename(from) if *from == name => None,
            Making::Rename(from) => Some(BranchChange::Rename { from: from.clone(), to: name }),
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(change) = self.change(cx) else { return };
        window.close_dialog(cx);
        match change {
            BranchChange::Rename { from, to } if from == self.base => {
                let _ = self.page.update(cx, |page, cx| page.rename_default(to, cx));
            }
            change => {
                let action = Action::Branch { repo: self.repo.clone(), base: self.base.clone(), change };
                let _ = hub(cx).read(cx).engine.act(self.account, action);
            }
        }
    }
}

impl Render for BranchForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let label = |text: &'static str| div().font_weight(FontWeight::SEMIBOLD).child(text);
        let (new, ready) = (matches!(self.making, Making::New), self.change(cx).is_some());
        let typed = self.name.read(cx).value().to_string();
        let cleaned = clean_name(&typed).filter(|name| *name != typed).map(|name| format!("It will be called {name}."));
        let note = |text: String, hex| div().text_size(px(12.)).text_color(color(hex)).child(text);
        let notes = match self.trouble(cx) {
            Some(why) => Some(note(why, p.fg_danger)),
            None => cleaned.map(|text| note(text, p.fg_muted)),
        };
        let default = matches!(&self.making, Making::Rename(from) if *from == self.base);
        let about = match default {
            true => {
                "This is the default branch, for everyone who works here. Open pull requests and links on github.com \
                 move to the new name. Clones, scripts and workflows that name it need a change by hand."
            }
            false => {
                "Open pull requests move to the new name. Clones on people's computers keep the old one until they \
                 fetch."
            }
        };
        vstack(16.)
            .py(px(8.))
            .child(vstack(6.).child(label("Name")).child(Input::new(&self.name).aria_label("Name")).children(notes))
            .when(new, |d| {
                d.child(
                    vstack(6.)
                        .child(label("From"))
                        .child(Input::new(&self.source).aria_label("From"))
                        .child(note("A branch, or the full id of a commit".into(), p.fg_muted)),
                )
            })
            .when(!new, |d| d.child(note(about.into(), p.fg_muted)))
            .child(
                hstack(8.)
                    .justify_end()
                    .child(Button::new("cancel").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
                    .child(
                        Button::new("make-branch")
                            .primary()
                            .label(if new { "Create branch" } else { "Rename branch" })
                            .disabled(!ready)
                            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                    ),
            )
    }
}

impl BranchesPage {
    /// Whether the user may push here at all.
    pub(super) fn may_change(&self, cx: &App) -> bool {
        let archived = hub(cx).read(cx).repo_head(self.account, &self.repo).is_some_and(|head| head.is_archived);
        !archived && self.repo_info.as_ref().is_some_and(|repo| repo.permissions.push)
    }

    fn open_form(&self, making: Making, source: String, window: &mut Window, cx: &mut Context<Self>) {
        let (title, first) = match &making {
            Making::New => ("New branch".to_string(), String::new()),
            Making::Rename(from) => (format!("Rename {from}"), from.clone()),
        };
        let sha = |b: &github::code::GqlBranch| b.target.as_ref().map(|t| t.oid.clone()).unwrap_or_default();
        let known = self.branches.iter().map(|b| (b.name.clone(), sha(b))).collect();
        let (account, repo, base) = (self.account, self.repo.clone(), self.default_branch.clone());
        let page = cx.weak_entity();
        let form =
            cx.new(|cx| {
                let name = cx.new(|cx| InputState::new(window, cx).default_value(first).placeholder("feature/name"));
                let source = cx.new(|cx| InputState::new(window, cx).default_value(source));
                for field in [&name, &source] {
                    cx.subscribe_in(field, window, |this: &mut BranchForm, _, event: &InputEvent, window, cx| {
                        match event {
                            InputEvent::Change => cx.notify(),
                            InputEvent::PressEnter { .. } => this.submit(window, cx),
                            _ => {}
                        }
                    })
                    .detach();
                }
                BranchForm { account, repo, base, known, making, name, source, page }
            });
        let name = form.read(cx).name.clone();
        window.open_dialog(cx, move |dialog, _, _| dialog.title(title.clone()).w(px(480.)).child(form.clone()));
        // The dialog takes the focus first.
        window.defer(cx, move |window, cx| name.focus_handle(cx).focus(window, cx));
    }

    fn change_branch(&mut self, change: BranchChange, cx: &mut Context<Self>) {
        match &change {
            BranchChange::Delete { name, sha } => self.deleted.push((name.clone(), sha.clone())),
            BranchChange::Create { name, .. } => self.deleted.retain(|(gone, _)| gone != name),
            BranchChange::Rename { .. } => {}
        }
        let action = Action::Branch { repo: self.repo.clone(), base: self.default_branch.clone(), change };
        let _ = hub(cx).read(cx).engine.act(self.account, action);
        cx.notify();
    }

    fn ask_to_delete(&self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(branch) = self.branches.iter().find(|b| b.name == name) else { return };
        let Some(sha) = branch.target.as_ref().map(|t| t.oid.clone()) else { return };
        let ahead = branch.compare.as_ref().map_or(0, |c| c.behind_by);
        let open = branch.associated_pull_requests.nodes.iter().find(|pr| pr.state == "OPEN").map(|pr| pr.number);
        let mut about = match ahead {
            0 => format!("All of its commits are in {}.", self.default_branch),
            1 => format!("It has 1 commit that isn't in {}.", self.default_branch),
            n => format!("It has {n} commits that aren't in {}.", self.default_branch),
        };
        if let Some(number) = open {
            about.push_str(&format!(" Pull request #{number} closes with it."));
        }
        about.push_str(" You can restore it while this page is open.");
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (view, name, sha) = (view.clone(), name.clone(), sha.clone());
            dialog
                .title(format!("Delete {name}?"))
                .description(about.clone())
                .show_cancel(true)
                .ok_text("Delete branch")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let change = BranchChange::Delete { name: name.clone(), sha: sha.clone() };
                    let _ = view.update(cx, |this, cx| this.change_branch(change, cx));
                    true
                })
        });
    }

    pub(super) fn new_branch_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        Button::new("new-branch").primary().label("New branch").on_click(cx.listener(|this, _, window, cx| {
            this.open_form(Making::New, this.default_branch.clone(), window, cx);
        }))
    }

    /// The menu at the end of a branch's row.
    pub(super) fn branch_menu(&self, name: &str, index: usize, view: WeakEntity<Self>) -> impl IntoElement + use<> {
        let default = name == self.default_branch;
        // GitHub lets only admins rename the default branch, and nobody delete it.
        let admin = self.repo_info.as_ref().is_some_and(|repo| repo.permissions.admin);
        let can_rename = if default { admin } else { !self.protected.contains(name) };
        let name = name.to_string();
        Button::new(("branch-more", index))
            .small()
            .ghost()
            .icon(Octicon::KebabHorizontal)
            .accessibility_label(format!("More for {name}"))
            .dropdown_menu(move |menu, _, _| {
                type Run = fn(&mut BranchesPage, String, &mut Window, &mut Context<BranchesPage>);
                let item = |title: &'static str, icon, run: Run| {
                    let (view, name) = (view.clone(), name.clone());
                    menu_item(title, icon).on_click(move |_, window, cx| {
                        let _ = view.update(cx, |this, cx| run(this, name.clone(), window, cx));
                    })
                };
                let text = name.clone();
                let copy = menu_item("Copy name", Octicon::Copy)
                    .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())));
                let menu = menu.item(copy).item(item(
                    "New branch from this…",
                    Octicon::GitBranch,
                    |this, name, window, cx| {
                        this.open_form(Making::New, name, window, cx);
                    },
                ));
                let menu = menu.item(item("Why can't I push?", Octicon::ShieldLock, |this, name, window, cx| {
                    branch_rules::open(this.account, &this.repo, &name, Why::Push(vec![]), window, cx)
                }));
                if !can_rename {
                    return menu;
                }
                let menu = menu.item(item("Rename…", Octicon::Pencil, |this, name, window, cx| {
                    this.open_form(Making::Rename(name), String::new(), window, cx);
                }));
                if default {
                    return menu;
                }
                menu.separator().item(item("Delete…", Octicon::Trash, |this, name, window, cx| {
                    this.ask_to_delete(name, window, cx)
                }))
            })
    }

    /// Branches deleted since the page was opened, which can come back.
    pub(super) fn deleted_rows(&self, cx: &mut Context<Self>) -> Vec<Div> {
        let p = cx.palette();
        // One that GitHub refused to delete is back in the list.
        let gone = |name: &str| !self.branches.iter().any(|b| b.name == name);
        let rows = self.deleted.iter().enumerate().filter(|(_, (name, _))| gone(name)).map(|(i, (name, sha))| {
            let back = BranchChange::Create { name: name.clone(), sha: sha.clone() };
            hstack(12.)
                .w_full()
                .px(px(16.))
                .h(px(44.))
                .border_b_1()
                .border_color(color(p.border_muted))
                .child(div().line_through().text_color(color(p.fg_muted)).child(name.clone()))
                .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(format!("at {}", short_sha(sha))))
                .child(div().flex_1())
                .child(
                    Button::new(("restore-branch", i))
                        .small()
                        .label("Restore")
                        .on_click(cx.listener(move |this, _, _, cx| this.change_branch(back.clone(), cx))),
                )
        });
        rows.collect()
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::{super::testing, *};

    const SHA: &str = "a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2";

    #[test]
    fn a_branch_starts_from_a_name_or_a_full_id() {
        let known = [("main".to_string(), SHA.to_string())];
        assert_eq!(commit_of(&known, " main "), Some(SHA.into()));
        assert_eq!(commit_of(&known, &SHA.to_uppercase()), Some(SHA.into()));
        assert_eq!(commit_of(&known, "a1b2c3d"), None);
    }

    #[gpui_kit::test]
    fn a_deleted_branch_is_offered_back(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        testing::install(dir.path(), cx);
        let window = cx.add_window(|window, cx| BranchesPage::new(1, "acme/rocket".into(), window, cx));
        window
            .update(cx, |page, _, cx| {
                page.default_branch = "main".into();
                page.change_branch(BranchChange::Delete { name: "old".into(), sha: SHA.into() }, cx);
                assert_eq!(page.deleted, [("old".to_string(), SHA.to_string())]);
                page.change_branch(BranchChange::Create { name: "old".into(), sha: SHA.into() }, cx);
                assert!(page.deleted.is_empty());
                assert_eq!(hub(cx).read(cx).store.outbox(Some(1)).unwrap().len(), 2);
            })
            .unwrap();
    }
}
