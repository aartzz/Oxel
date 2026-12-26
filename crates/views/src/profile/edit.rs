//! Inline profile editor in the left column of the viewer's own profile.

#[cfg(test)]
#[path = "edit_checks.rs"]
mod checks;

use github::profile::{Profile, SocialAccount};
use gpui_kit::{prelude::*, *};
use store::{Change, OutboxEntry, OutboxState};
use sync::{
    Action, Priority,
    me::{
        MAX_BIO_LEN, MAX_SOCIAL_ACCOUNTS, MeChange, ProfileEdit, SCOPE, normalize_social_url, normalize_website,
        social_accounts,
    },
};
use ui::{
    ActiveLook, Button, ButtonVariants, Input, InputEvent, InputState, Octicon, Textarea, TextareaState, color, octicon,
};

use crate::{
    Gap,
    bits::{hstack, strong, vstack},
    hub, leave, refused,
    repos::trouble,
    sign_in::SignInAgain,
};

const GITHUB_PROFILE_SETTINGS: &str = "https://github.com/settings/profile";

/// Events emitted by [`ProfileEditor`] when finished.
pub(super) enum EditorEvent {
    Saved(u64),
    Cancelled,
}

impl EventEmitter<EditorEvent> for ProfileEditor {}

/// Finds the latest failed profile edit in the outbox for `account`, if any.
pub(super) fn failed_profile_edit(account: u64, cx: &App) -> Option<(OutboxEntry, ProfileEdit)> {
    let entries = hub(cx).read(cx).store.outbox(Some(account)).unwrap_or_default();
    entries.into_iter().rev().find_map(|entry| {
        if entry.state != OutboxState::Failed {
            return None;
        }
        let Action::Me { change: MeChange::Profile(edit) } = serde_json::from_str(&entry.action).ok()? else {
            return None;
        };
        Some((entry, edit))
    })
}

fn cached_social_urls(account: u64, profile: &Profile, cx: &App) -> (Vec<String>, bool) {
    let key = social_accounts().key();
    if let Ok(Some(list)) = hub(cx).read(cx).store.page_as::<Vec<SocialAccount>>(account, &key) {
        let urls = list.into_iter().map(|s| s.url).filter(|u| !u.is_empty()).take(MAX_SOCIAL_ACCOUNTS).collect();
        return (urls, true);
    }
    let urls = profile
        .social_accounts
        .iter()
        .map(|s| s.url.clone())
        .filter(|u| !u.is_empty())
        .take(MAX_SOCIAL_ACCOUNTS)
        .collect();
    (urls, false)
}

fn apply_social_diff(base: &[String], edit: &ProfileEdit) -> Vec<String> {
    let mut out: Vec<String> = base.iter().filter(|u| !edit.remove_socials.contains(*u)).cloned().collect();
    for url in &edit.add_socials {
        if !out.contains(url) && out.len() < MAX_SOCIAL_ACCOUNTS {
            out.push(url.clone());
        }
    }
    out
}

/// Inline form replacing the profile sidebar when editing your own profile.
pub(super) struct ProfileEditor {
    account: u64,
    orig_name: String,
    orig_bio: String,
    orig_company: String,
    orig_location: String,
    orig_website: String,
    orig_socials: Vec<String>,
    pronouns: Option<String>,
    name: Entity<InputState>,
    bio: Entity<TextareaState>,
    company: Entity<InputState>,
    location: Entity<InputState>,
    website: Entity<InputState>,
    socials: [Entity<InputState>; MAX_SOCIAL_ACCOUNTS],
    website_error: Option<String>,
    social_errors: [Option<String>; MAX_SOCIAL_ACCOUNTS],
    refusal: Option<String>,
    socials_synced: bool,
    socials_touched: bool,
}

impl ProfileEditor {
    pub(super) fn new(account: u64, profile: &Profile, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let orig_name = profile.name.clone().unwrap_or_default();
        let orig_bio = profile.bio.clone().unwrap_or_default();
        let orig_company = profile.company.clone().unwrap_or_default();
        let orig_location = profile.location.clone().unwrap_or_default();
        let orig_website = profile.website_url.clone().unwrap_or_default();
        let (orig_socials, socials_synced) = cached_social_urls(account, profile, cx);

        if hub(cx).read(cx).engine.has_scope(account, SCOPE) == Some(true) {
            hub(cx).read(cx).engine.want(account, social_accounts(), Priority::Now, 60);
        }

        // Restore typed values if a previous save was refused by GitHub.
        let failed = failed_profile_edit(account, cx);
        let (init_name, init_bio, init_company, init_location, init_website, init_socials, refusal) = match failed {
            Some((entry, edit)) => {
                let err = entry.error.map(|e| refused::sentence(&refused::why(&e)));
                let socials = apply_social_diff(&orig_socials, &edit);
                (
                    edit.name.unwrap_or_else(|| orig_name.clone()),
                    edit.bio.unwrap_or_else(|| orig_bio.clone()),
                    edit.company.unwrap_or_else(|| orig_company.clone()),
                    edit.location.unwrap_or_else(|| orig_location.clone()),
                    edit.blog.unwrap_or_else(|| orig_website.clone()),
                    socials,
                    err,
                )
            }
            None => (
                orig_name.clone(),
                orig_bio.clone(),
                orig_company.clone(),
                orig_location.clone(),
                orig_website.clone(),
                orig_socials.clone(),
                None,
            ),
        };
        let socials_touched = init_socials != orig_socials;

        let make_input = |placeholder: &'static str, initial: String, window: &mut Window, cx: &mut Context<Self>| {
            let input = cx.new(|cx| {
                let mut s = InputState::new(window, cx).placeholder(placeholder);
                if !initial.is_empty() {
                    s = s.default_value(initial);
                }
                s
            });
            cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
            .detach();
            input
        };

        let name = make_input("Name", init_name, window, cx);
        let company = make_input("Company", init_company, window, cx);
        let location = make_input("Location", init_location, window, cx);
        let website = make_input("Website", init_website, window, cx);
        cx.subscribe(&website, |this: &mut Self, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.website_error = None;
                cx.notify();
            }
        })
        .detach();

        let bio = cx.new(|cx| {
            let mut s = TextareaState::new(window, cx).placeholder("Add a bio").rows(3);
            if !init_bio.is_empty() {
                s = s.default_value(init_bio);
            }
            s
        });
        cx.subscribe_in(&bio, window, |_, state, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) {
                let val = state.read(cx).value();
                if val.chars().count() > MAX_BIO_LEN {
                    let clipped: String = val.chars().take(MAX_BIO_LEN).collect();
                    state.update(cx, |s, cx| s.set_value(clipped, window, cx));
                }
                cx.notify();
            }
        })
        .detach();

        let socials: [Entity<InputState>; MAX_SOCIAL_ACCOUNTS] = std::array::from_fn(|i| {
            let initial = init_socials.get(i).cloned().unwrap_or_default();
            let input = make_input("Link to social profile", initial, window, cx);
            cx.subscribe(&input, move |this: &mut Self, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.socials_touched = true;
                    this.social_errors[i] = None;
                    cx.notify();
                }
            })
            .detach();
            input
        });

        let hub_ent = hub(cx).clone();
        cx.subscribe_in(&hub_ent, window, |this: &mut Self, _, change: &Change, window, cx| {
            if let Change::Page(acc, key) = change
                && *acc == this.account
                && *key == social_accounts().key()
                && !this.socials_synced
                && let Ok(Some(list)) = hub(cx).read(cx).store.page_as::<Vec<SocialAccount>>(this.account, key)
            {
                let urls: Vec<String> =
                    list.into_iter().map(|s| s.url).filter(|u| !u.is_empty()).take(MAX_SOCIAL_ACCOUNTS).collect();
                this.orig_socials = urls.clone();
                this.socials_synced = true;
                if !this.socials_touched {
                    for (i, field) in this.socials.iter().enumerate() {
                        let val = urls.get(i).cloned().unwrap_or_default();
                        field.update(cx, |s, cx| s.set_value(val, window, cx));
                    }
                    this.socials_touched = false;
                }
                cx.notify();
            }
        })
        .detach();

        if hub(cx).read(cx).engine.has_scope(account, SCOPE) == Some(true) {
            name.update(cx, |s, cx| s.focus(window, cx));
        }

        Self {
            account,
            orig_name,
            orig_bio,
            orig_company,
            orig_location,
            orig_website,
            orig_socials,
            pronouns: profile.pronouns.clone().filter(|p| !p.trim().is_empty()),
            name,
            bio,
            company,
            location,
            website,
            socials,
            website_error: None,
            social_errors: Default::default(),
            refusal,
            socials_synced,
            socials_touched,
        }
    }

    /// True if any field differs from what was loaded from the profile.
    pub(super) fn is_dirty(&self, cx: &App) -> bool {
        if self.name.read(cx).value().trim() != self.orig_name.trim()
            || self.bio.read(cx).value().trim() != self.orig_bio.trim()
            || self.company.read(cx).value().trim() != self.orig_company.trim()
            || self.location.read(cx).value().trim() != self.orig_location.trim()
            || self.website.read(cx).value().trim() != self.orig_website.trim()
        {
            return true;
        }
        let current_socials: Vec<String> =
            self.socials.iter().map(|s| s.read(cx).value().trim().to_string()).filter(|s| !s.is_empty()).collect();
        current_socials != self.orig_socials
    }

    fn clear_failed(&self, cx: &App) {
        let engine = hub(cx).read(cx).engine.clone();
        let entries = hub(cx).read(cx).store.outbox(Some(self.account)).unwrap_or_default();
        for entry in entries {
            if entry.state == OutboxState::Failed
                && matches!(
                    serde_json::from_str::<Action>(&entry.action),
                    Ok(Action::Me { change: MeChange::Profile(_) })
                )
            {
                let _ = engine.take_back(&entry);
            }
        }
    }

    pub(super) fn save(&mut self, cx: &mut Context<Self>) -> bool {
        if hub(cx).read(cx).engine.has_scope(self.account, SCOPE) != Some(true) {
            return false;
        }
        self.website_error = None;
        self.social_errors = Default::default();

        let mut valid = true;
        let blog = match normalize_website(self.website.read(cx).value().as_ref()) {
            Ok(url) => url,
            Err(msg) => {
                self.website_error = Some(msg.to_string());
                valid = false;
                String::new()
            }
        };

        let mut new_socials = Vec::new();
        for (i, field) in self.socials.iter().enumerate() {
            match normalize_social_url(field.read(cx).value().as_ref()) {
                Ok(url) if !url.is_empty() => {
                    if !new_socials.contains(&url) {
                        new_socials.push(url);
                    }
                }
                Ok(_) => {}
                Err(msg) => {
                    self.social_errors[i] = Some(msg.to_string());
                    valid = false;
                }
            }
        }
        if !valid {
            cx.notify();
            return false;
        }

        let field_diff = |current: &str, orig: &str| {
            let cur = current.trim();
            (cur != orig.trim()).then(|| cur.to_string())
        };
        let orig_blog = normalize_website(&self.orig_website).unwrap_or_else(|_| self.orig_website.trim().to_string());
        let remove_socials: Vec<String> =
            self.orig_socials.iter().filter(|u| !new_socials.contains(*u)).cloned().collect();
        let add_socials: Vec<String> =
            new_socials.iter().filter(|u| !self.orig_socials.contains(*u)).cloned().collect();

        let edit = ProfileEdit {
            name: field_diff(self.name.read(cx).value().as_ref(), &self.orig_name),
            bio: field_diff(self.bio.read(cx).value().as_ref(), &self.orig_bio),
            company: field_diff(self.company.read(cx).value().as_ref(), &self.orig_company),
            location: field_diff(self.location.read(cx).value().as_ref(), &self.orig_location),
            blog: (blog != orig_blog).then_some(blog),
            add_socials,
            remove_socials,
        };

        self.clear_failed(cx);
        if edit.is_empty() {
            cx.emit(EditorEvent::Cancelled);
            return true;
        }
        if let Ok(id) = hub(cx).read(cx).engine.create(self.account, Action::Me { change: MeChange::Profile(edit) }) {
            cx.emit(EditorEvent::Saved(id));
            return true;
        }
        false
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        cx.emit(EditorEvent::Cancelled);
    }

    fn label(text: &'static str, cx: &App) -> Div {
        div()
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color(cx.palette().fg_default))
            .child(text)
    }

    fn change_on_github(id: &'static str, cx: &App) -> Stateful<Div> {
        let p = cx.palette();
        div()
            .id(id)
            .role(Role::Link)
            .aria_label("Change on GitHub")
            .text_size(px(12.))
            .text_color(color(p.fg_link))
            .cursor_pointer()
            .hover(|s| s.underline())
            .on_click(|_, _, cx| leave(GITHUB_PROFILE_SETTINGS, Gap::EditProfile, cx))
            .child("Change on GitHub")
    }

    fn icon_field(icon: Octicon, input: &Entity<InputState>, aria: impl Into<SharedString>, cx: &App) -> Div {
        let p = cx.palette();
        hstack(8.)
            .child(octicon(icon, p.fg_muted).flex_none())
            .child(div().flex_1().min_w_0().child(Input::new(input).aria_label(aria)))
    }
}

impl Render for ProfileEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let has_scope = hub(cx).read(cx).engine.has_scope(self.account, SCOPE) == Some(true);
        if !has_scope {
            let account = self.account;
            let words =
                format!("To edit your profile, sign in again so Oxel can {}.", github::scopes::meanings(&[SCOPE]));
            return vstack(12.)
                .p(px(12.))
                .rounded(px(6.))
                .border_1()
                .border_color(color(p.border_default))
                .child(div().text_size(px(13.)).child(words))
                .child(
                    hstack(8.)
                        .child(Button::new("profile-edit-sign-in").primary().small().label("Sign in again").on_click(
                            move |_, window, cx| {
                                let ask =
                                    SignInAgain { account: Some(account), add: vec![SCOPE.into()], give_up: vec![] };
                                window.dispatch_action(Box::new(ask), cx);
                            },
                        ))
                        .child(
                            Button::new("profile-edit-cancel")
                                .small()
                                .label("Cancel")
                                .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                        ),
                );
        }

        let bio_len = self.bio.read(cx).value().chars().count();
        let bio_count_tint = if bio_len >= MAX_BIO_LEN { p.fg_attention } else { p.fg_muted };

        let social_rows = self.socials.iter().enumerate().map(|(i, field)| {
            let err = self.social_errors[i].clone();
            vstack(4.)
                .child(Self::icon_field(Octicon::Link, field, format!("Social link {}", i + 1), cx))
                .when_some(err, |d, msg| {
                    d.child(div().pl(px(24.)).text_size(px(12.)).text_color(color(p.fg_danger)).child(msg))
                })
        });

        vstack(12.)
            .when_some(self.refusal.as_deref(), |d, err| d.child(trouble(err, cx)))
            .child(vstack(4.).child(Self::label("Name", cx)).child(Input::new(&self.name).aria_label("Name")))
            .child(
                vstack(4.).child(Self::label("Bio", cx)).child(Textarea::new(&self.bio).aria_label("Bio")).child(
                    div()
                        .flex()
                        .justify_end()
                        .text_size(px(12.))
                        .text_color(color(bio_count_tint))
                        .child(format!("{bio_len} / {MAX_BIO_LEN}")),
                ),
            )
            .child(
                vstack(2.)
                    .child(
                        hstack(6.)
                            .child(Self::label("Pronouns", cx))
                            .child(div().flex_1())
                            .child(Self::change_on_github("edit-pronouns", cx)),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(color(if self.pronouns.is_some() { p.fg_default } else { p.fg_muted }))
                            .child(self.pronouns.clone().unwrap_or_else(|| "Not set".into())),
                    ),
            )
            .child(
                // Its value isn't asked for: a sign-in without `read:user` would lose the whole profile over it.
                hstack(6.)
                    .child(Self::label("Public email", cx))
                    .child(div().flex_1())
                    .child(Self::change_on_github("edit-email", cx)),
            )
            .child(Self::icon_field(Octicon::Organization, &self.company, "Company", cx))
            .child(Self::icon_field(Octicon::Location, &self.location, "Location", cx))
            .child(
                vstack(4.)
                    .child(Self::icon_field(Octicon::Link, &self.website, "Website", cx))
                    .when_some(self.website_error.clone(), |d, msg| {
                        d.child(div().pl(px(24.)).text_size(px(12.)).text_color(color(p.fg_danger)).child(msg))
                    }),
            )
            .child(vstack(6.).child(strong("Social accounts")).children(social_rows))
            .child(
                hstack(8.)
                    .pt(px(4.))
                    .child(Button::new("profile-save").primary().small().label("Save").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.save(cx);
                        },
                    )))
                    .child(
                        Button::new("profile-cancel")
                            .small()
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                    ),
            )
    }
}
