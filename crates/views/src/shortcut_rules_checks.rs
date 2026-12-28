use super::*;

#[test]
fn command_becomes_ctrl_and_words_replace_the_signs() {
    assert_eq!(with_ctrl("cmd-shift-p"), "ctrl-shift-p");
    assert_eq!(with_ctrl("ctrl-cmd-f"), "ctrl-alt-f");
    assert_eq!(with_ctrl("cmd-k cmd--"), "ctrl-k ctrl--");
    assert_eq!(with_ctrl("g n"), "g n");
    let words = |chord| {
        let (mods, key) = parse_stroke(chord).unwrap();
        format_stroke_words(mods, &key)
    };
    assert_eq!(words("shift-ctrl-k"), "Ctrl+Shift+K");
    assert_eq!((words("escape"), words("alt-enter")), ("Esc".into(), "Alt+Enter".into()));
}

#[cfg(target_os = "macos")]
#[test]
fn words_and_glyphs_round_trip_to_canonical_keys() {
    assert_eq!(parse_chord("cmd-k").unwrap(), "cmd-k");
    assert_eq!(format_chord("cmd-k"), "⌘K");
    assert_eq!(parse_chord("⌘K").unwrap(), "cmd-k");
    assert_eq!(parse_chord("⇧⌘P").unwrap(), "shift-cmd-p");
    assert_eq!(format_chord("cmd-shift-p"), "⇧⌘P");
    assert_eq!(parse_chord("Ctrl+Alt+G").unwrap(), "ctrl-alt-g");
    assert_eq!(format_chord("ctrl-alt-g"), "⌃⌥G");
    assert_eq!(parse_chord("g n").unwrap(), "g n");
    assert_eq!(format_chord("g n"), "G N");
    assert_eq!(parse_chord("G N").unwrap(), "g n");
    assert_eq!(format_chord("cmd-backspace"), "⌘⌫");
    assert_eq!(parse_chord("⌘⌫").unwrap(), "cmd-backspace");
    assert_eq!(format_chord("delete"), "⌦");
    assert_eq!(parse_chord("delete").unwrap(), "delete");
    assert_eq!(parse_chord("⌦").unwrap(), "delete");
    assert_ne!(parse_chord("delete").unwrap(), parse_chord("backspace").unwrap());
    assert!(parse_chord("g n x").is_err());
    assert!(parse_chord("").is_err());
}

#[cfg(target_os = "macos")]
#[test]
fn reserved_macos_shortcuts_are_refused_with_reasons() {
    for key in ["cmd-q", "cmd-h", "alt-cmd-h", "cmd-tab", "cmd-shift-tab", "cmd-space", "cmd-`"] {
        assert!(reserved_reason(key).is_some(), "expected {key} to be reserved");
    }
    assert!(reserved_reason("cmd-k").is_none());
    assert!(reserved_reason("g n").is_none());
}

#[test]
fn chords_collide_on_exact_match_and_prefix() {
    assert_eq!(keys_collide("cmd-k", "cmd-k"), Some(Collision::Same));
    assert_eq!(keys_collide("cmd-shift-p", "shift-cmd-p"), Some(Collision::Same));
    assert_eq!(keys_collide("g", "g n"), Some(Collision::Prefix));
    assert_eq!(keys_collide("g n", "g"), Some(Collision::Prefix));
    assert_eq!(keys_collide("g n", "g i"), None);
    assert_eq!(keys_collide("cmd-k", "cmd-p"), None);
}

#[test]
fn contexts_only_conflict_when_both_can_be_active_together() {
    assert!(!contexts_overlap(Some("InboxList"), Some("Thread && !Input")));
    assert!(!contexts_overlap(Some("Code"), Some("Thread")));
    assert!(!contexts_overlap(Some("Project && !Input"), Some("Home")));
    assert!(!contexts_overlap(Some("Discussion"), Some("Wiki")));
    assert!(!contexts_overlap(Some("Local && !Input"), Some("InboxList")));

    assert!(!contexts_overlap(Some("Thread > Input"), Some("Thread && !Input")));
    assert!(!contexts_overlap(Some("Picker > Input"), Some("Oxel && !Input")));
    assert!(!contexts_overlap(Some("InboxList"), Some("Search > Input")));
    assert!(!contexts_overlap(Some("Picker"), Some("Project && !Input && !Picker")));

    assert!(contexts_overlap(None, None));
    assert!(contexts_overlap(None, Some("Thread")));
    assert!(contexts_overlap(None, Some("Local")));
    assert!(contexts_overlap(Some("Oxel && !Input"), Some("Thread && !Input")));
    assert!(contexts_overlap(Some("Inbox"), Some("InboxList")));
    assert!(contexts_overlap(Some("Search"), Some("Discussion")));
}

#[test]
fn find_conflicts_reports_exact_and_chord_conflicts_only_in_same_place() {
    let active = vec![
        ActiveBinding {
            action: "oxel::TogglePalette".into(),
            name: "Go to anything".into(),
            contexts: vec![None],
            keys: "cmd-k".into(),
            editable: true,
        },
        ActiveBinding {
            action: "oxel::GoToInbox".into(),
            name: "Inbox".into(),
            contexts: vec![Some("Oxel && !Input".into())],
            keys: "g n".into(),
            editable: true,
        },
        ActiveBinding {
            action: "inbox::Next".into(),
            name: "Next".into(),
            contexts: vec![Some("InboxList".into())],
            keys: "j".into(),
            editable: true,
        },
        ActiveBinding {
            action: "local::MoveNext".into(),
            name: "Next".into(),
            contexts: vec![Some("Local && !Input".into())],
            keys: "j".into(),
            editable: false,
        },
    ];
    let c = find_conflicts("oxel::NewTab", &[None], "cmd-k", &active);
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].kind, Collision::Same);
    let label = if cfg!(target_os = "macos") { "⌘K" } else { "Super+K" };
    assert_eq!(c[0].message("cmd-k"), format!("{label} is already used by Go to anything."));

    let c = find_conflicts("thread::Comment", &[Some("Thread && !Input".into())], "g", &active);
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].kind, Collision::Prefix);

    let c = find_conflicts("thread::NextFile", &[Some("Thread && !Input".into())], "j", &active);
    assert!(c.is_empty(), "{c:?}");

    let c = find_conflicts("oxel::GoHome", &[Some("Oxel && !Input".into())], "j", &active);
    assert_eq!(c.len(), 2);
}

#[test]
fn plan_edits_use_minus_words_and_never_write_empty_string() {
    let empty = BTreeMap::new();
    let edits = plan_change(
        &empty,
        "oxel::TogglePalette",
        &["cmd-k".into(), "cmd-shift-p".into()],
        &["cmd-k".into(), "cmd-shift-p".into()],
        "cmd-p",
        &[],
    );
    assert!(edits.remove.is_empty());
    assert!(edits.set.contains(&("cmd-k".into(), "-oxel::TogglePalette".into())));
    assert!(edits.set.contains(&("cmd-shift-p".into(), "-oxel::TogglePalette".into())));
    assert!(edits.set.contains(&("cmd-p".into(), "oxel::TogglePalette".into())));

    // Removing one action's key only writes -action, never "".
    let edits = plan_remove(&empty, "inbox::Next", &["j".into()], &["j".into()]);
    assert_eq!(edits.set, vec![("j".into(), "-inbox::Next".into())]);

    // Displacing a chord prefix writes -action on the displaced action's own key.
    let edits = plan_change(
        &empty,
        "oxel::NewTab",
        &["cmd-t".into()],
        &["cmd-t".into()],
        "g",
        &[("oxel::GoToInbox".into(), "g n".into(), vec!["g n".into()])],
    );
    assert!(edits.set.contains(&("g n".into(), "-oxel::GoToInbox".into())));
    assert!(edits.set.contains(&("cmd-t".into(), "-oxel::NewTab".into())));
    assert!(edits.set.contains(&("g".into(), "oxel::NewTab".into())));

    // Reset removes only words about that action and deletes entries that become empty.
    let mut map = BTreeMap::new();
    map.insert("cmd-k".into(), "inbox::Done -oxel::TogglePalette".into());
    map.insert("cmd-p".into(), "oxel::TogglePalette".into());
    let edits = plan_reset_row(&map, "oxel::TogglePalette", &["cmd-k".into()]);
    assert_eq!(edits.remove, vec!["cmd-p".to_string()]);
    assert_eq!(edits.set, vec![("cmd-k".into(), "inbox::Done".into())]);
}

#[test]
fn search_matches_action_words_and_key_notations() {
    let keys = vec!["cmd-k".into(), "cmd-shift-p".into()];
    assert!(matches_search("anything", "Go to anything", "Window", &keys));
    assert!(matches_search("cmd-k", "Go to anything", "Window", &keys));
    assert!(matches_search("⌘K", "Go to anything", "Window", &keys));
    assert!(matches_search("⇧⌘p", "Go to anything", "Window", &keys));
    assert!(!matches_search("⌘Q", "Go to anything", "Window", &keys));
}
