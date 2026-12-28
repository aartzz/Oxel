//! Default shortcuts in dispatch order.
use std::collections::HashMap;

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
    let keys = shortcut_rules::for_this_system(keys);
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

/// Shortcuts bound outside the customizable table (local git client).
pub fn fixed() -> Vec<Key> {
    local::fixed_keys()
}

pub fn bind_keys(cx: &mut App) {
    bind_keys_filtered(cx, |_| true);
}

pub fn bind_keys_filtered(cx: &mut App, mut keep: impl FnMut(&Key) -> bool) {
    let [before, after] = groups();
    cx.bind_keys(before.into_iter().filter(|k| keep(k)).map(|key| key.binding));
    local::bind_keys(cx);
    cx.bind_keys(after.into_iter().filter(|k| keep(k)).map(|key| key.binding));
}

/// Returns the refresh action handled by the currently focused page, if any.
pub fn page_refresh_action(window: &Window, cx: &App) -> Option<Box<dyn Action>> {
    let candidates: [Box<dyn Action>; 16] = [
        Box::new(issue_document::Refresh),
        Box::new(inbox::Refresh),
        Box::new(thread::Refresh),
        Box::new(search::Refresh),
        Box::new(find_all::Refresh),
        Box::new(code::Refresh),
        Box::new(actions::Refresh),
        Box::new(agents::Refresh),
        Box::new(milestones::Refresh),
        Box::new(labels::Refresh),
        Box::new(local::RefreshRepo),
        Box::new(profile::Refresh),
        Box::new(project::Refresh),
        Box::new(home::Refresh),
        Box::new(gists::Refresh),
        Box::new(drafts_page::Refresh),
    ];
    candidates.into_iter().find(|action| window.is_action_available(action.as_ref(), cx))
}

/// Returns the page-specific search or filter action handled by the currently focused page, if any.
pub fn page_find_action(window: &Window, cx: &App) -> Option<Box<dyn Action>> {
    let candidates: [Box<dyn Action>; 7] = [
        Box::new(inbox::Search),
        Box::new(search::FocusSearch),
        Box::new(find_all::FocusSearch),
        Box::new(profile::Filter),
        Box::new(project::FocusFilter),
        Box::new(history::FocusFilter),
        Box::new(settings_page::FocusSearch),
    ];
    candidates.into_iter().find(|action| window.is_action_available(action.as_ref(), cx))
}

/// A wrong or unknown entry in `[keys]` of the settings file, with its line number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyProblem {
    pub line: usize,
    pub keys: String,
    pub action: String,
    pub message: String,
}

/// The defaults, fixed non-editable shortcuts, active overrides, invalid entries, and live formatted keys.
pub struct Shortcuts {
    pub defaults: Vec<Key>,
    pub fixed: Vec<Key>,
    pub mine: Vec<(String, KeyBinding)>,
    pub problems: Vec<KeyProblem>,
    pub active: HashMap<String, String>,
}
impl Global for Shortcuts {}

/// Active formatted shortcut (e.g. `"⌘K"`) for an action name, if currently bound.
pub fn shortcut_for(action: &str, cx: &App) -> Option<String> {
    cx.try_global::<Shortcuts>().and_then(|s| s.active.get(action).cloned())
}

/// Active formatted shortcut for a palette page action, matching its default key or action name.
pub fn shortcut_for_page_action(name: &str, default_keys: Option<&str>, cx: &App) -> Option<String> {
    if let Some(shortcuts) = cx.try_global::<Shortcuts>()
        && let Some(def) = default_keys
    {
        let elsewhere = (!cfg!(target_os = "macos")).then(|| crate::shortcut_rules::with_ctrl(def));
        let norm = crate::shortcut_rules::normalize_chord(elsewhere.as_deref().unwrap_or(def));
        if let Some(entry) = shortcuts
            .defaults
            .iter()
            .find(|k| crate::shortcut_rules::normalize_chord(k.keys) == norm && k.name.eq_ignore_ascii_case(name))
            .or_else(|| shortcuts.defaults.iter().find(|k| k.name.eq_ignore_ascii_case(name)))
        {
            return shortcuts.active.get(entry.binding.action().name()).cloned();
        }
    }
    default_keys.map(|keys| match cfg!(target_os = "macos") {
        true => crate::shortcut_rules::format_chord(keys),
        false => crate::shortcut_rules::format_chord(&crate::shortcut_rules::with_ctrl(keys)),
    })
}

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
