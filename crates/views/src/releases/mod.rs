//! Releases: the list, one of them with its files, and the form that writes them.

mod edit;
pub(crate) mod files;
mod list;

pub use edit::EditReleasePage;
pub use files::on_the_way;
use github::models::Repository;
use gpui_kit::{prelude::*, *};
pub use list::ReleasesPage;
use sync::{Action, code, releases::ReleaseChange};
use ui::{ActiveLook, Button, ButtonVariants, Input, InputState, WindowExt, color};

use crate::{
    bits::{hstack, vstack},
    hub,
    repos::field_label,
};

/// Whether the user may change releases and tags there.
pub fn can_write(account: u64, repo: &str, cx: &App) -> bool {
    let saved = hub(cx).read(cx).saved::<Repository>(account, &code::repository(repo));
    saved.is_some_and(|r| r.permissions.push)
}

pub fn act(account: u64, repo: &str, change: ReleaseChange, cx: &App) {
    let _ = hub(cx).read(cx).engine.act(account, Action::Release { repo: repo.into(), change });
}

/// Asks with a text and one or two ways to go on.
pub fn ask(
    title: String,
    text: String,
    ways: Vec<(&'static str, ReleaseChange)>,
    place: (u64, String),
    window: &mut Window,
    cx: &mut App,
) {
    ask_checked(title, text, ways, place, window, cx, |_, _| true);
}

fn ask_checked(
    title: String,
    text: String,
    ways: Vec<(&'static str, ReleaseChange)>,
    place: (u64, String),
    window: &mut Window,
    cx: &mut App,
    check: impl Fn(&mut Window, &mut App) -> bool + 'static,
) {
    let check = std::rc::Rc::new(check);
    window.open_dialog(cx, move |dialog, _, cx| {
        let (account, repo) = place.clone();
        let buttons = ways.iter().enumerate().map(|(i, (label, change))| {
            let check = check.clone();
            let (repo, change) = (repo.clone(), change.clone());
            Button::new(("way", i)).danger().label(*label).on_click(move |_, window, cx| {
                window.close_dialog(cx);
                if check(window, cx) {
                    act(account, &repo, change.clone(), cx);
                }
            })
        });
        let buttons = hstack(8.)
            .justify_end()
            .child(Button::new("stay").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
            .children(buttons);
        let text = div().text_color(color(cx.palette().fg_default)).child(text.clone());
        dialog.title(title.clone()).w(px(480.)).child(vstack(20.).py(px(8.)).child(text).child(buttons))
    });
}

/// One line of a dialog with fields: what it's called, a hint, and what is in it at first.
pub struct Field {
    pub label: &'static str,
    pub hint: &'static str,
    pub value: String,
}

/// Asks for a few short texts. `go` says what is wrong with them, or closes the dialog with `None`.
pub fn ask_for(
    title: &'static str,
    ok: &'static str,
    fields: Vec<Field>,
    go: impl Fn(&[String], &mut App) -> Option<&'static str> + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let inputs: Vec<Entity<InputState>> = fields
        .iter()
        .map(|f| cx.new(|cx| InputState::new(window, cx).placeholder(f.hint).default_value(f.value.clone())))
        .collect();
    let first = inputs[0].clone();
    let wrong = cx.new(|_| None::<&'static str>);
    let go = std::rc::Rc::new(go);
    window.open_dialog(cx, move |dialog, _, cx| {
        let rows = fields.iter().zip(&inputs).map(|(field, input)| {
            vstack(6.).child(field_label(field.label, false, cx)).child(Input::new(input).aria_label(field.label))
        });
        let submit = {
            let (go, inputs, wrong) = (go.clone(), inputs.clone(), wrong.clone());
            move |window: &mut Window, cx: &mut App| {
                let values: Vec<_> = inputs.iter().map(|i| i.read(cx).value().trim().to_string()).collect();
                let why = go(&values, cx);
                if why.is_none() {
                    window.close_dialog(cx);
                }
                wrong.update(cx, |wrong, _| *wrong = why);
                window.refresh();
            }
        };
        let danger = color(cx.palette().fg_danger);
        let buttons = hstack(8.)
            .justify_end()
            .child(Button::new("stay").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
            .child(Button::new("go").primary().label(ok).on_click(move |_, window, cx| submit(window, cx)));
        let inner = vstack(16.)
            .py(px(8.))
            .children(rows)
            .children(wrong.read(cx).map(|why| div().text_color(danger).child(why)))
            .child(buttons);
        dialog.title(title).w(px(480.)).child(inner)
    });
    window.defer(cx, move |window, cx| first.update(cx, |input, cx| input.focus(window, cx)));
}

/// Asks what the new tag is called and where it goes.
pub fn new_tag(account: u64, repo: String, window: &mut Window, cx: &mut App) {
    let saved = hub(cx).read(cx).saved::<Repository>(account, &code::repository(&repo));
    let branch = saved.map(|r| r.default_branch.clone()).unwrap_or_default();
    let fields = vec![
        Field { label: "Tag", hint: "v1.0.0", value: String::new() },
        Field { label: "Branch or commit", hint: "main", value: branch },
        Field { label: "Message", hint: "Optional. With one, git remembers who made the tag.", value: String::new() },
    ];
    let go = move |values: &[String], cx: &mut App| {
        let [tag, target, message] = values else { return None };
        if !sync::releases::is_tag_name(tag) {
            return Some("Git doesn't take this name for a tag.");
        }
        if target.is_empty() {
            return Some("Name a branch or a commit.");
        }
        let change = ReleaseChange::CreateTag { tag: tag.clone(), target: target.clone(), message: message.clone() };
        act(account, &repo, change, cx);
        None
    };
    ask_for("New tag", "Create tag", fields, go, window, cx);
}
