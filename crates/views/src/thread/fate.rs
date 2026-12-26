//! Deleting an issue and moving it to another repository: the dialog, and what a tab says after it.
//!
//! Only a click on the button does it, and Return does nothing. It is sent once. How that went shows
//! on the page, also after a restart.

use github::models::Repository;
use gpui_kit::{prelude::*, *};
use store::{Change, OutboxEntry};
use sync::{
    Priority,
    issue_fate::{self, IssueFate, UNKNOWN},
    profile,
};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, DropdownMenu, Input, InputEvent, InputState, Octicon,
    PopupMenuItem, WindowExt, color, octicon,
};

use super::{FRESH, Subject, ThreadPage};
use crate::{
    Gap, Route,
    bits::{hstack, strong, vstack},
    hub,
    hub::IssueMoved,
    leave, outside,
    repos::{small_note, trouble},
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Ask {
    Delete,
    Transfer,
}

struct Decide {
    subject: Subject,
    id: String,
    ask: Ask,
    /// The issue's number to delete it, or words to find the repository.
    typed: Entity<InputState>,
    chosen: Option<Repository>,
}

/// Where an issue may go: GitHub keeps it with the same owner, and private ones private.
fn places(all: &[Repository], from: &str) -> Vec<Repository> {
    let owner = |name: &str| name.split('/').next().unwrap_or_default().to_lowercase();
    let private = all.iter().any(|r| r.full_name.eq_ignore_ascii_case(from) && r.private);
    let fits = |r: &&Repository| {
        !r.full_name.eq_ignore_ascii_case(from)
            && owner(&r.full_name) == owner(from)
            && !r.archived
            && !r.node_id.is_empty()
            && r.has_issues != Some(false)
            && r.permissions.push
            && (r.private || !private)
    };
    all.iter().filter(fits).cloned().collect()
}

fn is_number(typed: &str, number: u64) -> bool {
    let typed = typed.trim();
    typed.strip_prefix('#').unwrap_or(typed) == number.to_string()
}

impl Decide {
    fn new(subject: Subject, id: String, ask: Ask, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hint = match ask {
            Ask::Delete => subject.number.to_string(),
            Ask::Transfer => "Find a repository".into(),
        };
        let typed = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        cx.subscribe(&typed, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        typed.update(cx, |input, cx| input.focus(window, cx));
        if ask == Ask::Transfer {
            let hub = hub(cx).clone();
            cx.subscribe(&hub, |_, _, change: &Change, cx| {
                if matches!(change, Change::Page(_, key) if *key == profile::my_repos().key()) {
                    cx.notify();
                }
            })
            .detach();
            hub.read(cx).engine.want(subject.account, profile::my_repos(), Priority::Now, FRESH);
        }
        Self { subject, id, ask, typed, chosen: None }
    }

    fn fate(&self, cx: &App) -> Option<IssueFate> {
        let id = self.id.clone();
        match self.ask {
            Ask::Delete => {
                is_number(&self.typed.read(cx).value(), self.subject.number).then_some(IssueFate::Delete { id })
            }
            Ask::Transfer => {
                let to = self.chosen.as_ref()?;
                Some(IssueFate::Transfer { id, to: to.full_name.clone(), to_id: to.node_id.clone() })
            }
        }
    }

    fn go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(fate) = self.fate(cx) else { return };
        let Subject { account, repo, number, .. } = &self.subject;
        let _ = hub(cx).read(cx).engine.decide_issue(*account, repo, *number, fate);
        window.close_dialog(cx);
    }

    fn list(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let words = self.typed.read(cx).value().trim().to_lowercase();
        let Some(all) = hub(cx).read(cx).my_repos(self.subject.account) else {
            return hstack(8.).child(ui::Spinner::new()).child("Loading your repositories").into_any_element();
        };
        let mut found = places(&all, &self.subject.repo);
        found.retain(|r| r.full_name.to_lowercase().contains(&words));
        if found.is_empty() {
            return small_note(
                "None of your repositories fits. It needs the same owner, and you have to be able to write there.",
                cx,
            )
            .into_any_element();
        }
        let rows = found.into_iter().enumerate().map(|(i, repo)| {
            let chosen = self.chosen.as_ref().is_some_and(|c| c.node_id == repo.node_id);
            let icon = if repo.private { Octicon::Lock } else { Octicon::Repo };
            hstack(8.)
                .id(("place", i))
                .role(Role::Button)
                .aria_label(repo.full_name.clone())
                .px(px(12.))
                .py(px(6.))
                .cursor_pointer()
                .when(chosen, |d| d.bg(color(p.bg_accent_muted)))
                .when(!chosen, |d| d.hover(|s| s.bg(color(p.bg_muted))))
                .child(octicon(icon, p.fg_muted))
                .child(div().flex_1().min_w_0().truncate().child(repo.full_name.clone()))
                .children(chosen.then(|| octicon(Octicon::Check, p.fg_accent)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.chosen = Some(repo.clone());
                    cx.notify();
                }))
        });
        let rows: Vec<_> = rows.collect();
        let list = div().id("places").max_h(px(200.)).overflow_y_scroll().rounded(px(6.)).border_1();
        list.border_color(color(p.border_default)).children(rows).into_any_element()
    }
}

impl Render for Decide {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Subject { repo, number, .. } = &self.subject;
        let costs: &[&str] = match self.ask {
            Ask::Delete => &[
                "Its text, all comments and its history go, for everyone.",
                "Links to it stop working.",
                "This can't be undone, not by GitHub either.",
            ],
            Ask::Transfer => &[
                "It gets a new number. The old address leads to the new one.",
                "Comments stay. Labels that are missing there are made.",
                "A milestone is lost unless one of the same name is there. The type, fields and projects may be lost too.",
                "People who can't see the other repository can't see the issue any more.",
                "Moving it back doesn't bring back what was lost.",
            ],
        };
        let costs =
            costs.iter().map(|cost| hstack(8.).items_start().child("•").child(div().flex_1().min_w_0().child(*cost)));
        let costs = vstack(6.).children(costs);
        let body = vstack(16.).py(px(8.));
        let (body, label) = match self.ask {
            Ask::Delete => {
                let words = hstack(4.).flex_wrap().child("Type").child(strong(number.to_string())).child("to confirm");
                let field = Input::new(&self.typed).aria_label("Number of the issue");
                (body.child(costs).child(vstack(6.).child(words).child(field)), "Delete issue")
            }
            Ask::Transfer => {
                let field = Input::new(&self.typed).aria_label("Find a repository");
                let list = self.list(cx);
                let question = self.chosen.as_ref().map(|to| {
                    let words = format!("Transfer #{number} from {repo} to {}?", to.full_name);
                    strong(words)
                });
                let body = body.child(vstack(8.).child(field).child(list)).child(costs).children(question);
                (body, "Transfer issue")
            }
        };
        let no = Button::new("fate-cancel").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx));
        let yes = Button::new("fate-do").danger().label(label).disabled(self.fate(cx).is_none());
        let yes = yes.on_click(cx.listener(|this, _, window, cx| this.go(window, cx)));
        body.child(hstack(8.).justify_end().child(no).child(yes))
    }
}

impl ThreadPage {
    /// The "…" of an issue, if there is anything in it for this person.
    pub(super) fn issue_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let may_delete = self.model.links.as_ref().is_some_and(|links| links.viewer_can_delete);
        let may_move = self.can_write();
        let known = self.model.issue.as_ref().is_some_and(|issue| !issue.node_id.is_empty());
        if self.subject.is_pull || !known || self.model.leaving.is_some() || !(may_delete || may_move) {
            return None;
        }
        let view = cx.weak_entity();
        let item = move |label: &'static str, ask: Ask| {
            let view = view.clone();
            PopupMenuItem::new(label).on_click(move |_, window, cx| {
                let _ = view.update(cx, |this, cx| this.ask_fate(ask, window, cx));
            })
        };
        let page = format!("https://github.com/{}/issues/{}", self.subject.repo, self.subject.number);
        let button = Button::new("issue-menu").small().icon(Octicon::KebabHorizontal).accessibility_label("More");
        Some(
            button
                .dropdown_menu(move |menu, _, _| {
                    let url = page.clone();
                    // GitHub's API can't do this one.
                    let convert = PopupMenuItem::new("Convert to discussion on github.com…")
                        .on_click(move |_, _, cx| leave(&url, Gap::SamePage, cx));
                    let menu =
                        if may_move { menu.item(item("Transfer issue…", Ask::Transfer)).item(convert) } else { menu };
                    if may_delete { menu.item(item("Delete issue…", Ask::Delete).danger()) } else { menu }
                })
                .into_any_element(),
        )
    }

    pub(super) fn ask_fate(&mut self, ask: Ask, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.model.issue.as_ref().map(|issue| issue.node_id.clone()) else { return };
        let number = self.subject.number;
        let title = match ask {
            Ask::Delete => format!("Delete issue #{number}"),
            Ask::Transfer => format!("Transfer issue #{number}"),
        };
        let subject = self.subject.clone();
        let view = cx.new(|cx| Decide::new(subject, id, ask, window, cx));
        window.open_dialog(cx, move |dialog, _, _| {
            // Return in a field confirms a dialog, which has to do nothing here.
            let dialog = dialog.on_ok(|_, _, _| false).overlay_closable(false);
            dialog.title(title.clone()).w(px(540.)).child(view.clone())
        });
    }

    /// Looks whether the issue is gone or somewhere else, and lets the tabs follow.
    pub(super) fn check_left(&mut self, cx: &mut Context<Self>) {
        let Subject { repo, number, .. } = &self.subject;
        let left = issue_fate::left(&hub(cx).read(cx).store, repo, *number);
        // A repository made anew under the same name counts from 1 again.
        let other = |id: &str| self.model.issue.as_ref().is_some_and(|i| !i.node_id.is_empty() && i.node_id != id);
        let left = left.filter(|left| !other(&left.id));
        if self.left == left {
            return;
        }
        if let Some(to) = left.as_ref().and_then(|left| left.to.clone()) {
            let moved = IssueMoved { from: (repo.clone(), *number), to: (to.repo, to.number) };
            hub(cx).clone().update(cx, |_, cx| cx.emit(moved));
        }
        self.left = left;
        cx.notify();
    }

    /// The whole page once the issue isn't here any more.
    pub(super) fn gone(&self, cx: &App) -> Option<AnyElement> {
        let left = self.left.as_ref()?;
        let p = cx.palette();
        let (account, number) = (self.subject.account, self.subject.number);
        let (words, label, route) = match &left.to {
            None => {
                let repo = self.subject.repo.clone();
                (format!("Issue #{number} of {repo} was deleted."), "Go to the repository", Route::Repo(repo))
            }
            Some(to) => {
                let route = Route::Issue { repo: to.repo.clone(), number: to.number };
                (format!("This issue is {} #{} now.", to.repo, to.number), "Go there", route)
            }
        };
        let go = Button::new("gone-go").label(label).on_click(move |_, _, cx| {
            let route = route.clone();
            hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, false, cx));
        });
        let words = div().max_w(px(520.)).text_center().child(words);
        let page = vstack(12.).items_center().child(octicon(Octicon::Trash, p.fg_muted).size(px(24.)));
        Some(
            div()
                .id("thread")
                .track_focus(&self.focus)
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(color(p.bg_default))
                .child(page.child(words).child(go))
                .into_any_element(),
        )
    }

    /// While it's on its way.
    pub(super) fn leaving(&self, cx: &App) -> Option<Div> {
        let p = cx.palette();
        let words = match (&self.model.leaving, self.model.converting.first()) {
            (Some(IssueFate::Delete { .. }), _) => "Deleting this issue…".to_string(),
            (Some(IssueFate::Transfer { to, .. }), _) => format!("Transferring this issue to {to}…"),
            (None, Some(title)) => format!("Making a sub-issue of “{title}”…"),
            (None, None) => return None,
        };
        let line = hstack(8.).py(px(8.)).text_color(color(p.fg_muted));
        Some(line.child(ui::Spinner::new()).child(words))
    }

    /// What became of it, if that isn't good. There is no way to send it again from here.
    pub(super) fn fate_refused(&self, entry: &OutboxEntry, cx: &mut Context<Self>) -> Option<Div> {
        let (repo, number, fate) = issue_fate::of(entry)?;
        let error = entry.error.as_deref().unwrap_or_default();
        let what = match fate {
            IssueFate::Delete { .. } => "delete this issue".to_string(),
            IssueFate::Transfer { to, .. } => format!("transfer this issue to {to}"),
        };
        let words = match error == UNKNOWN {
            true => format!("Oxel tried to {what}. {UNKNOWN}. Look on GitHub before you try again."),
            false => format!("Oxel couldn't {what}: {}.", crate::refused::why(error)),
        };
        let away = entry.clone();
        let look = (error == UNKNOWN).then(|| {
            let url = format!("https://github.com/{repo}/issues/{number}");
            outside("fate-look", "Look on GitHub", Gap::SamePage, url).small()
        });
        let discard = Button::new(("discard", entry.id as u64)).small().label("Dismiss");
        let discard = discard.on_click(cx.listener(move |this, _, _, cx| this.discard(&away, cx)));
        Some(vstack(8.).child(trouble(words, cx)).child(hstack(8.).children(look).child(discard)))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn only_the_number_confirms() {
        assert!(is_number("38", 38) && is_number(" #38 ", 38));
        assert!(!is_number("", 38) && !is_number("3", 38) && !is_number("##38", 38) && !is_number("038", 38));
    }

    #[test]
    fn places_have_the_same_owner_and_keep_private_things_private() {
        let repo = |name: &str, private: bool, push: bool| {
            let mut repo = Repository { full_name: name.into(), node_id: name.into(), private, ..Default::default() };
            repo.permissions.push = push;
            repo
        };
        let all = [
            repo("acme/a", true, true),
            repo("acme/open", false, true),
            repo("Acme/closed", true, true),
            repo("acme/read-only", true, false),
            repo("other/b", true, true),
        ];
        let names = |from| places(&all, from).into_iter().map(|r| r.full_name).collect::<Vec<_>>();
        assert_eq!(names("acme/a"), ["Acme/closed"]);
        assert_eq!(names("acme/open"), ["acme/a", "Acme/closed"]);
    }
}
