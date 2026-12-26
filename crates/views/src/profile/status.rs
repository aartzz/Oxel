//! The user's status: shown on profiles and edited in the "Edit status" dialog.

#[cfg(test)]
#[path = "status_checks.rs"]
mod checks;

use github::profile::{Person, Profile, ProfileAnswer, Status};
use gpui_kit::{prelude::*, *};
use store::{Change, OutboxEntry, OutboxState};
use sync::{
    Action, Priority,
    me::{Expiry, MAX_MESSAGE_LEN, MeChange, SCOPE, StatusInput, expires_at_local},
    profile as wants,
};
use ui::{
    ActiveLook, Button, ButtonVariants, Checkbox, Disableable, DropdownMenu, Input, InputEvent, InputState, Octicon,
    WindowExt, color, menu_item, octicon, time,
};

use crate::{
    bits::{hstack, tag, vstack},
    editor::EMOJIS,
    hub, refused,
    repos::trouble,
    sign_in::SignInAgain,
};

/// Suggestions shown in the dialog, matching github.com.
const SUGGESTIONS: &[(&str, &str, &str)] = &[
    ("palm_tree", "🌴", "On vacation"),
    ("face_with_thermometer", "🤒", "Out sick"),
    ("house", "🏠", "Working from home"),
    ("dart", "🎯", "Focusing"),
];

/// Common emojis shown in the picker grid before searching.
const COMMON_EMOJIS: &[(&str, &str)] = &[
    ("dart", "🎯"),
    ("palm_tree", "🌴"),
    ("face_with_thermometer", "🤒"),
    ("house", "🏠"),
    ("rocket", "🚀"),
    ("computer", "💻"),
    ("coffee", "☕"),
    ("headphones", "🎧"),
    ("bulb", "💡"),
    ("speech_balloon", "💬"),
    ("sparkles", "✨"),
    ("fire", "🔥"),
    ("calendar", "📆"),
    ("airplane", "✈️"),
    ("eyes", "👀"),
    ("sleeping", "😴"),
    ("tada", "🎉"),
    ("heart", "❤️"),
];

/// Returns the signed-in account's active (non-expired) status from the cache, if any.
pub fn active_status(account: u64, login: &str, cx: &App) -> Option<Status> {
    let saved = hub(cx).read(cx).saved::<ProfileAnswer>(account, &wants::profile(login))?;
    let status = saved.repository_owner.as_ref()?.status.as_ref()?;
    status.is_active(time::now()).then(|| status.clone())
}

/// Finds the latest failed status change in the outbox for `account`, if any.
pub(crate) fn failed_status(account: u64, cx: &App) -> Option<(OutboxEntry, StatusInput)> {
    let entries = hub(cx).read(cx).store.outbox(Some(account)).unwrap_or_default();
    entries.into_iter().rev().find_map(|entry| {
        if entry.state != OutboxState::Failed {
            return None;
        }
        let Action::Me { change: MeChange::Status(input) } = serde_json::from_str(&entry.action).ok()? else {
            return None;
        };
        Some((entry, input))
    })
}

/// Looks up the unicode glyph for a `:shortcode:` using the editor's table.
fn glyph_for(emoji: &str) -> Option<String> {
    let trimmed = emoji.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(name) = trimmed.strip_prefix(':').and_then(|s| s.strip_suffix(':')) {
        return EMOJIS.iter().find(|(n, _)| *n == name).map(|(_, g)| (*g).to_string());
    }
    Some(trimmed.to_string())
}

/// The status box on a person's profile column.
///
/// Expired statuses are never shown. For the viewer's own profile, clicking opens the "Edit status"
/// dialog (showing "Set status" when there is none).
pub(super) fn profile_box(account: u64, profile: &Profile, cx: &App) -> Option<AnyElement> {
    let p = cx.palette();
    let active = profile.status.as_ref().filter(|s| s.is_active(time::now()));
    let Some(status) = active else {
        if !profile.is_viewer {
            return None;
        }
        let login = profile.login.clone();
        return Some(
            hstack(8.)
                .id("profile-status")
                .role(Role::Button)
                .aria_label("Set status")
                .px(px(10.))
                .py(px(6.))
                .rounded(px(6.))
                .border_1()
                .border_color(color(p.border_default))
                .text_size(px(12.))
                .text_color(color(p.fg_muted))
                .cursor_pointer()
                .hover(|s| s.bg(color(p.control_transparent_bg_hover)).text_color(color(p.fg_default)))
                .on_click(move |_, window, cx| open_status_dialog(account, &login, window, cx))
                .child(octicon(Octicon::Smiley, p.fg_muted))
                .child("Set status")
                .into_any_element(),
        );
    };

    let emoji = status.emoji();
    let busy = status.indicates_limited_availability;
    let message = status.message.as_deref().map(str::trim).filter(|m| !m.is_empty());
    let org_name = status.organization.as_ref().map(|o| o.shown_name().to_string()).filter(|n| !n.is_empty());

    let border = if busy { p.border_attention_emphasis } else { p.border_default };
    let content = vstack(4.)
        .min_w_0()
        .flex_1()
        .child(
            hstack(8.)
                .min_w_0()
                .child(if emoji.is_empty() {
                    octicon(Octicon::Smiley, if busy { p.fg_attention } else { p.fg_muted }).into_any_element()
                } else {
                    div().flex_none().text_size(px(14.)).child(emoji).into_any_element()
                })
                .when_some(message, |d, msg| d.child(div().min_w_0().flex_1().child(msg.to_string())))
                .when(busy, |d| d.child(tag("Busy", p.fg_attention, p.border_attention_muted))),
        )
        .when_some(org_name, |d, name| {
            d.child(
                hstack(4.)
                    .text_size(px(12.))
                    .text_color(color(p.fg_muted))
                    .child(octicon(Octicon::Organization, p.fg_muted).size(px(12.)))
                    .child(div().min_w_0().truncate().child(name)),
            )
        });

    let box_div = div()
        .id("profile-status")
        .px(px(10.))
        .py(px(6.))
        .rounded(px(6.))
        .border_1()
        .border_color(color(border))
        .when(busy, |d| d.bg(color(p.bg_attention_muted)))
        .text_size(px(12.))
        .child(content);

    if profile.is_viewer {
        let login = profile.login.clone();
        Some(
            box_div
                .role(Role::Button)
                .aria_label("Edit status")
                .cursor_pointer()
                .hover(|s| s.border_color(color(p.border_emphasis)))
                .on_click(move |_, window, cx| open_status_dialog(account, &login, window, cx))
                .into_any_element(),
        )
    } else {
        Some(box_div.into_any_element())
    }
}

/// Opens the "Edit status" dialog for `account`.
pub fn open_status_dialog(account: u64, login: &str, window: &mut Window, cx: &mut App) {
    let login = login.to_string();
    let view = cx.new(|cx| StatusDialog::new(account, login, window, cx));
    window.open_dialog(cx, move |dialog, _, _| {
        // Return in the message field saves via `StatusDialog::save`, not the dialog's default OK.
        dialog.title("Edit status").w(px(480.)).on_ok(|_, _, _| false).keyboard(true).child(view.clone())
    });
}

/// Dialog view for editing or clearing the signed-in user's status.
pub struct StatusDialog {
    account: u64,
    login: String,
    message: Entity<InputState>,
    emoji_search: Entity<InputState>,
    /// Selected shortcode such as `:rocket:`, or literal character.
    emoji: Option<String>,
    /// Rendered unicode glyph for display.
    emoji_glyph: Option<String>,
    emoji_open: bool,
    busy: bool,
    /// When the status that is there ends, so that changing its words doesn't make it last forever.
    kept_end: Option<String>,
    /// `None` leaves the end as it is.
    expiry: Option<Expiry>,
    /// Selected organization `(id, login, display_name)`, or `None` for everyone.
    org: Option<(String, String, String)>,
    /// Organizations the user belongs to, loaded from their profile.
    orgs: Vec<Person>,
    /// True when an active status currently exists on the profile.
    has_existing: bool,
    /// Refusal message if a previous save failed.
    refusal: Option<String>,
}

impl StatusDialog {
    pub fn new(account: u64, login: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let profile_want = wants::profile(&login);
        let profile =
            hub(cx).read(cx).saved::<ProfileAnswer>(account, &profile_want).and_then(|a| a.repository_owner.clone());
        if profile.is_none() {
            hub(cx).read(cx).engine.want(account, profile_want, Priority::Now, 60);
        }
        let orgs = profile.as_ref().map(|p| p.organizations.iter().cloned().collect()).unwrap_or_default();
        let active = profile.as_ref().and_then(|p| p.status.as_ref()).filter(|s| s.is_active(time::now())).cloned();
        let has_existing = active.is_some();

        // If a previous status change was refused, restore the user's typed words and choices.
        let failed = failed_status(account, cx);
        let (init_emoji, init_glyph, init_msg, init_busy, init_org, end, refusal) = match failed {
            Some((entry, input)) => {
                let glyph = input.emoji_glyph.clone().or_else(|| input.emoji.as_deref().and_then(glyph_for));
                let org = input.organization_id.map(|id| {
                    let login = input.organization_login.unwrap_or_default();
                    let name = input.organization_name.unwrap_or_else(|| login.clone());
                    (id, login, name)
                });
                let err = entry.error.map(|e| refused::sentence(&refused::why(&e)));
                let end = input.expires_at;
                (input.emoji, glyph, input.message.unwrap_or_default(), input.limited_availability, org, end, err)
            }
            None => match active {
                Some(status) => {
                    let glyph = {
                        let g = status.emoji();
                        (!g.is_empty()).then_some(g)
                    };
                    let emoji = status.emoji.or_else(|| glyph.clone());
                    let org = status.organization.map(|o| {
                        let shown = o.shown_name().to_string();
                        (o.id, o.login, shown)
                    });
                    let busy = status.indicates_limited_availability;
                    (emoji, glyph, status.message.unwrap_or_default(), busy, org, status.expires_at, None)
                }
                None => (None, None, String::new(), false, None, None, None),
            },
        };
        let kept_end = end.filter(|at| time::parse(at).is_some_and(|at| at > time::now()));

        let message = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder("What's happening?");
            if !init_msg.is_empty() {
                input = input.default_value(init_msg);
            }
            input
        });
        cx.subscribe_in(&message, window, |this: &mut Self, state, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                let val = state.read(cx).value();
                if val.chars().count() > MAX_MESSAGE_LEN {
                    let clipped: String = val.chars().take(MAX_MESSAGE_LEN).collect();
                    state.update(cx, |s, cx| s.set_value(clipped, window, cx));
                }
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.save(window, cx),
            _ => {}
        })
        .detach();

        let emoji_search = cx.new(|cx| InputState::new(window, cx).placeholder("Search emoji…"));
        cx.subscribe(&emoji_search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();

        let hub_ent = hub(cx).clone();
        cx.subscribe(&hub_ent, |this: &mut Self, _, change: &Change, cx| {
            if let Change::Page(acc, key) = change
                && *acc == this.account
                && *key == wants::profile(&this.login).key()
                && let Some(saved) = hub(cx).read(cx).saved::<ProfileAnswer>(this.account, &wants::profile(&this.login))
                && let Some(owner) = &saved.repository_owner
            {
                this.orgs = owner.organizations.iter().cloned().collect();
                this.has_existing = owner.status.as_ref().is_some_and(|s| s.is_active(time::now()));
                cx.notify();
            }
        })
        .detach();

        if hub(cx).read(cx).engine.has_scope(account, SCOPE) == Some(true) {
            message.update(cx, |input, cx| input.focus(window, cx));
        }

        Self {
            account,
            login,
            message,
            emoji_search,
            emoji: init_emoji,
            emoji_glyph: init_glyph,
            emoji_open: false,
            busy: init_busy,
            expiry: kept_end.is_none().then_some(Expiry::Never),
            kept_end,
            org: init_org,
            orgs,
            has_existing,
            refusal,
        }
    }

    fn clear_failed(&self, cx: &App) {
        let engine = hub(cx).read(cx).engine.clone();
        let entries = hub(cx).read(cx).store.outbox(Some(self.account)).unwrap_or_default();
        for entry in entries {
            if entry.state == OutboxState::Failed
                && matches!(
                    serde_json::from_str::<Action>(&entry.action),
                    Ok(Action::Me { change: MeChange::Status(_) })
                )
            {
                let _ = engine.take_back(&entry);
            }
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if hub(cx).read(cx).engine.has_scope(self.account, SCOPE) != Some(true) {
            return;
        }
        let text = self.message.read(cx).value().trim().to_string();
        let msg = (!text.is_empty()).then_some(text);
        let input = StatusInput {
            emoji: self.emoji.clone(),
            emoji_glyph: self.emoji_glyph.clone(),
            message: msg,
            limited_availability: self.busy,
            expires_at: self.expiry.map_or_else(|| self.kept_end.clone(), expires_at_local),
            organization_id: self.org.as_ref().map(|(id, ..)| id.clone()),
            organization_login: self.org.as_ref().map(|(_, login, _)| login.clone()),
            organization_name: self.org.as_ref().map(|(_, _, name)| name.clone()),
        };
        if input.is_clear() && !self.has_existing {
            return;
        }
        self.clear_failed(cx);
        let _ = hub(cx).read(cx).engine.act(self.account, Action::Me { change: MeChange::Status(input) });
        window.close_dialog(cx);
    }

    fn clear_status(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_failed(cx);
        let _ =
            hub(cx).read(cx).engine.act(self.account, Action::Me { change: MeChange::Status(StatusInput::clear()) });
        window.close_dialog(cx);
    }

    fn pick_emoji(&mut self, name: &str, glyph: &str, cx: &mut Context<Self>) {
        self.emoji = Some(format!(":{name}:"));
        self.emoji_glyph = Some(glyph.to_string());
        self.emoji_open = false;
        cx.notify();
    }

    fn apply_suggestion(&mut self, name: &str, glyph: &str, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.emoji = Some(format!(":{name}:"));
        self.emoji_glyph = Some(glyph.to_string());
        self.emoji_open = false;
        self.message.update(cx, |input, cx| input.set_value(text.to_string(), window, cx));
        cx.notify();
    }

    fn render_emoji_picker(&self, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let query = self.emoji_search.read(cx).value().trim().to_lowercase();
        let items: Vec<(&'static str, &'static str)> = if query.is_empty() {
            COMMON_EMOJIS.to_vec()
        } else {
            EMOJIS.iter().copied().filter(|(name, _)| name.contains(query.as_str())).take(24).collect()
        };
        let grid = hstack(4.).flex_wrap().children(items.into_iter().enumerate().map(|(i, (name, glyph))| {
            div()
                .id(("emoji-pick", i))
                .role(Role::Button)
                .aria_label(format!(":{name}:"))
                .size(px(32.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .text_size(px(16.))
                .cursor_pointer()
                .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                .on_click(cx.listener(move |this, _, _, cx| this.pick_emoji(name, glyph, cx)))
                .child(glyph)
        }));
        vstack(8.)
            .p(px(10.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .bg(color(p.bg_muted))
            .child(
                hstack(8.).child(div().flex_1().child(Input::new(&self.emoji_search).aria_label("Search emoji"))).when(
                    self.emoji.is_some(),
                    |d| {
                        d.child(Button::new("emoji-clear").small().label("Remove").on_click(cx.listener(
                            |this, _, _, cx| {
                                this.emoji = None;
                                this.emoji_glyph = None;
                                this.emoji_open = false;
                                cx.notify();
                            },
                        )))
                    },
                ),
            )
            .child(if query.is_empty() || EMOJIS.iter().any(|(n, _)| n.contains(query.as_str())) {
                grid.into_any_element()
            } else {
                div().text_size(px(12.)).text_color(color(p.fg_muted)).child("No matching emoji.").into_any_element()
            })
    }
}

impl Render for StatusDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let body = vstack(14.).py(px(8.));
        let has_scope = hub(cx).read(cx).engine.has_scope(self.account, SCOPE) == Some(true);
        if !has_scope {
            let account = self.account;
            let words =
                format!("To set your status, sign in again so Oxel can {}.", github::scopes::meanings(&[SCOPE]));
            let sign_in =
                Button::new("status-sign-in").primary().label("Sign in again").on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    let ask = SignInAgain { account: Some(account), add: vec![SCOPE.into()], give_up: vec![] };
                    window.dispatch_action(Box::new(ask), cx);
                });
            let cancel = Button::new("status-cancel").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx));
            return body
                .child(div().text_size(px(14.)).child(words))
                .child(hstack(8.).justify_end().child(cancel).child(sign_in));
        }

        let len = self.message.read(cx).value().chars().count();
        let show_count = len >= MAX_MESSAGE_LEN - 20;
        let can_save =
            self.has_existing || self.busy || self.emoji.is_some() || !self.message.read(cx).value().trim().is_empty();

        let emoji_btn = div()
            .id("status-emoji")
            .role(Role::Button)
            .aria_label("Choose emoji")
            .size(px(32.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .border_1()
            .border_color(color(if self.emoji_open { p.border_accent_emphasis } else { p.border_default }))
            .cursor_pointer()
            .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
            .on_click(cx.listener(|this, _, window, cx| {
                this.emoji_open = !this.emoji_open;
                if this.emoji_open {
                    this.emoji_search.update(cx, |s, cx| s.focus(window, cx));
                }
                cx.notify();
            }))
            .child(match &self.emoji_glyph {
                Some(glyph) => div().text_size(px(16.)).child(glyph.clone()).into_any_element(),
                None => octicon(Octicon::Smiley, p.fg_muted).into_any_element(),
            });

        let suggestions = div().grid().grid_cols(2).gap(px(6.)).children(SUGGESTIONS.iter().enumerate().map(
            |(i, &(name, glyph, text))| {
                hstack(6.)
                    .id(("status-suggest", i))
                    .role(Role::Button)
                    .aria_label(text)
                    .px(px(8.))
                    .py(px(5.))
                    .rounded(px(6.))
                    .text_size(px(12.))
                    .text_color(color(p.fg_muted))
                    .cursor_pointer()
                    .hover(|s| s.bg(color(p.control_transparent_bg_hover)).text_color(color(p.fg_default)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_suggestion(name, glyph, text, window, cx);
                    }))
                    .child(glyph)
                    .child(text)
            },
        ));

        let view = cx.weak_entity();
        let current_expiry = self.expiry;
        let kept = self.kept_end.as_deref().and_then(time::parse).map(|at| {
            let now = time::now();
            time::until(at, now, time::local_offset())
        });
        let expiry_label = match (current_expiry, &kept) {
            (Some(chosen), _) => chosen.label().to_string(),
            (None, kept) => kept.clone().unwrap_or_default(),
        };
        let expiry_menu = Button::new("status-expiry")
            .small()
            .label(expiry_label)
            .child(octicon(Octicon::TriangleDown, p.fg_muted).size(px(12.)))
            .dropdown_menu(move |mut menu, _, _| {
                if let Some(kept) = &kept {
                    let view = view.clone();
                    let icon = current_expiry.is_none().then_some(Octicon::Check);
                    menu = menu.item(menu_item(kept.clone(), icon).on_click(move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.expiry = None;
                            cx.notify();
                        });
                    }));
                }
                for opt in Expiry::ALL {
                    let view = view.clone();
                    let icon = (Some(opt) == current_expiry).then_some(Octicon::Check);
                    menu = menu.item(menu_item(opt.label(), icon).on_click(move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.expiry = Some(opt);
                            cx.notify();
                        });
                    }));
                }
                menu
            });

        let view = cx.weak_entity();
        let current_org = self.org.clone();
        let orgs = self.orgs.clone();
        let org_label = current_org.as_ref().map_or_else(|| "Everyone".to_string(), |(_, _, name)| name.clone());
        let visible_menu = Button::new("status-visible")
            .small()
            .label(org_label)
            .child(octicon(Octicon::TriangleDown, p.fg_muted).size(px(12.)))
            .dropdown_menu(move |mut menu, _, _| {
                let view_all = view.clone();
                let icon = current_org.is_none().then_some(Octicon::Check);
                menu = menu.item(menu_item("Everyone", icon).on_click(move |_, _, cx| {
                    let _ = view_all.update(cx, |this, cx| {
                        this.org = None;
                        cx.notify();
                    });
                }));
                for org in &orgs {
                    if org.id.is_empty() {
                        continue;
                    }
                    let id = org.id.clone();
                    let login = org.login.clone();
                    let name = org.name.as_deref().filter(|n| !n.trim().is_empty()).unwrap_or(&org.login).to_string();
                    let chosen = current_org.as_ref().is_some_and(|(cur, ..)| cur == &id);
                    let view = view.clone();
                    let label = name.clone();
                    menu = menu.item(menu_item(label, chosen.then_some(Octicon::Check)).on_click(move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.org = Some((id.clone(), login.clone(), name.clone()));
                            cx.notify();
                        });
                    }));
                }
                menu
            });

        let cancel = Button::new("status-cancel").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx));
        let save = Button::new("status-save")
            .primary()
            .label("Set status")
            .disabled(!can_save)
            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx)));

        body.when_some(self.refusal.as_deref(), |d, err| d.child(trouble(err, cx)))
            .child(
                vstack(4.)
                    .child(
                        hstack(8.)
                            .child(emoji_btn)
                            .child(div().flex_1().child(Input::new(&self.message).aria_label("What's happening?"))),
                    )
                    .when(show_count, |d| {
                        let tint = if len >= MAX_MESSAGE_LEN { p.fg_attention } else { p.fg_muted };
                        d.child(
                            div()
                                .flex()
                                .justify_end()
                                .text_size(px(12.))
                                .text_color(color(tint))
                                .child(format!("{len} / {MAX_MESSAGE_LEN}")),
                        )
                    }),
            )
            .when(self.emoji_open, |d| d.child(self.render_emoji_picker(cx)))
            .child(vstack(4.).child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child("Suggestions")).child(suggestions))
            .child(
                vstack(4.)
                    .pt(px(4.))
                    .border_t_1()
                    .border_color(color(p.border_muted))
                    .child(
                        Checkbox::new("status-busy")
                            .label("Busy")
                            .checked(self.busy)
                            .on_click(cx.listener(|this, checked, _, cx| {
                                this.busy = *checked;
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .pl(px(24.))
                            .text_size(px(12.))
                            .text_color(color(p.fg_muted))
                            .child("When others mention you, assign you, or request your review, GitHub lets them know that you have limited availability."),
                    ),
            )
            .child(
                hstack(16.)
                    .pt(px(8.))
                    .border_t_1()
                    .border_color(color(p.border_muted))
                    .child(hstack(8.).child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child("Clear status")).child(expiry_menu))
                    .child(hstack(8.).child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child("Visible to")).child(visible_menu)),
            )
            .child(
                hstack(8.)
                    .pt(px(8.))
                    .when(self.has_existing, |d| {
                        d.child(
                            Button::new("status-clear")
                                .label("Clear status")
                                .on_click(cx.listener(|this, _, window, cx| this.clear_status(window, cx))),
                        )
                    })
                    .child(div().flex_1())
                    .child(cancel)
                    .child(save),
            )
    }
}
