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
        find_all::keys(),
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

gpui_kit::actions!(list_navigation, [FirstRow, LastRow]);

pub(crate) enum Movement {
    First,
    Last,
    Step(isize),
}

impl Movement {
    pub fn index(self, selected: Option<usize>, count: usize) -> Option<usize> {
        let last = count.checked_sub(1)?;
        Some(match self {
            Self::First => 0,
            Self::Last => last,
            Self::Step(delta) => selected.map_or(0, |i| i.saturating_add_signed(delta).min(last)),
        })
    }
}

#[cfg(test)]
mod navigation_tests {
    use super::Movement::*;
    #[test]
    fn bounds_and_initial_position() {
        assert_eq!(Last.index(None, 0), None);
        assert_eq!(Last.index(None, 3), Some(2));
        assert_eq!(First.index(Some(2), 3), Some(0));
        assert_eq!(Step(-1).index(Some(0), 3), Some(0));
        assert_eq!(Step(1).index(None, 3), Some(0));
        assert_eq!(Step(1).index(Some(9), 3), Some(2));
    }
}
