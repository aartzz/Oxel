//! Keyboard shortcuts and the menu bar.

use gpui_kit::*;
use settings::Settings;

use crate::workspace::*;

/// The shortcuts gpui-kit set up itself, such as copy and paste in text fields.
struct KitKeys(Vec<KeyBinding>);

impl Global for KitKeys {}

/// Binds the defaults, then what the settings file adds or removes. Returns what didn't work.
pub fn apply(settings: &Settings, cx: &mut App) -> Vec<String> {
    if !cx.has_global::<KitKeys>() {
        let kit = cx.key_bindings().borrow().bindings().cloned().collect();
        cx.set_global(KitKeys(kit));
    }
    // GPUI can't remove one shortcut, so start over: a line deleted from the file must
    // stop working too.
    cx.clear_key_bindings();
    let kit = cx.global::<KitKeys>().0.clone();
    cx.bind_keys(kit);
    let mut problems = vec![];
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("cmd-t", NewTab, None),
        KeyBinding::new("cmd-w", CloseTab, None),
        KeyBinding::new("cmd-shift-w", CloseWindow, None),
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new("cmd-shift-]", NextTab, None),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, None),
        KeyBinding::new("cmd-shift-[", PreviousTab, None),
        KeyBinding::new("cmd-[", Back, None),
        KeyBinding::new("cmd-]", Forward, None),
        KeyBinding::new("cmd-shift-t", ReopenTab, None),
        KeyBinding::new("cmd-shift-i", GoToInbox, None),
        KeyBinding::new("cmd-shift-h", GoHome, None),
        KeyBinding::new("cmd-shift-c", CopyLink, None),
        KeyBinding::new("cmd-shift-o", OpenInBrowser, None),
        KeyBinding::new("cmd-,", OpenSettings, None),
        KeyBinding::new("cmd-k", TogglePalette, None),
        KeyBinding::new("cmd-shift-p", TogglePalette, None),
    ]);
    // As in every browser: the ninth is the last one, however many there are.
    let numbers = ["cmd-1", "cmd-2", "cmd-3", "cmd-4", "cmd-5", "cmd-6", "cmd-7", "cmd-8", "cmd-9"];
    cx.bind_keys(numbers.into_iter().zip(1..).map(|(keys, n)| KeyBinding::new(keys, ShowTab(n), None)));
    views::bind_keys(cx);
    crate::workspace::bind_keys(cx);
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
            Ok(binding) => cx.bind_keys([binding]),
            Err(problem) => problems.push(problem),
        }
    }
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
                MenuItem::action("Next review", NextReview),
            ],
        ),
    ]);
}
