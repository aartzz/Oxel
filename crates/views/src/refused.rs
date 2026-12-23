//! What to do when an organization keeps Oxel out, in words that help.

use gpui_kit::{prelude::*, *};
use store::OutboxEntry;
use ui::{ActiveLook, Button, Octicon, color, octicon};

use crate::{
    bits::{hstack, vstack},
    hub,
};

#[derive(Debug, PartialEq)]
pub struct Refusal {
    pub text: String,
    pub action: &'static str,
    pub url: String,
}

/// Where someone sees what Oxel may do, organization by organization.
fn app_settings() -> String {
    format!("https://github.com/settings/connections/applications/{}", github::auth::CLIENT_ID)
}

/// GitHub's answers when an organization hasn't approved Oxel, or wants its own sign-in.
pub fn explain(error: &str) -> Option<Refusal> {
    if error.contains("OAuth App access restrictions") {
        // "… credentials, the `acme` organization has enabled …"
        let name = error.split('`').nth(1).filter(|name| !name.is_empty());
        let who = name.map_or("This organization".into(), |name| format!("The organization {name}"));
        return Some(Refusal {
            text: format!("{who} only lets in apps it approved. You can ask its owners to approve Oxel."),
            action: "Request access on GitHub",
            url: app_settings(),
        });
    }
    if error.contains("needs single sign-on") {
        // Only a link to GitHub itself, whatever the answer said.
        let link = error.rsplit(": ").next().filter(|url| url.starts_with("https://github.com/")).map(String::from);
        return Some(Refusal {
            text:
                "This organization uses its own sign-in. Sign in to it on GitHub and allow Oxel there, then try again."
                    .into(),
            action: "Sign in on GitHub",
            url: link.unwrap_or_else(app_settings),
        });
    }
    None
}

/// Why something was refused, to go inside a sentence.
pub fn why(error: &str) -> String {
    explain(error).map_or_else(|| error.into(), |refusal| refusal.text.trim_end_matches('.').into())
}

/// `not found` → `Not found.`
fn sentence(error: &str) -> String {
    let mut letters = error.trim_end_matches('.').chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).chain(['.']).collect()).unwrap_or_default()
}

/// A failed page: the reason, and a way out if there is one.
pub fn failed(error: &str, icon: Octicon, cx: &App) -> Div {
    let p = cx.palette();
    let refusal = explain(error);
    let text = refusal.as_ref().map_or_else(|| sentence(error), |refusal| refusal.text.clone());
    vstack(10.)
        .items_center()
        .child(octicon(icon, p.fg_muted).size(px(24.)))
        .child(div().max_w(px(520.)).text_center().text_color(color(p.fg_muted)).child(text))
        .children(refusal.map(|refusal| {
            Button::new("refused").small().icon(Octicon::LinkExternal).label(refusal.action).on_click(
                move |_, _, cx| {
                    cx.open_url(&refusal.url);
                },
            )
        }))
}

/// Refused outbox changes as a stack of danger banners with "Try again" and "Dismiss".
pub fn banners(list: &[(OutboxEntry, String)], cx: &App) -> Option<Div> {
    let p = cx.palette();
    let banner = |(entry, label): &(OutboxEntry, String)| {
        let why = why(entry.error.as_deref().unwrap_or_default());
        let (again, away) = (entry.clone(), entry.clone());
        hstack(12.)
            .px(px(12.))
            .py(px(8.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_danger_muted))
            .bg(color(p.bg_danger_muted))
            .child(octicon(Octicon::Alert, p.fg_danger))
            .child(div().flex_1().min_w_0().child(format!("{label}: {why}.")))
            .child(Button::new(("retry", entry.id as u64)).small().label("Try again").on_click(move |_, _, cx| {
                let _ = hub(cx).read(cx).engine.retry(&again);
            }))
            .child(Button::new(("discard", entry.id as u64)).small().label("Dismiss").on_click(move |_, _, cx| {
                let _ = hub(cx).read(cx).engine.discard(&away);
            }))
    };
    (!list.is_empty()).then(|| vstack(8.).children(list.iter().map(banner)))
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn a_blocked_app_is_explained() {
        let answer = "GitHub answered 403: Although you appear to have the correct authorization credentials, the \
                      `acme` organization has enabled OAuth App access restrictions, meaning that data access to \
                      third-parties is limited.";
        let refusal = explain(answer).unwrap();
        assert!(refusal.text.starts_with("The organization acme only"), "{}", refusal.text);
        let link = "https://github.com/orgs/acme/sso?authorization_request=abc";
        assert_eq!(explain(&format!("this organization needs single sign-on: {link}")).unwrap().url, link);
        let elsewhere = explain("this organization needs single sign-on: https://example.com/sso").unwrap();
        assert!(elsewhere.url.starts_with("https://github.com/settings/"));
        assert_eq!(explain("GitHub answered 404: Not Found"), None);
        assert_eq!(sentence("not found, or you have no access"), "Not found, or you have no access.");
        assert_eq!(sentence("You're offline."), "You're offline.");
    }
}
