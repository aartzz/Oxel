//! The shortcut that works in every app: it shows Oxel, or hides it when it is in front.

#[cfg(target_os = "macos")]
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState, hotkey::HotKey};
use gpui_kit::*;

#[cfg(target_os = "macos")]
struct Summon {
    manager: GlobalHotKeyManager,
    current: Option<HotKey>,
}

#[cfg(target_os = "macos")]
impl Global for Summon {}

/// `ctrl-alt-g`, the way shortcuts are written in the settings file, for the system.
#[cfg(target_os = "macos")]
fn parse(shortcut: &str) -> Result<HotKey, String> {
    let bad = || format!("\"{shortcut}\" is not a shortcut");
    let stroke = Keystroke::parse_with_os(shortcut, OperatingSystem::Mac).map_err(|_| bad())?;
    let Modifiers { control, alt, shift, platform, .. } = stroke.modifiers;
    let function_key = stroke.key.len() > 1 && stroke.key.starts_with('f');
    if !(control || alt || platform || function_key) {
        return Err(format!("\"{shortcut}\" would get in the way of typing. Add cmd, ctrl or alt"));
    }
    let held = [(control, "ctrl"), (alt, "alt"), (shift, "shift"), (platform, "cmd")];
    let mut parts: Vec<&str> = held.into_iter().filter(|(on, _)| *on).map(|(_, name)| name).collect();
    parts.push(&stroke.key);
    parts.join("+").parse().map_err(|_| bad())
}

/// Listens for `shortcut` from now on, or for nothing if it is empty. Returns what went wrong.
#[cfg(target_os = "macos")]
pub fn apply(shortcut: &str, cx: &mut App) -> Option<String> {
    let wanted = match shortcut {
        "" => None,
        _ => match parse(shortcut) {
            Ok(key) => Some(key),
            Err(problem) => return Some(format!("global_shortcut: {problem}")),
        },
    };
    if !cx.has_global::<Summon>() {
        wanted?;
        let manager = match GlobalHotKeyManager::new() {
            Ok(manager) => manager,
            Err(e) => return Some(format!("global_shortcut: {e}")),
        };
        cx.set_global(Summon { manager, current: None });
        let (pressed, presses) = async_channel::unbounded();
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.state == HotKeyState::Pressed {
                let _ = pressed.try_send(());
            }
        }));
        cx.spawn(async move |cx| {
            while presses.recv().await.is_ok() {
                cx.update(|cx| match cx.active_window() {
                    Some(_) => cx.hide(),
                    None => crate::workspace::come_back(cx, |_, _| {}),
                });
            }
        })
        .detach();
    }
    let summon = cx.global_mut::<Summon>();
    if summon.current == wanted {
        return None;
    }
    if let Some(old) = summon.current.take() {
        let _ = summon.manager.unregister(old);
    }
    let new = wanted?;
    match summon.manager.register(new) {
        Ok(()) => {
            summon.current = Some(new);
            None
        }
        Err(_) => Some(format!("global_shortcut: another app already uses \"{shortcut}\"")),
    }
}

#[cfg(not(target_os = "macos"))]
pub fn apply(shortcut: &str, _: &mut App) -> Option<String> {
    (!shortcut.is_empty()).then(|| ui::mac!("global_shortcut only works on a Mac so far").into())
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use core::prelude::v1::test;

    use super::parse;

    #[test]
    fn shortcuts_are_understood_or_refused() {
        for (shortcut, system) in [
            ("ctrl-alt-g", "control+alt+KeyG"),
            ("cmd-shift-space", "shift+meta+Space"),
            ("alt-`", "alt+Backquote"),
            ("ctrl--", "control+Minus"),
            ("f13", "F13"),
        ] {
            assert_eq!(parse(shortcut).unwrap().to_string(), system, "{shortcut}");
        }
        for shortcut in ["g", "shift-g", "ctrl-", "ctrl-alt-nonsense"] {
            assert!(parse(shortcut).is_err(), "{shortcut}");
        }
    }
}
