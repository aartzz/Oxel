//! All rulesets of a repository, and what they were checked against lately. Everyone who can read the
//! repository may read this page.

use gpui_kit::{prelude::*, *};
use serde_json::Value;
use sync::{Want, code, repo_settings::SettingChange, rulesets as rs};
use ui::{ActiveLook, Button, ButtonVariants, Octicon, WindowExt, color, octicon};

use super::{form::Form, meta};
use crate::{
    Route,
    bits::{hstack, leads_to, strong, tag, vstack},
    hub,
    insights::{Part, Tries, card, missing, scrolled, start},
    repos::small_note,
};

/// Asks before something that allows more than now, and says what.
pub(super) fn confirm(
    title: impl Into<SharedString>,
    lines: Vec<String>,
    yes: &'static str,
    go: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let (title, go) = (title.into(), std::rc::Rc::new(go));
    window.open_dialog(cx, move |dialog, _, _| {
        let go = go.clone();
        let sure = Button::new("rule-yes").danger().label(yes).on_click(move |_, window, cx| {
            window.close_dialog(cx);
            go(window, cx);
        });
        let no = Button::new("rule-no").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx));
        let lines = lines
            .iter()
            .map(|line| hstack(8.).items_start().child("•").child(div().flex_1().min_w_0().child(line.clone())));
        let words = vstack(6.).id("rule-lines").max_h(px(320.)).overflow_y_scroll().children(lines);
        let inner = vstack(16.).py(px(8.)).child(words).child(hstack(8.).justify_end().child(no).child(sure));
        // Return does nothing: what loosens a rule wants a click.
        dialog.on_ok(|_, _, _| false).title(title.clone()).w(px(520.)).child(inner)
    });
}

/// The state of a ruleset, as a colored word.
pub(super) fn state(enforcement: &str, cx: &App) -> Div {
    let p = cx.palette();
    let (text, border) = match enforcement {
        "active" => (p.fg_success, p.fg_success),
        "evaluate" => (p.fg_attention, p.fg_attention),
        _ => (p.fg_muted, p.border_default),
    };
    tag(rs::state_words(enforcement), text, border)
}

/// Rules in words, for people who only read them.
pub(crate) fn in_words<'a>(rules: impl IntoIterator<Item = &'a Value>, cx: &App) -> Div {
    let muted = cx.palette().fg_muted;
    vstack(10.).children(rules.into_iter().map(|rule| {
        let (says, details) = rs::rule_words(rule);
        let from = rule["ruleset_source"].as_str().map(|from| small_note(format!("From {from}"), cx));
        let details = details.into_iter().map(|line| small_note(line, cx));
        let words = vstack(2.).flex_1().min_w_0().child(says).children(details).children(from);
        hstack(8.).items_start().child(octicon(Octicon::Shield, muted).flex_none().mt(px(2.))).child(words)
    }))
}

pub(super) struct Rules {
    account: u64,
    repo: String,
    form: Entity<Form>,
    tries: Tries,
}

impl Rules {
    pub fn new(account: u64, repo: String, cx: &mut Context<Self>) -> Self {
        let form = cx.new(|cx| Form::new(account, repo.clone(), cx));
        cx.observe(&form, |_, _, cx| cx.notify()).detach();
        let mut this = Self { account, repo, form, tries: Tries::default() };
        start(&mut this, cx);
        this
    }

    fn admin(&self, cx: &App) -> bool {
        meta(self.account, &self.repo, cx).is_some_and(|meta| meta.permissions.admin)
    }

    fn list(&self, cx: &Context<Self>) -> AnyElement {
        let want = rs::rulesets(&self.repo);
        let Some(all) = hub(cx).read(cx).saved::<Vec<Value>>(self.account, &want) else {
            return missing(self, &want, "This repository has no rulesets.", cx);
        };
        let p = cx.palette();
        let rows = all.iter().filter_map(|set| {
            let id = set["id"].as_u64()?;
            let from = set["source"].as_str().filter(|_| set["source_type"] != "Repository");
            let target = rs::target_words(set["target"].as_str().unwrap_or_default());
            let about = match from {
                Some(from) => format!("{target} · Set by {from}, so it can't be changed here"),
                None => target.to_string(),
            };
            let words = vstack(2.).flex_1().min_w_0();
            let words =
                words.child(strong(set["name"].as_str().unwrap_or_default().to_string())).child(small_note(about, cx));
            let icon = if from.is_some() { Octicon::Lock } else { Octicon::Law };
            let row = hstack(12.).id(("ruleset", id)).py(px(10.)).border_t_1().border_color(color(p.border_muted));
            let row = row.child(octicon(icon, p.fg_muted)).child(words);
            let row = row.child(state(set["enforcement"].as_str().unwrap_or_default(), cx));
            Some(leads_to(row, self.account, Route::Ruleset { repo: self.repo.clone(), id: Some(id) }))
        });
        let rows: Vec<_> = rows.collect();
        let none = rows.is_empty().then(|| small_note("There are none yet.", cx));
        let new = self.admin(cx).then(|| {
            let route = Route::Ruleset { repo: self.repo.clone(), id: None };
            let label = div().id("new-ruleset").child(Button::new("new-ruleset-button").primary().label("New ruleset"));
            hstack(0.).child(leads_to(label, self.account, route))
        });
        card("Rulesets", "What has to hold before branches, tags or files change.", cx)
            .children(new)
            .children(none)
            .children(rows)
            .into_any_element()
    }

    fn checked(&self, cx: &Context<Self>) -> AnyElement {
        let want = rs::suites(&self.repo);
        let Some(all) = hub(cx).read(cx).saved::<Vec<Value>>(self.account, &want) else {
            return missing(self, &want, "GitHub doesn't offer this here.", cx);
        };
        let now = github::auth::now() as i64;
        let rows = all.iter().map(|suite| {
            let text = |key: &str| suite[key].as_str().unwrap_or_default();
            let p = cx.palette();
            let (icon, hex, words) = match (text("result"), text("evaluation_result")) {
                ("fail", _) => (Octicon::X, p.fg_danger, "Refused"),
                ("bypass", _) => (Octicon::ShieldLock, p.fg_attention, "Let through, because they may bypass"),
                (_, "fail") => (Octicon::Shield, p.fg_attention, "Passed. A ruleset on Evaluate would have refused it"),
                _ => (Octicon::Check, p.fg_success, "Passed"),
            };
            let about = format!(
                "{} to {} {}",
                text("actor_name"),
                rs::pattern_words(text("ref")),
                ui::time::ago(text("pushed_at"), now)
            );
            let words = vstack(2.).flex_1().min_w_0().child(words).child(small_note(about, cx));
            hstack(12.).py(px(6.)).child(octicon(icon, hex)).child(words)
        });
        let rows: Vec<_> = rows.collect();
        let none = rows.is_empty().then(|| small_note("Nobody pushed to something with rules.", cx));
        card(
            "Checked in the last week",
            "Evaluate refuses nothing. It only shows here what would have been refused.",
            cx,
        )
        .children(none)
        .children(rows)
        .into_any_element()
    }
}

impl Part for Rules {
    fn account(&self) -> u64 {
        self.account
    }

    fn fresh(&self) -> u64 {
        super::FRESH
    }

    fn wants(&self, cx: &App) -> Vec<Want> {
        let mut all = vec![code::repository(&self.repo), rs::rulesets(&self.repo)];
        all.extend(self.admin(cx).then(|| rs::suites(&self.repo)));
        all
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for Rules {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The page of a ruleset closes when it's sent, so a refusal has to show here too.
        let ours = |c: &SettingChange| matches!(c, SettingChange::Ruleset { .. } | SettingChange::DropRuleset { .. });
        let refused: Vec<_> = self.form.read(cx).refused().filter(|(_, c)| ours(c)).cloned().collect();
        let refused = refused.iter().map(|old| {
            let name = match &old.1 {
                SettingChange::Ruleset { body, .. } => body["name"].as_str().unwrap_or_default().to_string(),
                _ => "Deleting a ruleset".into(),
            };
            card(name, "This didn't work.", cx).child(super::form::refusal(&self.form, old, cx))
        });
        let refused: Vec<_> = refused.collect();
        let checked = self.admin(cx).then(|| self.checked(cx));
        scrolled("rules-settings", vstack(24.).children(refused).child(self.list(cx)).children(checked))
    }
}
