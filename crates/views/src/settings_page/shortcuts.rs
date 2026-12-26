//! The shortcut that shows Oxel from any app, and where the others are.

use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Button, Octicon, color};

use super::rows::{group, page, row, set, settings_file};
use crate::{
    bits::{hstack, icon_button},
    hub,
};

pub struct Shortcuts {
    /// While the user presses the keys for the shortcut that shows Oxel.
    recording: Option<Subscription>,
    focus: FocusHandle,
}

impl Shortcuts {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self { recording: None, focus: cx.focus_handle() }
    }

    fn record(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let focus = self.focus.clone();
        focus.focus(window, cx);
        self.recording = Some(cx.intercept_keystrokes(move |event, window, cx| {
            let keys = &event.keystroke;
            // Somewhere else by now: those keys aren't meant for this.
            let left = !focus.contains_focused(window, cx);
            if !left {
                cx.stop_propagation();
            }
            let held = keys.modifiers.control || keys.modifiers.alt || keys.modifiers.platform;
            let stop = left || keys.key == "escape";
            if stop || held {
                let keys = keys.unparse(OperatingSystem::Mac);
                // Not from inside the interceptor that this removes.
                let this = this.clone();
                cx.defer(move |cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.recording = None;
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

    fn global_row(&self, shortcut: &str, cx: &mut Context<Self>) -> Div {
        let shown = Keystroke::parse_with_os(shortcut, OperatingSystem::Mac)
            .map_or(shortcut.to_string(), |keys| keys.display(OperatingSystem::Mac).to_string());
        let text = match (self.recording.is_some(), shortcut) {
            (true, _) => "Press the keys…".into(),
            (_, "") => "Record shortcut".into(),
            _ => shown,
        };
        let record = Button::new("record-shortcut").small().label(text).on_click(cx.listener(|this, _, window, cx| {
            match this.recording.take() {
                Some(_) => cx.notify(),
                None => this.record(window, cx),
            }
        }));
        let clear = icon_button("clear-shortcut", Octicon::X, "Remove shortcut", cx.palette())
            .on_click(|_, _, cx| set(&["global_shortcut"], "", cx));
        let control = hstack(4.).child(record).when(!shortcut.is_empty(), |d| d.child(clear));
        row("Shortcut to show Oxel", "Works in every app. Press it again to hide Oxel.", false, control, cx)
    }
}

impl Render for Shortcuts {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shortcut = hub(cx).read(cx).settings.global_shortcut.clone();
        let global = cfg!(target_os = "macos").then(|| group("Everywhere", cx).child(self.global_row(&shortcut, cx)));
        let help = "Shortcuts inside Oxel are edited in the settings file, below [keys].";
        let inside = group("Keyboard shortcuts", cx)
            .child(div().text_color(color(cx.palette().fg_muted)).child(help))
            .child(settings_file(cx));
        let mut groups: Vec<_> = global.into_iter().chain([inside]).collect();
        if let Some(table) = cx.try_global::<crate::keys::Shortcuts>() {
            if !table.1.is_empty() {
                let mine = table.1.iter().map(|(name, binding)| crate::keys::row(name.clone(), binding));
                groups.push(group("From your settings file, instead of the defaults below", cx).children(mine));
            }
            for keys in table.0.chunk_by(|a, b| a.section == b.section) {
                groups.push(
                    group(keys[0].section, cx)
                        .children(keys.iter().map(|k| crate::keys::row(k.name.into(), &k.binding))),
                );
            }
        }
        page("shortcut-settings", groups, cx).track_focus(&self.focus)
    }
}
