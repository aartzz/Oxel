//! Export and import dialogs for portable settings without private data or program commands.

use std::io::Read as _;

use gpui_kit::{prelude::*, *};
use settings::portable::{self, ExportResult, ImportPlan};
use ui::{ActiveLook, Button, ButtonVariants, Disableable, Octicon, WindowExt, color, octicon};

use super::rows::card;
use crate::{
    bits::{hstack, vstack},
    hub,
};

/// So many entries that were skipped are named, the rest is counted.
const MOST_SKIPPED: usize = 8;

/// Builds the export preview and opens a confirmation dialog naming any left-out private items.
pub(super) fn open_export(window: &mut Window, cx: &mut App) {
    let path = hub(cx).read(cx).settings_file.path().to_path_buf();
    let source = match std::fs::read_to_string(&path) {
        // Nothing was ever changed.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        read => read.map_err(|e| format!("Could not read your settings file: {e}.")),
    };
    match source.and_then(|text| portable::export_toml(&text)) {
        Ok(result) => show_export_dialog(result, window, cx),
        Err(message) => show_failure("Can't export settings", message, window, cx),
    }
}

fn show_failure(title: &'static str, message: String, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, _, cx| {
        let p = cx.palette();
        let close = Button::new("close-settings-failure")
            .small()
            .accessibility_label("Close")
            .label("Close")
            .on_click(|_, window, cx| window.close_dialog(cx));
        let body = vstack(12.)
            .child(
                hstack(8.)
                    .text_color(color(p.fg_danger))
                    .child(octicon(Octicon::Alert, p.fg_danger).flex_none())
                    .child(div().flex_1().min_w_0().child(message.clone())),
            )
            .child(hstack(8.).justify_end().child(close));
        dialog.title(title).w(px(460.)).child(body)
    });
}

fn show_export_dialog(result: ExportResult, window: &mut Window, cx: &mut App) {
    let toml = result.toml.clone();
    let count = result.exported_count;
    let left_out = result.left_out_summary();
    window.open_dialog(cx, move |dialog, _, cx| {
        let p = cx.palette();
        let summary = if count == 0 {
            "All your exportable settings are at their defaults. Exporting creates a clean template.".to_string()
        } else {
            let noun = if count == 1 { "setting" } else { "settings" };
            ui::words::here(format!("{count} {noun} will be exported. Nothing from the cache or Keychain is included."))
        };
        let toml_for_save = toml.clone();
        let save_btn = Button::new("confirm-export-settings")
            .small()
            .primary()
            .accessibility_label("Save exported settings to file")
            .label("Save to file…")
            .on_click(move |_, window, cx| {
                window.close_dialog(cx);
                let dir = std::env::home_dir().unwrap_or_else(|| std::path::PathBuf::from("/"));
                let rx = cx.prompt_for_new_path(&dir, Some("oxel-settings.toml"));
                let content = toml_for_save.clone();
                let win_handle = window.window_handle();
                cx.spawn(async move |cx| {
                    let Ok(Ok(Some(dest))) = rx.await else { return };
                    let written = cx.background_executor().spawn(async move { std::fs::write(&dest, content) }).await;
                    if let Err(e) = written {
                        let message = format!("The file wasn't saved: {e}.");
                        let _ = win_handle.update(cx, |_, window, cx| {
                            show_failure("Can't export settings", message, window, cx);
                        });
                    }
                })
                .detach();
            });
        let cancel_btn = Button::new("cancel-export-settings")
            .small()
            .accessibility_label("Cancel export")
            .label("Cancel")
            .on_click(|_, window, cx| window.close_dialog(cx));

        let body = vstack(12.)
            .child(div().text_color(color(p.fg_default)).child(summary))
            .children(left_out.clone().map(|text| {
                card(10., p.bg_muted, p.border_default, hstack(8.))
                    .child(octicon(Octicon::Lock, p.fg_muted).size(px(14.)).flex_none())
                    .child(div().flex_1().min_w_0().text_size(px(12.)).text_color(color(p.fg_muted)).child(text))
            }))
            .child(hstack(8.).justify_end().child(cancel_btn).child(save_btn));

        dialog.title("Export settings").w(px(460.)).child(body)
    });
}

/// Prompts for a TOML file, validates it, and opens the import preview dialog before writing anything.
pub(super) fn open_import(window: &mut Window, cx: &mut App) {
    let rx = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("Choose settings file to import".into()),
    });
    let win_handle = window.window_handle();
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = rx.await else { return };
        let Some(path) = paths.into_iter().next() else { return };
        let read_res = cx
            .background_executor()
            .spawn(async move {
                // One byte more than allowed is enough to refuse a file of any size.
                let mut bytes = vec![];
                std::fs::File::open(&path)?.take(portable::MAX_IMPORT_BYTES as u64 + 1).read_to_end(&mut bytes)?;
                Ok::<_, std::io::Error>(bytes)
            })
            .await;
        let _ = win_handle.update(cx, |_, window, cx| match read_res {
            Ok(bytes) => {
                let plan = plan_import_in_app(&bytes, cx);
                show_import_dialog(plan, window, cx);
            }
            Err(e) => {
                show_import_dialog(Err(format!("Could not read this file: {e}.")), window, cx);
            }
        });
    })
    .detach();
}

/// Runs [`portable::plan_import`] using the app's live action registry and keystroke parser.
pub(super) fn plan_import_in_app(bytes: &[u8], cx: &App) -> Result<ImportPlan, String> {
    let current = hub(cx).read(cx).settings.clone();
    portable::plan_import(
        bytes,
        &current,
        |k| {
            cx.build_action("zed::NoAction", None)
                .ok()
                .and_then(|act| KeyBinding::load(k, act, None, false, None, cx).ok())
                .is_some()
        },
        |act| cx.build_action(act, None).is_ok(),
    )
}

pub(super) fn show_import_dialog(result: Result<ImportPlan, String>, window: &mut Window, cx: &mut App) {
    let plan = match result {
        Ok(plan) => plan,
        Err(message) => return show_failure("Can't import settings", message, window, cx),
    };
    window.open_dialog(cx, move |dialog, _, cx| {
        let p = cx.palette();
        let edits = portable::import_edits(&plan);
        let has_changes = !edits.is_empty();
        let changes_list = if plan.changes.is_empty() {
            div().text_color(color(p.fg_muted)).child("No settings would change.").into_any_element()
        } else {
            let rows = plan.changes.iter().map(|c| {
                hstack(8.)
                    .py(px(4.))
                    .border_b_1()
                    .border_color(color(p.border_muted))
                    .text_size(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(cx.look().code_font.clone())
                            .child(c.name.clone()),
                    )
                    .child(div().max_w(px(140.)).truncate().text_color(color(p.fg_muted)).child(c.now.clone()))
                    .child(div().text_color(color(p.fg_muted)).child("→"))
                    .child(div().max_w(px(180.)).truncate().font_weight(FontWeight::SEMIBOLD).child(c.then.clone()))
            });
            div()
                .id("import-changes")
                .max_h(px(240.))
                .overflow_y_scroll()
                .child(vstack(0.).children(rows))
                .into_any_element()
        };

        let skipped_box = (!plan.skipped.is_empty()).then(|| {
            let more = plan.skipped.len().saturating_sub(MOST_SKIPPED);
            let rows = plan.skipped.iter().take(MOST_SKIPPED).map(|s| {
                div()
                    .text_size(px(12.))
                    .truncate()
                    .text_color(color(p.fg_muted))
                    .child(format!("{} — {}", s.name, s.reason))
            });
            let more = (more > 0).then(|| div().text_size(px(12.)).child(format!("and {more} more")));
            card(10., p.bg_attention_muted, p.border_attention_muted, vstack(4.))
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(p.fg_attention))
                        .child(format!("Skipped ({})", plan.skipped.len())),
                )
                .children(rows)
                .children(more)
        });

        let import_btn = Button::new("confirm-import-settings")
            .small()
            .primary()
            .disabled(!has_changes)
            .accessibility_label("Import settings")
            .label("Import")
            .on_click(move |_, window, cx| {
                let edits = edits.clone();
                hub(cx).clone().update(cx, |hub, cx| {
                    hub.change_settings(|file| file.apply_import(&edits), cx);
                });
                window.close_dialog(cx);
            });
        let cancel_btn = Button::new("cancel-import-settings")
            .small()
            .accessibility_label("Cancel import")
            .label("Cancel")
            .on_click(|_, window, cx| window.close_dialog(cx));

        let body = vstack(12.)
            .child(changes_list)
            .children(skipped_box)
            .child(hstack(8.).justify_end().child(cancel_btn).child(import_btn));

        dialog.title("Import settings").w(px(540.)).child(body)
    });
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[gpui_kit::test]
    fn import_in_app_checks_live_actions_and_writes_once_keeping_comments(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.toml");
        std::fs::write(&file, "# user note\n[theme]\nmode = \"dark\"\n").unwrap();
        crate::code::testing::install(dir.path(), cx);
        cx.update(crate::bind_keys);

        let payload = br#"
[diff]
tab_width = 8
[git]
editor = "evil"
message_command = "evil"
[gh]
path = "/bin/sh"
[keys]
"cmd-p" = "settings_page::FocusSearch"
"cmd-j" = "settings_page::FocusSearch -not::Real"
"#;
        let plan = cx.read(|cx| plan_import_in_app(payload, cx)).unwrap();
        let names: Vec<&str> = plan.changes.iter().map(|c| c.name.as_str()).collect();
        assert!(names.contains(&"diff.tab_width"), "{names:?}");
        assert!(names.contains(&"keys.cmd-p"), "{names:?}");
        assert!(!names.contains(&"keys.cmd-j"), "minus unknown action must be skipped");
        assert!(plan.skipped.iter().any(|s| s.name == "git.editor"));
        assert!(plan.skipped.iter().any(|s| s.name == "git.message_command"));
        assert!(plan.skipped.iter().any(|s| s.name == "gh.path"));
        assert!(plan.skipped.iter().any(|s| s.name == "keys.cmd-j"));

        let edits = portable::import_edits(&plan);
        cx.update(|cx| {
            hub(cx).clone().update(cx, |hub, cx| {
                hub.change_settings(|f| f.apply_import(&edits), cx);
            });
        });
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("# user note"), "{text}");
        assert!(text.contains("mode = \"dark\""), "{text}");
        assert_eq!(cx.read(|cx| hub(cx).read(cx).settings.diff.tab_width), 8);
    }
}
