//! The dialog that changes a repository's description, link and topics.

use std::time::Duration;

use github::models::Repository;
use gpui_kit::{prelude::*, *};
use serde_json::Value;
use store::Change;
use sync::{
    Action, Priority,
    about::{AboutChange, MAX_TOPICS, clean_topic, topics_like},
};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, Input, InputEvent, InputState, Octicon, WindowExt, color, octicon,
};

use crate::{
    bits::{hstack, one_line, vstack},
    hub,
};

const MAX_DESCRIPTION: usize = 350;

struct AboutForm {
    account: u64,
    repo: String,
    before: (String, String, Vec<String>),
    description: Entity<InputState>,
    homepage: Entity<InputState>,
    topics: Vec<String>,
    typing: Entity<InputState>,
    /// What the suggestions below the field are for.
    asked: String,
    asking: Option<Task<()>>,
}

pub(super) fn open(account: u64, info: &Repository, window: &mut Window, cx: &mut App) {
    let text = |text: &Option<String>| one_line(text.as_deref().unwrap_or_default());
    let before = (text(&info.description), text(&info.homepage), info.topics.clone());
    let repo = info.full_name.clone();
    let form = cx.new(|cx| AboutForm::new(account, repo, before, window, cx));
    let first = form.read(cx).description.clone();
    window.open_dialog(cx, move |dialog, _, _| dialog.title("Edit repository details").w(px(520.)).child(form.clone()));
    // The dialog takes the focus first.
    window.defer(cx, move |window, cx| first.focus_handle(cx).focus(window, cx));
}

impl AboutForm {
    fn new(
        account: u64,
        repo: String,
        before: (String, String, Vec<String>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut field = |text: &str, says: &'static str| {
            let text = text.to_string();
            cx.new(|cx| InputState::new(window, cx).default_value(text).placeholder(says))
        };
        let description = field(&before.0, "Short description of this repository");
        let homepage = field(&before.1, "https://example.com");
        let typing = field("", "Add a topic");
        for field in [&description, &homepage] {
            cx.subscribe_in(field, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                _ => {}
            })
            .detach();
        }
        cx.subscribe_in(&typing, window, |this, field, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                let typed = field.read(cx).value();
                // A space or a comma ends a topic.
                if typed.trim_start().ends_with([' ', ',']) {
                    this.add(&typed, window, cx);
                } else {
                    this.suggest(cx);
                }
            }
            InputEvent::PressEnter { .. } => {
                let typed = field.read(cx).value();
                this.add(&typed, window, cx);
            }
            _ => {}
        })
        .detach();
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| {
            if matches!(change, Change::Page(_, key) if *key == topics_like(&this.asked).key()) {
                cx.notify();
            }
        })
        .detach();
        let topics = before.2.clone();
        Self { account, repo, before, description, homepage, topics, typing, asked: String::new(), asking: None }
    }

    fn add(&mut self, typed: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(topic) = clean_topic(typed) else { return };
        if self.topics.len() < MAX_TOPICS && !self.topics.contains(&topic) {
            self.topics.push(topic);
        }
        self.typing.update(cx, |field, cx| field.set_value("", window, cx));
        self.asked.clear();
        self.asking = None;
        cx.notify();
    }

    /// Asks GitHub once the user stops typing: it takes only 30 searches a minute.
    fn suggest(&mut self, cx: &mut Context<Self>) {
        let typed = clean_topic(&self.typing.read(cx).value()).unwrap_or_default();
        self.asking = (typed.len() > 1).then(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(400)).await;
                let _ = this.update(cx, |this, cx| {
                    hub(cx).read(cx).engine.want(this.account, topics_like(&typed), Priority::Now, 24 * 60 * 60);
                    this.asked = typed;
                    cx.notify();
                });
            })
        });
        cx.notify();
    }

    fn suggestions(&self, cx: &App) -> Vec<String> {
        if self.asked.is_empty() {
            return vec![];
        }
        let found = hub(cx).read(cx).saved::<Value>(self.account, &topics_like(&self.asked));
        let names = found.iter().flat_map(|doc| doc["items"].as_array().into_iter().flatten());
        let names = names.filter_map(|topic| topic["name"].as_str().map(str::to_string));
        names.filter(|name| !self.topics.contains(name)).take(6).collect()
    }

    /// Only what is different now.
    fn change(&self, cx: &App) -> AboutChange {
        let changed = |field: &Entity<InputState>, before: &str| {
            let now = field.read(cx).value().trim().to_string();
            (now != before).then_some(now)
        };
        AboutChange {
            description: changed(&self.description, &self.before.0),
            homepage: changed(&self.homepage, &self.before.1),
            topics: (self.topics != self.before.2).then(|| self.topics.clone()),
        }
    }

    fn too_long(&self, cx: &App) -> bool {
        self.description.read(cx).value().trim().chars().count() > MAX_DESCRIPTION
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A topic that was typed but not added counts too.
        let typed = self.typing.read(cx).value();
        self.add(&typed, window, cx);
        if self.too_long(cx) {
            return;
        }
        let change = self.change(cx);
        if !change.is_empty() {
            let _ = hub(cx).read(cx).engine.act(self.account, Action::About { repo: self.repo.clone(), change });
        }
        window.close_dialog(cx);
    }
}

impl Render for AboutForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let label = |text: &'static str| div().font_weight(FontWeight::SEMIBOLD).child(text);
        let note = |text: String, hex| div().text_size(px(12.)).text_color(color(hex)).child(text);
        let chip = |topic: &str| {
            hstack(4.)
                .h(px(24.))
                .px(px(10.))
                .rounded_full()
                .bg(color(p.bg_accent_muted))
                .text_color(color(p.fg_accent))
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .child(topic.to_string())
        };
        let long = self.too_long(cx);
        let topics = self.topics.iter().enumerate().map(|(i, topic)| {
            chip(topic)
                .id(("topic", i))
                .role(Role::Button)
                .aria_label(format!("Remove {topic}"))
                .child(octicon(Octicon::X, p.fg_accent).size(px(12.)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.topics.remove(i);
                    cx.notify();
                }))
        });
        let topics: Vec<_> = topics.collect();
        let more = self.suggestions(cx).into_iter().enumerate().map(|(i, topic)| {
            chip(&topic)
                .id(("suggested", i))
                .role(Role::Button)
                .aria_label(format!("Add {topic}"))
                .bg(color(p.bg_neutral_muted))
                .text_color(color(p.fg_default))
                .child(octicon(Octicon::Plus, p.fg_muted).size(px(12.)))
                .on_click(cx.listener(move |this, _, window, cx| this.add(&topic, window, cx)))
        });
        let more: Vec<_> = more.collect();
        let full = self.topics.len() >= MAX_TOPICS;
        vstack(16.)
            .py(px(8.))
            .child(
                vstack(6.)
                    .child(label("Description"))
                    .child(Input::new(&self.description).aria_label("Description"))
                    .when(long, |d| d.child(note("GitHub takes up to 350 characters.".into(), p.fg_danger))),
            )
            .child(vstack(6.).child(label("Website")).child(Input::new(&self.homepage).aria_label("Website")))
            .child(
                vstack(8.)
                    .child(label("Topics"))
                    .when(!topics.is_empty(), |d| d.child(hstack(6.).flex_wrap().children(topics)))
                    .when(!full, |d| d.child(Input::new(&self.typing).aria_label("Add a topic")))
                    .when(full, |d| d.child(note(format!("GitHub takes up to {MAX_TOPICS} topics."), p.fg_muted)))
                    .when(!more.is_empty(), |d| d.child(hstack(6.).flex_wrap().children(more))),
            )
            .child(
                hstack(8.)
                    .justify_end()
                    .child(Button::new("cancel").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
                    .child(
                        Button::new("save-about")
                            .primary()
                            .label("Save changes")
                            .disabled(long)
                            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::{super::testing, *};

    #[gpui_kit::test]
    fn only_what_changed_is_sent(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        testing::install(dir.path(), cx);
        let window = cx.add_window(|window, cx| {
            let before = ("Flies".into(), String::new(), vec!["rust".into()]);
            AboutForm::new(1, "acme/rocket".into(), before, window, cx)
        });
        window
            .update(cx, |form, window, cx| {
                assert!(form.change(cx).is_empty());
                form.typing.read(cx).focus_handle(cx).focus(window, cx);
            })
            .unwrap();
        // The comma ends the first one, Return the second. The third is there already.
        for typed in ["Space Flight,", "moon", "rust"] {
            cx.write_to_clipboard(ClipboardItem::new_string(typed.into()));
            cx.simulate_keystrokes(window.into(), "secondary-v enter");
            cx.run_until_parked();
        }
        window
            .update(cx, |form, window, cx| {
                let topics = Some(vec!["rust".into(), "space-flight".into(), "moon".into()]);
                assert_eq!(form.change(cx), AboutChange { topics, ..Default::default() });
                form.description.update(cx, |field, cx| field.set_value("x".repeat(351), window, cx));
                assert!(form.too_long(cx));
            })
            .unwrap();
    }
}
