//! Keyboard shortcuts and the menu bar.

use crate::workspace::*;
use gpui_kit::{prelude::*, *};
use settings::Settings;
use views::keys::{Key, Shortcuts, key};
#[cfg(test)]
mod tests;

const NAVIGATION: &str = "Oxel && !Input";

fn table(voice_over: bool) -> Vec<Key> {
    let mut keys = vec![
        key("cmd-q", Quit, None, "Quit", "Window"),
        key("cmd-h", Hide, None, "Hide", "Window"),
        key("alt-cmd-h", HideOthers, None, "Hide others", "Window"),
        key("cmd-m", Minimize, None, "Minimize", "Window"),
        key("cmd-t", NewTab, None, "New tab", "Window"),
        key("cmd-w", CloseTab, None, "Close tab", "Window"),
        key("cmd-shift-w", CloseWindow, None, "Close window", "Window"),
        key("ctrl-tab", NextRecentTab, None, "Last used tab", "Window"),
        key("cmd-shift-]", NextTab, None, "Next tab", "Window"),
        key("ctrl-shift-tab", PreviousRecentTab, None, "Previous recent tab", "Window"),
        key("cmd-shift-[", PreviousTab, None, "Previous tab", "Window"),
        key("cmd-[", Back, None, "Back", "Window"),
        key("cmd-]", Forward, None, "Forward", "Window"),
        key("cmd-shift-t", ReopenTab, None, "Reopen closed tab", "Window"),
        key("cmd-shift-i", GoToInbox, None, "Inbox", "Window"),
        key("cmd-shift-h", GoHome, None, "Home", "Window"),
        key("cmd-shift-c", CopyLink, None, "Copy link", "Window"),
        key("cmd-shift-o", OpenInBrowser, None, "Open in browser", "Window"),
        key("cmd-,", OpenSettings, None, "Settings", "Window"),
        key("cmd-k", TogglePalette, None, "Go to anything", "Window"),
        key("cmd-shift-p", TogglePalette, None, "Go to anything", "Window"),
    ];
    // As in every browser: the ninth is the last one, however many there are.
    let numbers = ["cmd-1", "cmd-2", "cmd-3", "cmd-4", "cmd-5", "cmd-6", "cmd-7", "cmd-8", "cmd-9"];
    keys.extend(numbers.into_iter().zip(1..).map(|(keys, n)| key(keys, ShowTab(n), None, "Show tab", "Window")));
    keys.push(key("cmd-y", OpenHistory, None, "History", "Window"));
    let here = Some(NAVIGATION);
    keys.push(key("?", KeyboardShortcuts, here, "Keyboard shortcuts", "Window"));
    if !voice_over {
        keys.extend([
            key("g c", GoToCode, here, "Code", "Navigation"),
            key("g i", GoToIssues, here, "Issues", "Navigation"),
            key("g p", GoToPulls, here, "Pull requests", "Navigation"),
            key("g a", GoToActions, here, "Actions", "Navigation"),
            key("g b", GoToProjects, here, "Projects", "Navigation"),
            key("g w", GoToWiki, here, "Wiki", "Navigation"),
            key("g g", GoToDiscussions, here, "Discussions", "Navigation"),
            key("g n", GoToInbox, here, "Inbox", "Navigation"),
            key("g d", GoHome, here, "Home", "Navigation"),
        ]);
    }
    keys
}

/// The shortcuts gpui-kit set up itself, such as copy and paste in text fields.
struct KitKeys {
    bindings: Vec<KeyBinding>,
    settings: Settings,
    voice_over: bool,
}

#[cfg(target_os = "macos")]
fn voice_over_enabled() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().isVoiceOverEnabled()
}
#[cfg(not(target_os = "macos"))]
fn voice_over_enabled() -> bool {
    false
}

impl Global for KitKeys {}

/// Binds the defaults, then what the settings file adds or removes. Returns what didn't work.
pub fn apply(settings: &Settings, cx: &mut App) -> Vec<String> {
    apply_with(settings, voice_over_enabled(), cx)
}

fn apply_with(settings: &Settings, voice_over: bool, cx: &mut App) -> Vec<String> {
    if !cx.has_global::<KitKeys>() {
        let kit = cx.key_bindings().borrow().bindings().cloned().collect();
        cx.set_global(KitKeys { bindings: kit, settings: settings.clone(), voice_over });
        let navigation = KeyBindingContextPredicate::parse(NAVIGATION).unwrap();
        let mut timers = std::collections::HashMap::new();
        cx.intercept_keystrokes(move |event, window, cx| {
            let enabled = voice_over_enabled();
            if enabled != cx.global::<KitKeys>().voice_over {
                let settings = cx.global::<KitKeys>().settings.clone();
                apply_with(&settings, enabled, cx);
            }
            let id = window.window_handle().window_id();
            timers.remove(&id);
            if !enabled
                && event.keystroke.key == "g"
                && !event.keystroke.modifiers.modified()
                && navigation.depth_of(&event.context_stack).is_some()
            {
                // GPUI doesn't time out a prefix without a standalone binding outside inputs.
                let timer = cx.background_executor().timer(std::time::Duration::from_secs(1));
                timers.insert(
                    id,
                    window.spawn(cx, async move |cx| {
                        timer.await;
                        let _ = cx.update(|window, cx| {
                            if let Some([stroke]) = window.pending_input_keystrokes()
                                && stroke.key == "g"
                            {
                                // A focus change clears pending input without replaying it.
                                let focus = window.focused(cx);
                                window.blur(cx);
                                if let Some(focus) = focus {
                                    window.focus(&focus, cx);
                                }
                            }
                        });
                    }),
                );
            }
        })
        .detach();
    } else {
        let kit = cx.global_mut::<KitKeys>();
        kit.settings = settings.clone();
        kit.voice_over = voice_over;
    }
    // GPUI can't remove one shortcut, so start over: a line deleted from the file must
    // stop working too.
    cx.clear_key_bindings();
    let kit = cx.global::<KitKeys>().bindings.clone();
    cx.bind_keys(kit);
    let mut problems = vec![];
    let mut keys = table(voice_over);
    cx.bind_keys(keys.iter().map(|k| k.binding.clone()));
    views::bind_keys(cx);
    keys.extend(views::keys::table());
    let menu = menu_keys();
    cx.bind_keys(menu.iter().map(|k| k.binding.clone()));
    keys.extend(menu);
    let mut mine = vec![];
    let defaults = keys;
    for (keys, action) in &settings.keys {
        let (name, context) = match action.as_str() {
            "" => ("zed::NoAction", None),
            // Bare letters must not fire while typing in a text field.
            name if name.starts_with("inbox::") => (name, KeyBindingContextPredicate::parse("InboxList").ok()),
            name => (name, None),
        };
        let bound = cx
            .build_action(name, None)
            .map_err(|_| format!("There is no action called \"{action}\""))
            .and_then(|action| {
                KeyBinding::load(keys, action, context.map(Into::into), false, None, cx)
                    .map_err(|_| format!("\"{keys}\" is not a shortcut"))
            });
        match bound {
            Ok(binding) => {
                let known = defaults.iter().find(|k| k.binding.action().partial_eq(binding.action()));
                let does = match name {
                    "zed::NoAction" => "Nothing".into(),
                    _ => known.map_or_else(|| action_name(name), |k| k.name.into()),
                };
                mine.push((does, binding.clone()));
                cx.bind_keys([binding]);
            }
            Err(problem) => problems.push(problem),
        }
    }
    cx.set_global(Shortcuts(defaults, mine));
    problems
}

pub fn set_menus(cx: &mut App) {
    let menu = |name: &str, items: Vec<MenuItem>| Menu::new(name.to_string()).items(items);
    cx.set_menus([
        menu(
            "Oxel",
            vec![
                MenuItem::action("Settings…", OpenSettings),
                MenuItem::separator(),
                MenuItem::action("Hide Oxel", Hide),
                MenuItem::action("Hide Others", HideOthers),
                MenuItem::separator(),
                MenuItem::action("Quit Oxel", Quit),
            ],
        ),
        menu(
            "File",
            vec![
                MenuItem::action("New Tab", NewTab),
                MenuItem::action("Go to Anything…", TogglePalette),
                MenuItem::action("Reopen Closed Tab", ReopenTab),
                MenuItem::action("Close Tab", CloseTab),
                MenuItem::action("Close Window", CloseWindow),
                MenuItem::separator(),
                MenuItem::action("Copy Link", CopyLink),
                MenuItem::action("Open in Browser", OpenInBrowser),
            ],
        ),
        menu(
            "Edit",
            vec![
                MenuItem::os_action("Undo", gpui_kit::component::input::Undo, OsAction::Undo),
                MenuItem::os_action("Redo", gpui_kit::component::input::Redo, OsAction::Redo),
                MenuItem::separator(),
                MenuItem::os_action("Cut", gpui_kit::component::input::Cut, OsAction::Cut),
                MenuItem::os_action("Copy", gpui_kit::component::input::Copy, OsAction::Copy),
                MenuItem::os_action("Paste", gpui_kit::component::input::Paste, OsAction::Paste),
                MenuItem::os_action("Select All", gpui_kit::component::input::SelectAll, OsAction::SelectAll),
            ],
        ),
        menu(
            "Window",
            vec![
                MenuItem::action("Minimize", Minimize),
                MenuItem::separator(),
                MenuItem::action("Back", Back),
                MenuItem::action("Forward", Forward),
                MenuItem::separator(),
                MenuItem::action("Next Tab", NextTab),
                MenuItem::action("Previous Tab", PreviousTab),
                MenuItem::separator(),
                MenuItem::action("Home", GoHome),
                MenuItem::action("Inbox", GoToInbox),
                MenuItem::action("History", OpenHistory),
                MenuItem::action("Next review", NextReview),
            ],
        ),
    ]);
}

fn action_name(action: &str) -> String {
    let mut name = String::new();
    for ch in action.rsplit("::").next().unwrap().chars() {
        if !name.is_empty() && ch.is_uppercase() {
            name.push(' ');
            name.extend(ch.to_lowercase());
        } else {
            name.push(ch);
        }
    }
    name
}

/// `in_repo` is whether the page belongs to a repository. Without one there is nowhere for `g i` to go.
fn rows(contexts: &[KeyContext], in_repo: bool, cx: &App) -> [Vec<(String, KeyBinding)>; 2] {
    let mut result = [vec![], vec![]];
    let map = cx.key_bindings();
    let map = map.borrow();
    let mut seen = std::collections::HashSet::new();
    for binding in map.bindings().skip(cx.global::<KitKeys>().bindings.len()) {
        let predicate = binding.predicate();
        if predicate.as_ref().is_some_and(|p| p.depth_of(contexts).is_none()) {
            continue;
        }
        let strokes = binding.keystrokes();
        if !seen.insert(strokes.iter().map(|s| s.unparse(OperatingSystem::Mac)).collect::<Vec<_>>()) {
            continue;
        }
        let (matches, _) = map.bindings_for_input(strokes, contexts);
        let Some(active) = matches.into_iter().next() else { continue };
        let action = active.action();
        let needs_repo = action.partial_eq(&GoToCode)
            || action.partial_eq(&GoToIssues)
            || action.partial_eq(&GoToPulls)
            || action.partial_eq(&GoToActions)
            || action.partial_eq(&GoToProjects)
            || action.partial_eq(&GoToWiki)
            || action.partial_eq(&GoToDiscussions);
        if needs_repo && !in_repo {
            continue;
        }
        let entry = cx.global::<Shortcuts>().0.iter().find(|k| k.binding.action().partial_eq(active.action()));
        let name = entry.map_or_else(|| action_name(active.action().name()), |k| k.name.into());
        let everywhere = entry.map_or_else(
            || active.predicate().is_none_or(|p| p.to_string() == NAVIGATION),
            |k| matches!(k.section, "Window" | "Navigation" | "Focus"),
        );
        result[everywhere as usize].push((name, active));
    }
    result
}

pub fn show(in_repo: bool, window: &mut Window, cx: &mut App) {
    use ui::{ActiveLook, WindowExt, color};
    let groups = rows(&window.context_stack(), in_repo, cx);
    window.open_dialog(cx, move |dialog, window, cx| {
        let size = window.viewport_size();
        let wide = size.width >= px(960.);
        let mut list = div().id("keyboard-shortcuts").overflow_y_scroll().max_h(size.height * 0.6);
        for (title, items) in ["This page", "Everywhere"].into_iter().zip(&groups) {
            if items.is_empty() {
                continue;
            }
            list = list.child(div().py(px(10.)).text_color(color(cx.palette().fg_muted)).child(title));
            for chunk in items.chunks(if wide { 2 } else { 1 }) {
                list = list.child(
                    div()
                        .flex()
                        .gap(px(32.))
                        .py(px(4.))
                        .children(chunk.iter().map(|(name, binding)| views::keys::row(name.clone(), binding).flex_1()))
                        .when(wide && chunk.len() == 1, |d| d.child(div().flex_1())),
                );
            }
        }
        dialog.title("Keyboard shortcuts").w(px(if wide { 840. } else { 540. })).child(list)
    });
}
