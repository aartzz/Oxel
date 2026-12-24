//! The tab "Security" of a repository: what GitHub found in it, and what can be done about it.
//!
//! The page around the lists is here. An alert has a page of its own, [`AlertPage`].

mod act;
mod advisories;
mod advisory;
mod advisory_form;
mod alert;
mod alerts;
mod cvss;
mod database;
mod guards;
mod known;
mod mine;
mod overview;
mod policy;
mod quality;

use github::models::Repository;
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{
    Priority, Want, code,
    security::{self as wants, AlertKind},
};
use ui::{ActiveLook, Octicon, Palette, color};

use crate::{
    Page, Route,
    bits::tag,
    code::{Refresh, page_heading},
    hub,
    insights::{Entry, Refresher, beside, made},
    route::SecurityTab,
};

pub use advisory::AdvisoryPage;
pub use advisory_form::AdvisoryFormPage;
pub use alert::AlertPage;
pub use database::AdvisoryDatabasePage;
pub use known::KnownAdvisoryPage;
pub use mine::MyAlertsPage;

/// Alerts are worth asking for more often than statistics.
const FRESH: u64 = 5 * 60;

/// Whether the user may see alerts. `None` until GitHub said so.
fn may_see(account: u64, repo: &str, cx: &App) -> Option<bool> {
    let meta = hub(cx).read(cx).saved::<Repository>(account, &code::repository(repo))?;
    Some(meta.permissions.push || meta.permissions.admin)
}

/// Whether GitHub refused because the feature is switched off, and not for another reason.
fn is_off(error: &str) -> bool {
    let error = error.to_ascii_lowercase();
    ["disabled", "not enabled", "must be enabled", "no analysis found"].iter().any(|words| error.contains(words))
}

/// The same for a whole list. GitHub says "not found" for some features that are off, and the reason
/// doesn't come through. Someone who may see alerts of a repository can't mean another "not found".
fn list_is_off(error: &str, sees: bool) -> bool {
    is_off(error) || (sees && error.to_ascii_lowercase().starts_with("not found"))
}

/// How many alerts of a kind are open, if the list was read.
fn open_alerts(account: u64, repo: &str, kind: AlertKind, cx: &App) -> Option<usize> {
    use github::security::{CodeAlert, DependabotAlert, SecretAlert};
    let hub = hub(cx).read(cx);
    // The types of the lists, because an answer is only kept as one type.
    let want = wants::alerts(repo, kind, true);
    match kind {
        AlertKind::Dependabot => hub.saved::<Vec<DependabotAlert>>(account, &want).map(|l| l.len()),
        AlertKind::Code => hub.saved::<Vec<CodeAlert>>(account, &want).map(|l| l.len()),
        AlertKind::Secret => hub.saved::<Vec<SecretAlert>>(account, &want).map(|l| l.len()),
    }
}

/// "critical", "high" and so on, in the color of how bad it is.
fn severity_tag(severity: &str, p: &Palette) -> Div {
    let (fg, border) = match severity.to_ascii_lowercase().as_str() {
        "critical" | "high" | "error" => (p.fg_danger, p.border_danger_muted),
        "medium" | "moderate" | "warning" => (p.fg_attention, p.border_attention_muted),
        _ => (p.fg_muted, p.border_default),
    };
    let mut words = severity.to_string();
    if let Some(first) = words.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    tag(words, fg, border).flex_none()
}

pub struct SecurityPage {
    account: u64,
    repo: String,
    tab: SecurityTab,
    query: String,
    part: AnyView,
    refresh: Refresher,
    focus: FocusHandle,
}

impl SecurityPage {
    pub fn new(
        account: u64,
        repo: String,
        tab: SecurityTab,
        query: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let of = repo.clone();
        let (part, refresh) = match tab {
            SecurityTab::Overview => made(cx.new(|cx| overview::Overview::new(account, of, cx))),
            SecurityTab::Policy => made(cx.new(|cx| policy::Policy::new(account, of, cx))),
            SecurityTab::Advisories => made(cx.new(|cx| advisories::Advisories::new(account, of, cx))),
            SecurityTab::Quality => made(cx.new(|cx| quality::Quality::new(account, of, cx))),
            SecurityTab::Dependabot | SecurityTab::CodeScanning | SecurityTab::SecretScanning => {
                let kind = tab.alerts().unwrap_or(AlertKind::Dependabot);
                let list = cx.new(|cx| alerts::Alerts::new(account, of, kind, query.clone(), window, cx));
                // The tab is found again with what is typed in the filter.
                cx.observe(&list, |this: &mut Self, list, cx| {
                    let query = list.read(cx).query();
                    if this.query != query {
                        this.query = query.to_string();
                        cx.notify();
                    }
                })
                .detach();
                made(list)
            }
        };
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| {
            if let Change::Page(account, key) = change
                && *account == this.account
                && key.starts_with(&format!("/repos/{}", this.repo))
            {
                this.count(false, cx);
                cx.notify();
            }
        })
        .detach();
        let this = Self { account, repo, tab, query, part, refresh, focus: cx.focus_handle() };
        this.count(true, cx);
        this
    }

    /// Asks for what the column at the left counts. What failed is only asked for again when the
    /// page is opened, or it would go round in circles.
    fn count(&self, opened: bool, cx: &App) {
        let engine = &hub(cx).read(cx).engine;
        let ask = |want: Want| {
            if opened || engine.page_state(self.account, &want.key()).error.is_none() {
                engine.want(self.account, want, Priority::Now, FRESH);
            }
        };
        ask(code::repository(&self.repo));
        if may_see(self.account, &self.repo, cx) == Some(true) {
            AlertKind::ALL.map(|kind| wants::alerts(&self.repo, kind, true)).into_iter().for_each(ask);
        }
    }

    fn place(&self) -> Route {
        Route::Security { repo: self.repo.clone(), page: self.tab, query: self.query.clone() }
    }
}

fn icon_of(tab: SecurityTab) -> Octicon {
    match tab {
        SecurityTab::Overview => Octicon::Shield,
        SecurityTab::Policy => Octicon::Law,
        SecurityTab::Advisories => Octicon::Megaphone,
        SecurityTab::Dependabot => Octicon::Dependabot,
        SecurityTab::CodeScanning => Octicon::Codescan,
        SecurityTab::SecretScanning => Octicon::Key,
        SecurityTab::Quality => Octicon::Checklist,
    }
}

impl Focusable for SecurityPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for SecurityPage {
    fn title(&self, _: &App) -> SharedString {
        self.place().title().into()
    }

    fn heading(&self, _: &App) -> SharedString {
        format!("{} · {}", self.repo.replace('/', " / "), self.tab.name()).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Shield, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(self.place())
    }
}

impl Render for SecurityPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sees = may_see(self.account, &self.repo, cx) == Some(true);
        let everyone = [SecurityTab::Overview, SecurityTab::Policy, SecurityTab::Advisories];
        let shown = |tab: &SecurityTab| sees || everyone.contains(tab) || *tab == self.tab;
        let entries = SecurityTab::ALL.into_iter().filter(shown).map(|tab| Entry {
            name: tab.name(),
            icon: icon_of(tab),
            count: tab.alerts().and_then(|kind| open_alerts(self.account, &self.repo, kind, cx)),
            active: tab == self.tab,
            route: Route::security(&self.repo, tab),
        });
        let entries = entries.collect();
        div()
            .id("security-page")
            .key_context("Code")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(cx.palette().bg_default))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.refresh.clone()(cx)))
            .child(page_heading("Security", self.tab.name(), window, cx))
            .child(beside(self.account, entries, self.part.clone().into_any_element(), window, cx))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::{is_off, list_is_off};

    #[test]
    fn switched_off_is_told_from_refused() {
        assert!(is_off("403: Dependabot alerts are disabled for this repository."));
        assert!(is_off("Advanced Security must be enabled for this repository to use code scanning."));
        assert!(is_off("no analysis found"));
        assert!(!is_off("You are not authorized to perform this operation."));
        assert!(!is_off("Not Found"));
        let missing = "Not found, or you have no access.";
        assert!(list_is_off(missing, true));
        assert!(!list_is_off(missing, false));
        assert!(!list_is_off("Bad gateway", true));
    }
}
