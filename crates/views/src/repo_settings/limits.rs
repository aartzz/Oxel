//! Who may comment for a while, and how many pull requests one person may have open.

use github::access::{InteractionLimit, PullCap};
use gpui_kit::{prelude::*, *};
use sync::{
    Want, code,
    repo_settings::{SettingChange, interaction_limit, pull_cap},
};
use ui::Button;

use super::{
    form::{Form, pick, row, switch},
    meta,
};
use crate::{
    bits::{hstack, vstack},
    hub,
    insights::{Part, Tries, card, missing, scrolled, start},
    repos::small_note,
};

/// GitHub's name, and what people read.
const WHO: [(&str, &str, &str); 3] = [
    ("existing_users", "Existing users", "Keeps out accounts that are new on GitHub."),
    ("contributors_only", "People who contributed", "Keeps out everybody who has no commit in the default branch."),
    ("collaborators_only", "Collaborators", "Keeps out everybody who can't push."),
];

const HOW_LONG: [(&str, &str); 5] = [
    ("one_day", "For 24 hours"),
    ("three_days", "For 3 days"),
    ("one_week", "For 1 week"),
    ("one_month", "For 1 month"),
    ("six_months", "For 6 months"),
];

const CAPS: [u64; 8] = [1, 2, 3, 5, 10, 25, 50, 100];

/// The numbers to choose from, with the one that is set.
fn caps(now: u64) -> Vec<u64> {
    let mut all = CAPS.to_vec();
    if now > 0 && !all.contains(&now) {
        all.push(now);
        all.sort_unstable();
    }
    all
}

pub(super) struct Limits {
    account: u64,
    repo: String,
    form: Entity<Form>,
    tries: Tries,
}

impl Limits {
    pub fn new(account: u64, repo: String, cx: &mut Context<Self>) -> Self {
        let form = cx.new(|cx| Form::new(account, repo.clone(), cx));
        cx.observe(&form, |_, _, cx| cx.notify()).detach();
        let mut this = Self { account, repo, form, tries: Tries::default() };
        start(&mut this, cx);
        this
    }

    fn talk(&self, cx: &Context<Self>) -> AnyElement {
        let want = interaction_limit(&self.repo);
        let Some(limit) = hub(cx).read(cx).saved::<InteractionLimit>(self.account, &want) else {
            return missing(self, &want, "GitHub doesn't offer this here.", cx);
        };
        let now = limit.limit.as_deref();
        let above = limit.origin.as_deref().filter(|o| now.is_some() && *o != "repository");
        let ends = limit.expires_at.as_deref().and_then(ui::time::day);
        let head = match (now, above) {
            (None, _) => "Nobody is limited now.".to_string(),
            (Some(_), Some(from)) => format!("The {from} set a limit for all its repositories, which counts here."),
            (Some(_), None) => ends.map_or("A limit is on.".into(), |day| format!("The limit ends on {day}.")),
        };
        let rows = WHO.map(|(id, name, about)| {
            let on = now == Some(id);
            let options =
                HOW_LONG.map(|(long, words)| (words.into(), SettingChange::Limit(Some((id.into(), long.into())))));
            let form = self.form.clone();
            // How it went is said once, below.
            let label = if on { "On. Change how long" } else { "Limit" };
            let button = pick(label, None, options.into(), above.is_some(), form);
            let mark = on.then(|| small_note("On", cx));
            hstack(16.)
                .py(px(8.))
                .child(vstack(2.).flex_1().min_w_0().child(crate::bits::strong(name)).child(small_note(about, cx)))
                .children(mark)
                .child(button)
        });
        let (form, locked) = (self.form.clone(), now.is_none() || above.is_some());
        let lift = move |refused: bool| {
            use ui::Disableable;
            let lift = Button::new("limit-lift").label("Lift the limit").disabled(locked || refused);
            lift.on_click(move |_, _, cx| form.update(cx, |form, cx| form.send(SettingChange::Limit(None), cx)))
                .into_any_element()
        };
        card(
            "Who may take part for now",
            "Comments, new issues and pull requests, and reactions. For when a talk gets out of hand.",
            cx,
        )
        .children(rows)
        .child(row(&self.form, head, "", &SettingChange::Limit(None), lift, cx))
        .into_any_element()
    }

    fn pulls(&self, cx: &Context<Self>) -> AnyElement {
        let want = pull_cap(&self.repo);
        let Some(cap) = hub(cx).read(cx).saved::<PullCap>(self.account, &want) else {
            return missing(self, &want, "GitHub doesn't offer this here.", cx);
        };
        let (most, drafts, enabled) = (cap.max_open_pull_requests.max(1), cap.include_drafts, cap.enabled);
        let change = |on, most, drafts| SettingChange::PullCap { on, most, drafts };
        let about = "People who can push aren't limited.";
        let whole = switch(
            &self.form,
            "Limit open pull requests",
            about,
            Some(enabled),
            move |on| change(on, most, drafts),
            cx,
        );
        let all = caps(most);
        let now = all.iter().position(|n| *n == most);
        let options = all.iter().map(|n| (n.to_string().into(), change(true, *n, drafts))).collect();
        // One change holds all three, so only the first row says how it went.
        let more = enabled.then(|| {
            let quiet = |name: &'static str, control: AnyElement| {
                hstack(16.).pl(px(24.)).child(div().flex_1().child(name)).child(control)
            };
            let form = self.form.clone();
            let drafts = ui::Switch::new("Count drafts").accessibility_label("Count drafts").checked(drafts);
            let drafts = drafts.on_click(move |on: &bool, _, cx| {
                form.update(cx, |form, cx| form.send(change(true, most, *on), cx));
            });
            vstack(12.)
                .child(quiet(
                    "Most for one person",
                    pick("Most for one person", now, options, false, self.form.clone()).into_any_element(),
                ))
                .child(quiet("Count drafts", drafts.into_any_element()))
        });
        card("Pull requests of one person", "How many somebody may have open at the same time.", cx)
            .child(whole)
            .children(more)
            .into_any_element()
    }
}

impl Part for Limits {
    fn account(&self) -> u64 {
        self.account
    }

    fn fresh(&self) -> u64 {
        super::FRESH
    }

    fn wants(&self, _: &App) -> Vec<Want> {
        vec![code::repository(&self.repo), interaction_limit(&self.repo), pull_cap(&self.repo)]
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for Limits {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // GitHub only has these limits where strangers can write at all.
        let private = meta(self.account, &self.repo, cx).is_some_and(|meta| meta.visibility != "public");
        let talk = if private {
            let words = "Only people you chose can write in a repository that isn't public.";
            card("Who may take part for now", words, cx).into_any_element()
        } else {
            self.talk(cx)
        };
        scrolled("limits-settings", vstack(24.).child(talk).child(self.pulls(cx)))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn a_number_set_elsewhere_can_be_seen() {
        assert_eq!(caps(5), CAPS);
        assert_eq!(caps(7)[4], 7);
    }
}
