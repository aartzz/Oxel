//! The shortcut that shows Oxel from any app, and interactive editing for all in-app shortcuts.

use std::time::Duration;

use gpui_kit::{component::kbd::Kbd, prelude::*, *};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, Input, InputEvent, InputState, Octicon, Switch, color, octicon,
};

use super::rows::{card, group, page_filtered, set, setting_row, settings_file};
use crate::{
    SettingsChanged,
    bits::{hstack, icon_button, vstack},
    hub,
    keys::KeyProblem,
    shortcut_rules::{
        ActiveBinding, KeyEdits, KeyWord, find_conflicts, format_chord, is_default_disabled, matches_search,
        normalize_chord, parse_key_words, plan_change, plan_remove, plan_reset_all, plan_reset_row, reserved_reason,
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowKind {
    Editable,
    /// Reserved by macOS (Quit, Hide, Hide others).
    Reserved,
    /// Bound outside the customizable table (tabs 1..=9, local git client).
    Fixed,
}

/// One action row on the Shortcuts page.
#[derive(Debug, Clone)]
pub(crate) struct ShortcutRow {
    pub action: String,
    pub name: String,
    pub section: &'static str,
    pub contexts: Vec<Option<String>>,
    pub defaults: Vec<String>,
    pub active: Vec<String>,
    pub changed: bool,
    pub kind: RowKind,
}

struct RowRecording {
    action: String,
    contexts: Vec<Option<String>>,
    strokes: Vec<String>,
    timer: Option<Task<()>>,
    _interceptor: Subscription,
}

#[derive(Debug, Clone)]
struct PendingConflict {
    action: String,
    chord: String,
    messages: Vec<String>,
    /// Conflicting bindings to displace when the user picks "Use here instead".
    displaced: Vec<ActiveBinding>,
    /// False if any conflicting binding is fixed/reserved and cannot be displaced.
    can_replace: bool,
}

pub struct Shortcuts {
    global_recording: Option<Subscription>,
    row_recording: Option<RowRecording>,
    conflict: Option<PendingConflict>,
    refused: Option<(String, String)>,
    confirm_reset_all: bool,
    changed_only: bool,
    search: Entity<InputState>,
    focus: FocusHandle,
}

impl Shortcuts {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(if cfg!(target_os = "macos") {
                "Search actions or keys (cmd-k, ⌘K)…"
            } else {
                "Search actions or keys (ctrl-k)…"
            })
        });
        cx.subscribe_in(&search, window, |_, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&hub(cx).clone(), |this, _, _: &SettingsChanged, cx| {
            this.confirm_reset_all = false;
            cx.notify();
        })
        .detach();
        // End recording immediately if focus leaves the Shortcuts page (click elsewhere, tab switch, etc.).
        cx.on_focus_out(&focus, window, |this, _, _, cx| {
            if this.row_recording.take().is_some() {
                cx.notify();
            }
        })
        .detach();
        Self {
            global_recording: None,
            row_recording: None,
            conflict: None,
            refused: None,
            confirm_reset_all: false,
            changed_only: false,
            search,
            focus,
        }
    }

    /// Collects all actions (editable, macOS-reserved, and fixed) grouped by section, with live keys.
    pub(crate) fn rows(cx: &App) -> Vec<ShortcutRow> {
        let Some(table) = cx.try_global::<crate::keys::Shortcuts>() else { return vec![] };
        let user_keys = &hub(cx).read(cx).settings.keys;
        let mut rows: Vec<ShortcutRow> = Vec::new();

        let push_key = |rows: &mut Vec<ShortcutRow>, key: &crate::keys::Key, kind: RowKind| {
            let action_name = key.binding.action().name();
            let ctx = key.context.map(String::from);
            if let Some(existing) = rows.iter_mut().find(|r| r.action == action_name) {
                let norm = normalize_chord(key.keys);
                if !existing.defaults.iter().any(|d| normalize_chord(d) == norm) {
                    existing.defaults.push(key.keys.to_string());
                }
                if !existing.contexts.contains(&ctx) {
                    existing.contexts.push(ctx);
                }
            } else {
                rows.push(ShortcutRow {
                    action: action_name.to_string(),
                    name: key.name.to_string(),
                    section: key.section,
                    contexts: vec![ctx],
                    defaults: vec![key.keys.to_string()],
                    active: vec![],
                    changed: false,
                    kind,
                });
            }
        };

        for key in &table.defaults {
            let action_name = key.binding.action().name();
            let kind = if cx.build_action(action_name, None).is_err() { RowKind::Fixed } else { RowKind::Editable };
            push_key(&mut rows, key, kind);
        }
        for key in &table.fixed {
            push_key(&mut rows, key, RowKind::Fixed);
        }

        for row in &mut rows {
            if row.kind == RowKind::Editable
                && !row.defaults.is_empty()
                && row.defaults.iter().all(|k| reserved_reason(k).is_some())
            {
                row.kind = RowKind::Reserved;
            }
            if row.kind != RowKind::Editable {
                row.active = row.defaults.clone();
                row.changed = false;
                continue;
            }
            // Active keys = non-disabled defaults + any added keys from `[keys]`.
            let mut active: Vec<String> =
                row.defaults.iter().filter(|def| !is_default_disabled(user_keys, def, &row.action)).cloned().collect();
            for (k, v) in user_keys {
                if parse_key_words(v).iter().any(|w| matches!(w, KeyWord::Add(a) if *a == row.action.as_str())) {
                    let norm = normalize_chord(k);
                    if !active.iter().any(|existing| normalize_chord(existing) == norm) {
                        active.push(k.clone());
                    }
                }
            }
            row.active = active;
            let mut norm_defaults: Vec<String> = row.defaults.iter().map(|k| normalize_chord(k)).collect();
            let mut norm_active: Vec<String> = row.active.iter().map(|k| normalize_chord(k)).collect();
            norm_defaults.sort();
            norm_active.sort();
            row.changed = norm_active != norm_defaults;
        }
        rows
    }

    fn active_bindings(rows: &[ShortcutRow]) -> Vec<ActiveBinding> {
        rows.iter()
            .flat_map(|row| {
                row.active.iter().map(|k| ActiveBinding {
                    action: row.action.clone(),
                    name: row.name.clone(),
                    contexts: row.contexts.clone(),
                    keys: k.clone(),
                    editable: row.kind == RowKind::Editable,
                })
            })
            .collect()
    }

    fn commit_edits(&mut self, edits: KeyEdits, cx: &mut Context<Self>) {
        self.conflict = None;
        self.refused = None;
        hub(cx).clone().update(cx, |hub, cx| {
            let rem_refs: Vec<&str> = edits.remove.iter().map(String::as_str).collect();
            let set_refs: Vec<(&str, &str)> = edits.set.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            hub.change_settings(|file| file.edit_keys(&rem_refs, &set_refs), cx);
        });
    }

    fn record_global(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.row_recording = None;
        let this = cx.weak_entity();
        let focus = self.focus.clone();
        focus.focus(window, cx);
        self.global_recording = Some(cx.intercept_keystrokes(move |event, window, cx| {
            let keys = &event.keystroke;
            let left = !focus.contains_focused(window, cx);
            if !left {
                cx.stop_propagation();
            }
            let held = keys.modifiers.control || keys.modifiers.alt || keys.modifiers.platform;
            let stop = left || keys.key == "escape";
            if stop || held {
                let keys = keys.unparse(OperatingSystem::Mac);
                let this = this.clone();
                cx.defer(move |cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.global_recording = None;
                        cx.notify();
                    });
                    if !stop {
                        set(&["global_shortcut"], keys, cx);
                    }
                });
            }
        }));
        cx.notify();
    }

    pub(crate) fn start_recording(&mut self, entry: &ShortcutRow, window: &mut Window, cx: &mut Context<Self>) {
        self.global_recording = None;
        self.conflict = None;
        self.refused = None;
        self.confirm_reset_all = false;
        let this = cx.weak_entity();
        let focus = self.focus.clone();
        focus.focus(window, cx);
        let interceptor = cx.intercept_keystrokes(move |event, window, cx| {
            // Focus moved away (another tab, another window, click elsewhere): end recording and let the key through.
            if !focus.contains_focused(window, cx) {
                let this = this.clone();
                cx.defer(move |cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.row_recording = None;
                        cx.notify();
                    });
                });
                return;
            }
            // While recording on this page, no other shortcut of the app may fire.
            cx.stop_propagation();
            let stroke = event.keystroke.clone();
            let this = this.clone();
            cx.defer(move |cx| {
                let _ = this.update(cx, |this, cx| this.handle_recorded_stroke(&stroke, cx));
            });
        });
        self.row_recording = Some(RowRecording {
            action: entry.action.clone(),
            contexts: entry.contexts.clone(),
            strokes: Vec::new(),
            timer: None,
            _interceptor: interceptor,
        });
        cx.notify();
    }

    fn handle_recorded_stroke(&mut self, stroke: &Keystroke, cx: &mut Context<Self>) {
        let Some(rec) = self.row_recording.as_mut() else { return };
        let unmodified = !stroke.modifiers.modified();
        if unmodified && stroke.key == "escape" {
            self.row_recording = None;
            cx.notify();
            return;
        }
        if unmodified && stroke.key == "enter" && !rec.strokes.is_empty() {
            self.finish_recording(cx);
            return;
        }
        // Backspace is recorded as a normal keystroke; there is a separate "Remove" button.
        rec.strokes.push(stroke.unparse(OperatingSystem::Mac));
        if rec.strokes.len() >= 2 {
            self.finish_recording(cx);
        } else {
            let weak = cx.weak_entity();
            rec.timer = Some(cx.spawn(async move |_, cx| {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let _ = weak.update(cx, |this, cx| this.finish_recording(cx));
            }));
            cx.notify();
        }
    }

    pub(crate) fn finish_recording(&mut self, cx: &mut Context<Self>) {
        let Some(rec) = self.row_recording.take() else { return };
        if rec.strokes.is_empty() {
            cx.notify();
            return;
        }
        let chord = rec.strokes.join(" ");
        self.try_assign(&rec.action, &rec.contexts, &chord, cx);
    }

    pub(crate) fn try_assign(
        &mut self,
        action: &str,
        contexts: &[Option<String>],
        chord: &str,
        cx: &mut Context<Self>,
    ) {
        self.conflict = None;
        self.refused = None;
        if let Some(reason) = reserved_reason(chord) {
            self.refused = Some((action.to_string(), reason.to_string()));
            cx.notify();
            return;
        }
        let rows = Self::rows(cx);
        let active = Self::active_bindings(&rows);
        let conflicts = find_conflicts(action, contexts, chord, &active);
        if !conflicts.is_empty() {
            let messages = conflicts.iter().map(|c| c.message(chord)).collect();
            let can_replace = conflicts.iter().all(|c| c.existing.editable);
            let displaced = conflicts.into_iter().map(|c| c.existing.clone()).collect();
            self.conflict = Some(PendingConflict {
                action: action.to_string(),
                chord: chord.to_string(),
                messages,
                displaced,
                can_replace,
            });
            cx.notify();
            return;
        }
        self.apply_assignment(action, chord, &[], cx);
    }

    pub(crate) fn apply_assignment(
        &mut self,
        action: &str,
        chord: &str,
        displaced: &[ActiveBinding],
        cx: &mut Context<Self>,
    ) {
        let rows = Self::rows(cx);
        let Some(target) = rows.iter().find(|r| r.action == action) else { return };
        let displaced_info: Vec<(String, String, Vec<String>)> = displaced
            .iter()
            .map(|d| {
                let defs = rows.iter().find(|r| r.action == d.action).map_or_else(Vec::new, |r| r.defaults.clone());
                (d.action.clone(), d.keys.clone(), defs)
            })
            .collect();
        let user_keys = hub(cx).read(cx).settings.keys.clone();
        let edits = plan_change(&user_keys, action, &target.defaults, &target.active, chord, &displaced_info);
        self.commit_edits(edits, cx);
    }

    pub(crate) fn remove_shortcut(&mut self, entry: &ShortcutRow, cx: &mut Context<Self>) {
        let user_keys = hub(cx).read(cx).settings.keys.clone();
        let edits = plan_remove(&user_keys, &entry.action, &entry.defaults, &entry.active);
        self.commit_edits(edits, cx);
    }

    pub(crate) fn reset_row(&mut self, entry: &ShortcutRow, cx: &mut Context<Self>) {
        let user_keys = hub(cx).read(cx).settings.keys.clone();
        let edits = plan_reset_row(&user_keys, &entry.action, &entry.defaults);
        self.commit_edits(edits, cx);
    }

    pub(crate) fn reset_all(&mut self, cx: &mut Context<Self>) {
        self.confirm_reset_all = false;
        let user_keys = hub(cx).read(cx).settings.keys.clone();
        let edits = plan_reset_all(
            &user_keys,
            |k| {
                cx.build_action("zed::NoAction", None)
                    .ok()
                    .and_then(|act| KeyBinding::load(k, act, None, false, None, cx).ok())
                    .is_some()
            },
            |act| cx.build_action(act, None).is_ok(),
        );
        self.commit_edits(edits, cx);
    }

    fn global_row(&self, shortcut: &str, cx: &mut Context<Self>) -> Div {
        let shown = Keystroke::parse_with_os(shortcut, OperatingSystem::Mac)
            .map_or(shortcut.to_string(), |keys| keys.display(cx.platform_info().os).to_string());
        let text = match (self.global_recording.is_some(), shortcut) {
            (true, _) => "Press the keys…".into(),
            (_, "") => "Record shortcut".into(),
            _ => shown,
        };
        let record = Button::new("record-shortcut")
            .small()
            .accessibility_label(format!("Shortcut to show Oxel: {text}"))
            .label(text)
            .on_click(cx.listener(|this, _, window, cx| match this.global_recording.take() {
                Some(_) => cx.notify(),
                None => this.record_global(window, cx),
            }));
        let clear = icon_button("clear-shortcut", Octicon::X, "Remove global shortcut", cx.palette())
            .on_click(|_, _, cx| set(&["global_shortcut"], "", cx));
        let control = hstack(4.).child(record).when(!shortcut.is_empty(), |d| d.child(clear));
        setting_row(
            &["global_shortcut"],
            "Shortcut to show Oxel",
            "Works in every app. Press it again to hide Oxel.",
            false,
            control,
            cx,
        )
    }

    pub(super) fn render_setting(&self, file_key: &str, cx: &mut Context<Self>) -> Option<Div> {
        if file_key == "global_shortcut" && ui::global_shortcut_available() {
            let shortcut = hub(cx).read(cx).settings.global_shortcut.clone();
            return Some(self.global_row(&shortcut, cx));
        }
        None
    }

    fn invalid_entries_box(problems: &[KeyProblem], cx: &App) -> Div {
        let p = cx.palette();
        let heading = hstack(8.)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color(p.fg_danger))
            .child(octicon(Octicon::Alert, p.fg_danger))
            .child("Invalid shortcuts in settings.toml");
        let note = div()
            .text_size(px(12.))
            .text_color(color(p.fg_muted))
            .child("These entries were kept in your settings file and are never deleted automatically.");
        card(12., p.bg_danger_muted, p.border_danger_muted, vstack(6.))
            .child(heading)
            .children(problems.iter().map(|prob| {
                div()
                    .text_color(color(p.fg_default))
                    .child(format!("Line {}: \"{}\" = \"{}\" — {}", prob.line, prob.keys, prob.action, prob.message))
            }))
            .child(note)
    }

    fn render_shortcut_row(&self, idx: usize, entry: &ShortcutRow, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let recording_here = self.row_recording.as_ref().filter(|r| r.action == entry.action);
        let conflict_here = self.conflict.as_ref().filter(|c| c.action == entry.action);
        let refused_here = self.refused.as_ref().filter(|(a, _)| a == &entry.action);

        let keys_view = if let Some(rec) = recording_here {
            let prompt = if rec.strokes.is_empty() {
                "Press keys… (Esc cancels)".to_string()
            } else {
                format!("{} … (press second key, Enter, or wait 1s)", format_chord(&rec.strokes[0]))
            };
            div().text_size(px(12.)).text_color(color(p.fg_accent)).child(prompt).into_any_element()
        } else if entry.active.is_empty() {
            div().text_size(px(12.)).text_color(color(p.fg_muted)).child("Not set").into_any_element()
        } else {
            let mut pills = hstack(6.).flex_wrap();
            for (k_i, chord) in entry.active.iter().enumerate() {
                if k_i > 0 {
                    pills = pills.child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child("or"));
                }
                let strokes: Vec<Keystroke> = chord
                    .split_whitespace()
                    .filter_map(|s| Keystroke::parse_with_os(s, OperatingSystem::Mac).ok())
                    .collect();
                if strokes.is_empty() {
                    pills = pills.child(div().text_size(px(12.)).child(format_chord(chord)));
                } else {
                    pills = pills.child(hstack(3.).children(strokes.into_iter().map(Kbd::new)));
                }
            }
            pills.into_any_element()
        };

        let is_rec = recording_here.is_some();
        let controls = match entry.kind {
            RowKind::Reserved => hstack(8.).flex_none().child(keys_view),
            RowKind::Fixed => hstack(8.)
                .flex_none()
                .child(keys_view)
                .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child("Can't be changed yet")),
            RowKind::Editable => {
                let row_for_change = entry.clone();
                let row_for_remove = entry.clone();
                let row_for_reset = entry.clone();
                let change_btn = Button::new(("change-key", idx))
                    .xsmall()
                    .accessibility_label(if is_rec {
                        format!("Cancel recording shortcut for {}", entry.name)
                    } else {
                        format!("Change shortcut for {}", entry.name)
                    })
                    .label(if is_rec { "Cancel" } else { "Change" })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if is_rec {
                            this.row_recording = None;
                            cx.notify();
                        } else {
                            this.start_recording(&row_for_change, window, cx);
                        }
                    }));
                let remove_btn = (!is_rec && !entry.active.is_empty()).then(|| {
                    Button::new(("remove-key", idx))
                        .xsmall()
                        .accessibility_label(format!("Remove shortcut for {}", entry.name))
                        .label("Remove")
                        .on_click(cx.listener(move |this, _, _, cx| this.remove_shortcut(&row_for_remove, cx)))
                });
                let reset_btn = (!is_rec && entry.changed).then(|| {
                    Button::new(("reset-key", idx))
                        .xsmall()
                        .accessibility_label(format!("Reset shortcut for {}", entry.name))
                        .label("Reset")
                        .on_click(cx.listener(move |this, _, _, cx| this.reset_row(&row_for_reset, cx)))
                });
                hstack(8.).flex_none().child(keys_view).child(change_btn).children(remove_btn).children(reset_btn)
            }
        };

        let badge = entry.changed.then(|| {
            div()
                .px(px(6.))
                .py(px(1.))
                .rounded(px(99.))
                .bg(color(p.bg_accent_muted))
                .text_size(px(11.))
                .text_color(color(p.fg_accent))
                .child("Changed")
        });

        let main_row = hstack(10.)
            .id(("shortcut-row", idx))
            .role(Role::ListItem)
            .aria_label(format!(
                "{}, {}",
                entry.name,
                if entry.active.is_empty() {
                    "Not set".to_string()
                } else {
                    entry.active.iter().map(|k| format_chord(k)).collect::<Vec<_>>().join(" or ")
                }
            ))
            .py(px(4.))
            .justify_between()
            .child(hstack(8.).flex_1().min_w_0().child(entry.name.clone()).children(badge))
            .child(controls);

        let refused_banner = refused_here.map(|(_, reason)| {
            hstack(6.)
                .text_size(px(12.))
                .text_color(color(p.fg_danger))
                .child(octicon(Octicon::Alert, p.fg_danger).size(px(14.)))
                .child(reason.clone())
        });

        let conflict_banner = conflict_here.map(|conflict| {
            let action = conflict.action.clone();
            let chord = conflict.chord.clone();
            let displaced = conflict.displaced.clone();
            let use_here = conflict.can_replace.then(|| {
                Button::new(("use-here", idx))
                    .small()
                    .primary()
                    .accessibility_label("Use shortcut here instead")
                    .label("Use here instead")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.apply_assignment(&action, &chord, &displaced, cx);
                    }))
            });
            card(10., p.bg_attention_muted, p.border_attention_muted, vstack(8.))
                .children(conflict.messages.iter().map(|msg| div().text_size(px(12.)).child(msg.clone())))
                .when(!conflict.can_replace, |d| {
                    d.child(
                        div()
                            .text_size(px(12.))
                            .text_color(color(p.fg_muted))
                            .child("That shortcut can't be changed yet."),
                    )
                })
                .child(
                    hstack(8.).children(use_here).child(
                        Button::new(("cancel-conflict", idx))
                            .small()
                            .accessibility_label("Cancel shortcut change")
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.conflict = None;
                                cx.notify();
                            })),
                    ),
                )
        });

        vstack(4.).child(main_row).children(refused_banner).children(conflict_banner)
    }
}

impl Render for Shortcuts {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let shortcut = hub(cx).read(cx).settings.global_shortcut.clone();
        let global =
            ui::global_shortcut_available().then(|| group("Everywhere", cx).child(self.global_row(&shortcut, cx)));

        let all_rows = Self::rows(cx);
        let changed_count = all_rows.iter().filter(|r| r.changed).count();
        let query = self.search.read(cx).value().to_string();

        let filtered: Vec<(usize, ShortcutRow)> = all_rows
            .into_iter()
            .enumerate()
            .filter(|(_, r)| !self.changed_only || r.changed)
            .filter(|(_, r)| {
                let keys = if r.active.is_empty() { &r.defaults } else { &r.active };
                matches_search(&query, &r.name, r.section, keys)
            })
            .collect();

        let reset_all_btn = Button::new("reset-all-shortcuts")
            .small()
            .accessibility_label("Reset all changed shortcuts")
            .label("Reset all")
            .disabled(changed_count == 0)
            .on_click(cx.listener(|this, _, _, cx| {
                this.confirm_reset_all = !this.confirm_reset_all;
                cx.notify();
            }));

        let toolbar = hstack(12.)
            .child(div().flex_1().min_w_0().child(Input::new(&self.search).aria_label("Search keyboard shortcuts")))
            .child(
                hstack(6.).flex_none().text_size(px(12.)).text_color(color(p.fg_muted)).child("Changed only").child(
                    Switch::new("changed-only-shortcuts")
                        .accessibility_label("Show changed shortcuts only")
                        .checked(self.changed_only)
                        .on_click(cx.listener(|this, on: &bool, _, cx| {
                            this.changed_only = *on;
                            cx.notify();
                        })),
                ),
            )
            .child(reset_all_btn);

        let confirm_box = (self.confirm_reset_all && changed_count > 0).then(|| {
            let noun = if changed_count == 1 { "shortcut" } else { "shortcuts" };
            card(12., p.bg_attention_muted, p.border_attention_muted, hstack(12.).justify_between())
                .child(div().child(format!("Reset {changed_count} changed {noun} back to defaults?")))
                .child(
                    hstack(8.)
                        .child(
                            Button::new("confirm-reset-all")
                                .small()
                                .danger()
                                .accessibility_label(format!("Confirm resetting {changed_count} changed {noun}"))
                                .label("Reset all")
                                .on_click(cx.listener(|this, _, _, cx| this.reset_all(cx))),
                        )
                        .child(
                            Button::new("cancel-reset-all")
                                .small()
                                .accessibility_label("Cancel resetting shortcuts")
                                .label("Cancel")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.confirm_reset_all = false;
                                    cx.notify();
                                })),
                        ),
                )
        });

        let (invalid, hide_problems) = match cx.try_global::<crate::keys::Shortcuts>() {
            Some(t) if !t.problems.is_empty() => {
                let hidden: Vec<String> =
                    t.problems.iter().map(|prob| format!("Line {}: {}", prob.line, prob.message)).collect();
                (Some(Self::invalid_entries_box(&t.problems, cx)), hidden)
            }
            _ => (None, vec![]),
        };

        let header_group = group("Keyboard shortcuts", cx)
            .child(toolbar)
            .children(confirm_box)
            .children(invalid)
            .child(settings_file(cx));

        let mut groups: Vec<Div> = global.into_iter().chain([header_group]).collect();
        if filtered.is_empty() {
            groups.push(div().py(px(16.)).text_color(color(p.fg_muted)).child(if self.changed_only {
                "No changed shortcuts."
            } else {
                "No matching shortcuts."
            }));
        } else {
            for chunk in filtered.chunk_by(|a, b| a.1.section == b.1.section) {
                let section = chunk[0].1.section;
                let rows: Vec<_> = chunk.iter().map(|(idx, entry)| self.render_shortcut_row(*idx, entry, cx)).collect();
                groups.push(group(section, cx).children(rows));
            }
        }
        page_filtered("shortcut-settings", groups, &hide_problems, cx).track_focus(&self.focus)
    }
}

#[cfg(test)]
#[path = "shortcuts_checks.rs"]
mod tests;
