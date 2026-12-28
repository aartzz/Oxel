use core::prelude::v1::test;
use std::collections::HashMap;

use super::*;
use crate::keys::{KeyProblem, Shortcuts as GlobalShortcuts, key};

gpui_kit::actions!(shortcut_test, [Alpha, Beta, InboxOnly, ThreadOnly, FixedLocal, ReservedKey]);

const MAC: bool = cfg!(target_os = "macos");
const RESERVED: &str = if MAC { "cmd-q" } else { "alt-f4" };
const PALETTE: &str = if MAC { "cmd-k" } else { "ctrl-k" };

fn install_shortcuts(dir: &std::path::Path, problems: Vec<KeyProblem>, cx: &mut TestAppContext) {
    crate::code::testing::install(dir, cx);
    cx.update(|cx| {
        let defaults = vec![
            key(RESERVED, ReservedKey, None, "Quit", "Window"),
            key("cmd-k", Alpha, None, "Command palette", "Window"),
            key("cmd-t", Beta, None, "New tab", "Window"),
            key("j", InboxOnly, Some("InboxList"), "Next thread", "Inbox"),
            key("k", ThreadOnly, Some("Thread && !Input"), "Previous file", "Thread"),
        ];
        let fixed = vec![key("cmd-v", FixedLocal, Some("Local && !Input"), "Paste patch", "Local repository")];
        cx.set_global(GlobalShortcuts { defaults, fixed, mine: vec![], problems, active: HashMap::new() });
    });
}

#[gpui_kit::test]
fn recording_chords_escape_backspace_and_stopping_when_focus_leaves(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.toml");
    std::fs::write(&file, "# keep comment\n").unwrap();
    install_shortcuts(dir.path(), vec![], cx);

    struct Host {
        page: Entity<Shortcuts>,
        other: Entity<InputState>,
    }
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(Input::new(&self.other)).child(self.page.clone())
        }
    }

    let win = cx.add_window(|window, cx| Host {
        page: cx.new(|cx| Shortcuts::new(window, cx)),
        other: cx.new(|cx| InputState::new(window, cx)),
    });
    cx.run_until_parked();

    let beta = win
        .update(cx, |_, _, cx| Shortcuts::rows(cx).into_iter().find(|r| r.action == "shortcut_test::Beta").unwrap())
        .unwrap();

    // Start recording for Beta, press Escape -> cancels without writing.
    win.update(cx, |host, window, cx| host.page.update(cx, |p, cx| p.start_recording(&beta, window, cx))).unwrap();
    cx.simulate_keystrokes(win.into(), "escape");
    cx.run_until_parked();
    assert!(win.update(cx, |host, _, cx| host.page.read(cx).row_recording.is_none()).unwrap());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "# keep comment\n");

    // Start recording, move focus outside the page -> recording ends and the key goes to the other input.
    win.update(cx, |host, window, cx| {
        host.page.update(cx, |p, cx| p.start_recording(&beta, window, cx));
        host.other.update(cx, |input, cx| input.focus(window, cx));
    })
    .unwrap();
    cx.simulate_keystrokes(win.into(), "z");
    cx.run_until_parked();
    assert!(win.update(cx, |host, _, cx| host.page.read(cx).row_recording.is_none()).unwrap());
    assert_eq!(win.update(cx, |host, _, cx| host.other.read(cx).value().to_string()).unwrap(), "z");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "# keep comment\n");

    // Record a 2-key chord (g then n) -> saves immediately and takes away old default via -action.
    win.update(cx, |host, window, cx| host.page.update(cx, |p, cx| p.start_recording(&beta, window, cx))).unwrap();
    cx.simulate_keystrokes(win.into(), "g n");
    cx.run_until_parked();
    assert!(win.update(cx, |host, _, cx| host.page.read(cx).row_recording.is_none()).unwrap());
    let saved = std::fs::read_to_string(&file).unwrap();
    let (parsed, probs) = settings::Settings::parse(&saved);
    assert!(probs.is_empty(), "{probs:?}");
    assert!(saved.contains("# keep comment"), "{saved}");
    assert_eq!(parsed.keys.get("g n").map(String::as_str), Some("shortcut_test::Beta"));
    assert_eq!(parsed.keys.get(if MAC { "cmd-t" } else { "ctrl-t" }).map(String::as_str), Some("-shortcut_test::Beta"));

    // Backspace while recording records backspace (with Enter to accept) rather than removing.
    let beta_now = win
        .update(cx, |_, _, cx| Shortcuts::rows(cx).into_iter().find(|r| r.action == "shortcut_test::Beta").unwrap())
        .unwrap();
    win.update(cx, |host, window, cx| host.page.update(cx, |p, cx| p.start_recording(&beta_now, window, cx))).unwrap();
    cx.simulate_keystrokes(win.into(), "backspace enter");
    cx.run_until_parked();
    let saved = std::fs::read_to_string(&file).unwrap();
    let (parsed, probs) = settings::Settings::parse(&saved);
    assert!(probs.is_empty(), "{probs:?}");
    assert_eq!(parsed.keys.get("backspace").map(String::as_str), Some("shortcut_test::Beta"));
    assert!(!parsed.keys.contains_key("g n"), "previous custom key should be deleted, not left empty");
}

#[gpui_kit::test]
fn conflict_resolution_reserved_fixed_and_separate_pages(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.toml");
    install_shortcuts(dir.path(), vec![], cx);

    let win = cx.add_window(Shortcuts::new);
    cx.run_until_parked();

    let rows = win.update(cx, |_, _, cx| Shortcuts::rows(cx)).unwrap();
    assert_eq!(rows.iter().find(|r| r.action == "shortcut_test::ReservedKey").unwrap().kind, RowKind::Reserved);
    assert_eq!(rows.iter().find(|r| r.action == "shortcut_test::FixedLocal").unwrap().kind, RowKind::Fixed);

    // Reserved system key is refused with a reason and does not write.
    win.update(cx, |page, _, cx| page.try_assign("shortcut_test::Beta", &[None], RESERVED, cx)).unwrap();
    assert!(win.update(cx, |page, _, _| page.refused.is_some()).unwrap());
    assert!(!file.exists());

    // Conflicting with a fixed local shortcut reports a non-replaceable conflict.
    win.update(cx, |page, _, cx| {
        page.try_assign("shortcut_test::Beta", &[None], if MAC { "cmd-v" } else { "ctrl-v" }, cx)
    })
    .unwrap();
    let fixed_conflict = win.update(cx, |page, _, _| page.conflict.clone()).unwrap().expect("expected conflict");
    assert!(!fixed_conflict.can_replace);

    // Same key in two pages that are never open together (InboxList vs Thread && !Input) -> NO conflict.
    win.update(cx, |page, _, cx| {
        page.try_assign("shortcut_test::ThreadOnly", &[Some("Thread && !Input".into())], "j", cx);
    })
    .unwrap();
    assert!(win.update(cx, |page, _, _| page.conflict.is_none()).unwrap());
    let (parsed, probs) = settings::Settings::parse(&std::fs::read_to_string(&file).unwrap());
    assert!(probs.is_empty(), "{probs:?}");
    assert_eq!(parsed.keys.get("j").map(String::as_str), Some("shortcut_test::ThreadOnly"));

    // Same key in same place (cmd-k already used by Alpha) -> conflict shown before saving.
    win.update(cx, |page, _, cx| page.try_assign("shortcut_test::Beta", &[None], PALETTE, cx)).unwrap();
    let conflict = win.update(cx, |page, _, _| page.conflict.clone()).unwrap().expect("expected conflict");
    assert!(conflict.can_replace);
    assert!(
        conflict.messages[0].contains(if MAC { "⌘K" } else { "Ctrl+K" })
            && conflict.messages[0].contains("Command palette")
    );

    // "Use here instead" assigns cmd-k to Beta and adds -Alpha on cmd-k (never "").
    win.update(cx, |page, _, cx| {
        page.apply_assignment(&conflict.action, &conflict.chord, &conflict.displaced, cx);
    })
    .unwrap();
    let rows = win.update(cx, |_, _, cx| Shortcuts::rows(cx)).unwrap();
    let alpha = rows.iter().find(|r| r.action == "shortcut_test::Alpha").unwrap();
    let beta = rows.iter().find(|r| r.action == "shortcut_test::Beta").unwrap();
    assert!(alpha.active.is_empty() && alpha.changed);
    assert_eq!(beta.active, vec![PALETTE]);
}

#[gpui_kit::test]
fn reset_one_and_reset_all_keep_other_words_invalid_entries_and_comments(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.toml");
    std::fs::write(
        &file,
        format!("# my shortcuts\n[keys]\n\"{PALETTE}\" = \"shortcut_test::Beta -shortcut_test::Alpha\"\n\"bad\" = \"oxel::Nope\"\n"),
    )
    .unwrap();
    let problems = vec![KeyProblem {
        line: 4,
        keys: "bad".into(),
        action: "oxel::Nope".into(),
        message: "There is no action called \"oxel::Nope\"".into(),
    }];
    install_shortcuts(dir.path(), problems, cx);

    let win = cx.add_window(Shortcuts::new);
    cx.run_until_parked();

    let rows = win.update(cx, |_, _, cx| Shortcuts::rows(cx)).unwrap();
    let alpha = rows.iter().find(|r| r.action == "shortcut_test::Alpha").unwrap().clone();
    let beta = rows.iter().find(|r| r.action == "shortcut_test::Beta").unwrap().clone();
    assert!(alpha.changed && beta.changed);

    // Reset Alpha alone: removes `-shortcut_test::Alpha` from cmd-k, keeping `shortcut_test::Beta` there!
    win.update(cx, |page, _, cx| page.reset_row(&alpha, cx)).unwrap();
    let (parsed, _) = settings::Settings::parse(&std::fs::read_to_string(&file).unwrap());
    assert_eq!(parsed.keys.get(PALETTE).map(String::as_str), Some("shortcut_test::Beta"));

    // Reset all restores Beta too, deletes cmd-k (never writes ""), and leaves unknown entry and comment intact.
    win.update(cx, |page, _, cx| page.reset_all(cx)).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    let (parsed, _) = settings::Settings::parse(&text);
    assert!(!parsed.keys.contains_key(PALETTE), "{text}");
    assert!(text.contains("# my shortcuts"), "{text}");
    assert!(text.contains("\"bad\" = \"oxel::Nope\""), "{text}");
}
