//! Default shortcuts in dispatch order.
use crate::*;
use gpui_kit::{component::kbd::Kbd, prelude::*, *};

pub struct Key {
    pub binding: KeyBinding,
    pub keys: &'static str,
    pub context: Option<&'static str>,
    pub name: &'static str,
    pub section: &'static str,
}

pub fn key(
    keys: &'static str,
    action: impl Action,
    context: Option<&'static str>,
    name: &'static str,
    section: &'static str,
) -> Key {
    Key { binding: KeyBinding::new(keys, action, context), keys, context, name, section }
}

/// Before and after those of `local`, which binds its own.
fn groups() -> [Vec<Key>; 2] {
    let before = [
        issue_document::keys(),
        inbox::keys(),
        thread::keys(),
        search::keys(),
        many::keys(),
        thread::peek::keys(),
        code::keys(),
        actions::keys(),
        agents::keys(),
        editor::keys(),
        create::keys(),
        milestones::keys(),
        labels::keys(),
    ];
    let after = [
        profile::keys(),
        project::keys(),
        home::keys(),
        settings_page::keys(),
        picker::keys(),
        repos::keys(),
        files::keys(),
        gists::keys(),
        drafts_page::keys(),
        history::keys(),
        rules_page::keys(),
        // Last, so that its Esc wins over those of the pages.
        find::keys(),
    ];
    [before.into_iter().flatten().collect(), after.into_iter().flatten().collect()]
}

pub fn table() -> Vec<Key> {
    groups().into_iter().flatten().collect()
}

pub fn bind_keys(cx: &mut App) {
    let [before, after] = groups();
    cx.bind_keys(before.into_iter().map(|key| key.binding));
    local::bind_keys(cx);
    cx.bind_keys(after.into_iter().map(|key| key.binding));
}

/// The defaults, and what the user's settings file adds: what it does, and the keys.
pub struct Shortcuts(pub Vec<Key>, pub Vec<(String, KeyBinding)>);
impl Global for Shortcuts {}

pub fn row(name: String, binding: &KeyBinding) -> Stateful<Div> {
    let strokes = binding.keystrokes();
    let label = strokes.iter().map(|s| Kbd::format(s.inner())).collect::<Vec<_>>().join(" ");
    bits::hstack(6.)
        .justify_between()
        .id(SharedString::from(format!("{}-{label}-{:?}", binding.action().name(), binding.predicate())))
        .role(Role::ListItem)
        .aria_label(format!("{name}, {label}"))
        .child(name)
        .child(bits::hstack(4.).children(strokes.iter().map(|s| Kbd::new(s.inner().clone()))))
}
