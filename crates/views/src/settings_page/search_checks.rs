use core::prelude::v1::test;

use super::*;

#[gpui_kit::test]
fn cmd_f_focuses_search_escape_clears_it_and_finds_rows_across_sections(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    crate::code::testing::install(dir.path(), cx);
    cx.update(crate::bind_keys);

    let win = cx.add_window(|window, cx| SettingsPage::new(AppSettings::General, window, cx));
    cx.run_until_parked();

    // Focus the page and press Cmd-F -> search input gets focus.
    win.update(cx, |page, window, cx| {
        window.activate_window();
        page.focus.focus(window, cx);
    })
    .unwrap();
    cx.simulate_keystrokes(win.into(), "secondary-f");
    cx.run_until_parked();
    cx.simulate_input(win.into(), "diff.tab_width");
    cx.run_until_parked();

    assert_eq!(win.update(cx, |page, _, cx| page.search.read(cx).value().to_string()).unwrap(), "diff.tab_width");

    // Rendering filtered results builds the real working row from PullRequests.
    let rendered = win
        .update(cx, |page, window, cx| page.render_setting(AppSettings::PullRequests, "diff.tab_width", window, cx))
        .unwrap();
    assert!(rendered.is_some());

    // Escape empties the search field.
    cx.simulate_keystrokes(win.into(), "escape");
    cx.run_until_parked();
    assert_eq!(win.update(cx, |page, _, cx| page.search.read(cx).value().to_string()).unwrap(), "");
}

#[gpui_kit::test]
fn changed_only_and_reset_remove_entry_and_keep_comments(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.toml");
    std::fs::write(&file, "# keep comment\n[diff]\ntab_width = 8\nview = \"invalid\"\n").unwrap();
    crate::code::testing::install(dir.path(), cx);

    let win = cx.add_window(|window, cx| SettingsPage::new(AppSettings::General, window, cx));
    cx.run_until_parked();

    // Only `diff.tab_width` counts as changed; wrong `diff.view` counts as unchanged.
    let changed: Vec<&str> = cx.read(|cx| {
        let s = &hub(cx).read(cx).settings;
        catalog::CATALOG.iter().filter(|m| (m.is_changed)(s)).map(|m| m.file_key).collect()
    });
    assert_eq!(changed, vec!["diff.tab_width"]);

    // Turn on "Changed only" and verify render completes cleanly.
    win.update(cx, |page, _, cx| {
        page.changed_only = true;
        cx.notify();
    })
    .unwrap();
    cx.run_until_parked();

    // Resetting `diff.tab_width` removes it from the file, keeping comments and order.
    cx.update(|cx| rows::remove(&["diff", "tab_width"], cx));
    cx.run_until_parked();

    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("# keep comment"), "{text}");
    assert!(!text.contains("tab_width"), "{text}");
    assert!(text.contains("view = \"invalid\""), "wrong value stays untouched:\n{text}");
    assert_eq!(cx.read(|cx| catalog::changed_count(&hub(cx).read(cx).settings)), 0);
}
