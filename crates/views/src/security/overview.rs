//! What there is to know about a repository's security, with a way to each part.

use github::{code::GitTree, models::Repository, security::Advisory};
use gpui_kit::{prelude::*, *};
use sync::{
    Want, code,
    security::{self as wants, AlertKind},
};
use ui::{ActiveLook, color, octicon};

use super::{guards, icon_of, list_is_off, may_see, open_alerts, policy};
use crate::{
    Route,
    bits::{hstack, leads_to, strong, vstack},
    hub,
    insights::{Part, Tries, boxed, scrolled, start},
    repos::small_note,
    route::SecurityTab,
};

pub struct Overview {
    account: u64,
    repo: String,
    has_policy: Option<bool>,
    advisories: Option<usize>,
    /// Whether the switches were asked for.
    asked: bool,
    tries: Tries,
}

impl Overview {
    pub fn new(account: u64, repo: String, cx: &mut Context<Self>) -> Self {
        let mut this = Self { account, repo, has_policy: None, advisories: None, asked: false, tries: Tries::new() };
        start(&mut this, cx);
        // The answer that says who administers it comes later on the first visit.
        cx.subscribe(&hub(cx).clone(), |this, _, change: &store::Change, cx| match change {
            store::Change::Page(account, key) if *account == this.account => {
                if *key == code::repository(&this.repo).key() && this.administers(cx) && !this.asked {
                    this.asked = true;
                    guards::ask(this.account, &this.repo, cx);
                }
                if key.starts_with(&format!("/repos/{}/", this.repo)) {
                    cx.notify();
                }
            }
            store::Change::Outbox(account) if *account == this.account => cx.notify(),
            _ => {}
        })
        .detach();
        if this.administers(cx) {
            this.asked = true;
            guards::ask(this.account, &this.repo, cx);
        }
        this
    }

    fn administers(&self, cx: &App) -> bool {
        let meta = hub(cx).read(cx).saved::<Repository>(self.account, &code::repository(&self.repo));
        meta.is_some_and(|meta| meta.permissions.admin)
    }

    /// How a part stands, in a few words.
    fn state(&self, tab: SecurityTab, cx: &App) -> String {
        if let Some(kind) = tab.alerts() {
            let count = open_alerts(self.account, &self.repo, kind, cx);
            let error =
                hub(cx).read(cx).engine.page_state(self.account, &wants::alerts(&self.repo, kind, true).key()).error;
            return alerts_words(kind, count, error.as_deref()).into_owned();
        }
        match (tab, self.has_policy, self.advisories) {
            (SecurityTab::Policy, Some(true), _) => "Says how to report a vulnerability".into(),
            (SecurityTab::Policy, Some(false), _) => "None yet".into(),
            (SecurityTab::Advisories, _, Some(0)) => "None published".into(),
            (SecurityTab::Advisories, _, Some(1)) => "1 advisory".into(),
            (SecurityTab::Advisories, _, Some(n)) => format!("{n} advisories"),
            (SecurityTab::Quality, ..) => "What GitHub found besides security".into(),
            _ => String::new(),
        }
    }
}

fn alerts_words(kind: AlertKind, count: Option<usize>, error: Option<&str>) -> std::borrow::Cow<'static, str> {
    match (count, error) {
        // An older answer is no use once it's switched off.
        (_, Some(error)) if list_is_off(error, true) && kind == AlertKind::Code => {
            "Nothing has scanned the code yet".into()
        }
        (_, Some(error)) if list_is_off(error, true) => "Turned off".into(),
        (Some(0), _) => "No open alerts".into(),
        (Some(1), _) => "1 open alert".into(),
        (Some(n), _) => format!("{n} open alerts").into(),
        (None, Some(_)) => "Couldn't be read".into(),
        (None, None) => "Loading…".into(),
    }
}

impl Part for Overview {
    fn account(&self) -> u64 {
        self.account
    }

    fn wants(&self, cx: &App) -> Vec<Want> {
        let mut all =
            vec![code::repository(&self.repo), code::tree(&self.repo, "", true), wants::advisories(&self.repo)];
        if may_see(self.account, &self.repo, cx) == Some(true) {
            all.extend(AlertKind::ALL.map(|kind| wants::alerts(&self.repo, kind, true)));
        }
        all
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let hub = hub(cx).read(cx);
        let tree = hub.saved::<GitTree>(self.account, &code::tree(&self.repo, "", true));
        self.has_policy = tree.and_then(|tree| policy::is_there(&tree));
        let advisories = hub.saved::<Vec<Advisory>>(self.account, &wants::advisories(&self.repo));
        self.advisories = advisories.map(|list| list.len());
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for Overview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let sees = may_see(self.account, &self.repo, cx) == Some(true);
        let tabs = SecurityTab::ALL.into_iter().filter(|tab| {
            *tab != SecurityTab::Overview && (sees || matches!(tab, SecurityTab::Policy | SecurityTab::Advisories))
        });
        let rows = tabs.enumerate().map(|(i, tab)| {
            let row = hstack(12.)
                .id(tab.name())
                .aria_label(tab.name())
                .px(px(16.))
                .py(px(12.))
                .when(i > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
                .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                .child(octicon(icon_of(tab), p.fg_muted).flex_none())
                .child(
                    vstack(2.).flex_1().min_w_0().child(strong(tab.name())).child(small_note(self.state(tab, cx), cx)),
                );
            leads_to(row, self.account, Route::security(&self.repo, tab))
        });
        let rows: Vec<_> = rows.collect();
        let switches = self.administers(cx).then(|| guards::guards(self.account, &self.repo, cx));
        let note = (!sees).then(|| small_note("Only people who can push to this repository see its alerts.", cx));
        scrolled("security-overview", vstack(12.).child(boxed(cx).children(rows)).children(note).children(switches))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn off_isnt_the_same_as_none() {
        let words = |kind, count, error| alerts_words(kind, count, error).into_owned();
        let off = Some("Secret scanning is disabled on this repository.");
        assert_eq!(words(AlertKind::Secret, Some(2), off), "Turned off");
        assert_eq!(
            words(AlertKind::Code, None, Some("Not found, or you have no access.")),
            "Nothing has scanned the code yet"
        );
        assert_eq!(words(AlertKind::Dependabot, Some(0), None), "No open alerts");
        assert_eq!(words(AlertKind::Dependabot, Some(3), Some("Bad gateway")), "3 open alerts");
        assert_eq!(words(AlertKind::Dependabot, None, Some("Bad gateway")), "Couldn't be read");
    }
}
