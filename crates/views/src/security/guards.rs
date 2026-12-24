//! What GitHub watches over in a repository, with a switch for each. Turning one off asks first.

use gpui_kit::{prelude::*, *};
use serde_json::Value;
use store::{OutboxEntry, OutboxState};
use sync::{
    Action, Priority,
    repo_settings::{Guard, SettingChange},
};
use ui::{ActiveLook, Button, ButtonVariants, Disableable, Switch, WindowExt, color};

use super::FRESH;
use crate::{
    bits::{hstack, strong, vstack},
    hub,
    insights::card,
    repos::{small_note, trouble},
};

/// Its name, what it does, and what turning it off exposes.
fn words(guard: Guard) -> (&'static str, &'static str, &'static str) {
    match guard {
        Guard::PrivateReports => (
            "Private vulnerability reporting",
            "People can report a problem to you without everyone reading it.",
            "People who find a problem have no private way to tell you. They may open a public issue, which attackers read too.",
        ),
        Guard::DependabotAlerts => (
            "Dependabot alerts",
            "Tells you when something this repository uses has a known vulnerability.",
            "Nobody is told when something this repository uses turns out to be vulnerable. Dependabot's security updates stop too, and the open alerts are gone from the lists.",
        ),
        Guard::DependabotFixes => (
            "Dependabot security updates",
            "Dependabot opens pull requests that fix its alerts.",
            "Vulnerable packages stay until someone updates them by hand.",
        ),
        Guard::CodeScanning => (
            "Code scanning",
            "CodeQL looks for mistakes in the code, on each push and pull request. It uses GitHub Actions.",
            "New mistakes in the code, such as injections, are no longer found before they're merged.",
        ),
        Guard::Secrets => (
            "Secret scanning",
            "Looks for tokens and keys in the repository and its history.",
            "Nobody is told about tokens and keys in the repository. Push protection stops with it, so new ones can be pushed too.",
        ),
        Guard::PushProtection => (
            "Push protection",
            "Stops a push that has a secret in it.",
            "Tokens and keys can be pushed again. Whoever can read the repository can use them, and they stay in the history.",
        ),
        Guard::Quality => (
            "Code quality",
            "Looks for code that is hard to maintain or unreliable. It uses GitHub Actions.",
            "Problems with the quality of the code are no longer found.",
        ),
    }
}

/// Another switch that has to be on first.
fn needs(guard: Guard) -> Option<Guard> {
    match guard {
        Guard::DependabotFixes => Some(Guard::DependabotAlerts),
        Guard::PushProtection => Some(Guard::Secrets),
        _ => None,
    }
}

fn is_on(account: u64, repo: &str, guard: Guard, cx: &App) -> Option<bool> {
    let hub = hub(cx).read(cx);
    let want = guard.want(repo);
    if matches!(guard, Guard::Secrets | Guard::PushProtection) {
        let meta = hub.saved::<github::models::Repository>(account, &want)?;
        let switches = meta.security_and_analysis.as_ref()?;
        let switch = match guard {
            Guard::Secrets => &switches.secret_scanning,
            _ => &switches.secret_scanning_push_protection,
        };
        return switch.as_ref().map(|switch| switch.on());
    }
    guard.is_on(&*hub.saved::<Value>(account, &want)?)
}

pub(super) fn ask(account: u64, repo: &str, cx: &App) {
    let engine = &hub(cx).read(cx).engine;
    for guard in Guard::ALL {
        engine.want(account, guard.want(repo), Priority::Now, FRESH);
    }
}

/// Changes to a switch that GitHub refused.
fn refused(account: u64, repo: &str, guard: Guard, cx: &App) -> Vec<OutboxEntry> {
    let entries = hub(cx).read(cx).store.outbox(Some(account)).unwrap_or_default();
    let ours = entries.into_iter().filter(|entry| {
        entry.state == OutboxState::Failed
            && matches!(serde_json::from_str(&entry.action),
                Ok(Action::RepoSetting { repo: of, change: SettingChange::Guard { guard: g, .. } }) if of == repo && g == guard)
    });
    ours.collect()
}

fn set(account: u64, repo: &str, guard: Guard, on: bool, cx: &App) {
    let engine = &hub(cx).read(cx).engine;
    for old in refused(account, repo, guard, cx) {
        let _ = engine.take_back(&old);
    }
    let change = SettingChange::Guard { guard, on };
    let _ = engine.act(account, Action::RepoSetting { repo: repo.into(), change });
}

fn ask_off(account: u64, repo: String, guard: Guard, window: &mut Window, cx: &mut App) {
    let (name, _, exposes) = words(guard);
    window.open_dialog(cx, move |dialog, _, _| {
        let repo = repo.clone();
        let off = Button::new("guard-off").danger().label("Turn off").on_click(move |_, window, cx| {
            set(account, &repo, guard, false, cx);
            window.close_dialog(cx);
        });
        let stay = Button::new("guard-stay").label("Keep it on").on_click(|_, window, cx| window.close_dialog(cx));
        let inner = vstack(16.).py(px(8.)).child(exposes).child(hstack(8.).justify_end().child(stay).child(off));
        dialog.title(format!("Turn off {}{}?", name[..1].to_lowercase(), &name[1..])).w(px(480.)).child(inner)
    });
}

/// The switches, for people who may change them.
pub(super) fn guards(account: u64, repo: &str, cx: &App) -> Div {
    let p = cx.palette();
    let rows = Guard::ALL.into_iter().map(|guard| {
        let (name, about, _) = words(guard);
        let on = is_on(account, repo, guard, cx);
        let page = hub(cx).read(cx).engine.page_state(account, &guard.want(repo).key());
        let waits = needs(guard).filter(|other| on != Some(true) && is_on(account, repo, *other, cx) == Some(false));
        let failed = refused(account, repo, guard, cx);
        let why = failed.last().map(|e| e.error.as_deref().unwrap_or("GitHub refused, without saying why"));
        let note = match (on, waits) {
            (_, Some(other)) => Some(format!("Turn on \"{}\" first.", words(other).0)),
            (None, _) if page.error.is_some() || !page.loading => Some("GitHub doesn't offer this here.".into()),
            _ => None,
        };
        let of = repo.to_string();
        let switch = Switch::new(name)
            .accessibility_label(name)
            .checked(on == Some(true))
            .disabled(on.is_none() || waits.is_some())
            .on_click(move |on: &bool, window, cx| {
                if *on { set(account, &of, guard, true, cx) } else { ask_off(account, of.clone(), guard, window, cx) }
            });
        hstack(16.)
            .px(px(16.))
            .py(px(12.))
            .border_t_1()
            .border_color(color(p.border_muted))
            .child(
                vstack(2.)
                    .flex_1()
                    .min_w_0()
                    .child(strong(name))
                    .child(small_note(about, cx))
                    .children(note.map(|note| small_note(note, cx)))
                    .children(why.map(|why| trouble(crate::refused::why(why), cx))),
            )
            .child(switch)
    });
    card("What GitHub watches", "Only people who administer the repository see these switches.", cx)
        .children(rows.collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn each_switch_says_what_turning_it_off_exposes() {
        for guard in Guard::ALL {
            let (name, about, exposes) = words(guard);
            assert!(name.is_ascii() && !about.is_empty() && exposes.len() > 40, "{name}");
        }
    }
}
