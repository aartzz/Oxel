//! Environments that workflows deploy to: who has to agree, how long it waits, and which branches
//! may. Nothing is sent before "Save", and what lets more through than now asks first.

use std::collections::HashMap;

use github::{
    access::{Collaborator, TeamAccess},
    automation::{DeployPattern, Environment as Env},
};
use gpui_kit::{prelude::*, *};
use sync::{
    Want,
    automation::{self, Branches, Change, Rules},
    editing,
};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, DropdownMenu, Input, InputEvent, InputState, Octicon,
    PopupMenuItem, Switch, color, octicon,
};

use super::{
    direct::{Sends, Sent, send},
    meta,
    rules::confirm,
    values::{Values, ask},
};
use crate::{
    Route,
    bits::{hstack, leads_to, strong, vstack},
    hub,
    insights::{Part, Tries, card, missing, scrolled, start},
    repos::{small_note, trouble},
    route::SettingsTab,
};

fn all(account: u64, repo: &str, cx: &App) -> Option<Vec<Env>> {
    automation::saved(&hub(cx).read(cx).store, account, &automation::environments(repo), "environments")
}

fn waits(minutes: u64) -> String {
    match minutes {
        0 => "Doesn't wait".into(),
        1 => "Waits 1 minute".into(),
        n => format!("Waits {n} minutes"),
    }
}

fn branch_words(branches: Option<Branches>) -> &'static str {
    match branches {
        None => "All branches and tags",
        Some(Branches::Protected) => "Only protected branches",
        Some(Branches::Listed) => "Only listed branches and tags",
    }
}

/// Asks before an environment goes, and leaves its page afterwards.
fn ask_away(account: u64, repo: &str, name: &str, window: &mut Window, cx: &mut App) {
    let lines = vec![
        "Its secrets and variables are deleted with it. Secrets can't be read or brought back.".into(),
        "Its rules are gone too. A workflow that names it makes it anew without any, so everything may deploy there."
            .into(),
    ];
    let change = Change::DropEnvironment { repo: repo.into(), name: name.into() };
    let route = Route::RepoSettings { repo: repo.into(), page: SettingsTab::Environments };
    let then = Box::new(move |cx: &mut App| {
        hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, false, cx));
    });
    ask(format!("Delete the environment {name}?"), lines, "Delete", account, change, Some(then), window, cx);
}

/// A text field whose changes are drawn.
pub(super) fn field<P: 'static>(
    hint: &'static str,
    now: String,
    window: &mut Window,
    cx: &mut Context<P>,
) -> Entity<InputState> {
    let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint).default_value(now));
    cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Change) {
            cx.notify();
        }
    })
    .detach();
    input
}

pub(super) struct Environments {
    account: u64,
    repo: String,
    name: Entity<InputState>,
    sent: Sent,
    tries: Tries,
}

impl Environments {
    pub fn new(account: u64, repo: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = field("Name, such as production", String::new(), window, cx);
        let mut this = Self { account, repo, name, sent: Sent::Idle, tries: Tries::default() };
        start(&mut this, cx);
        this
    }

    fn make(&mut self, name: String, cx: &mut Context<Self>) {
        let change = Change::Environment { repo: self.repo.clone(), name, before: None, rules: Rules::default() };
        let then = |this: &mut Self, id: Option<u64>, cx: &mut Context<Self>| {
            if let Some(id) = id {
                let route = Route::Environment { repo: this.repo.clone(), id };
                let account = this.account;
                hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, false, cx));
            }
        };
        send(self, self.account, change, "Created", then, cx);
    }

    fn row(&self, env: &Env, cx: &App) -> Stateful<Div> {
        let (p, rules) = (cx.palette(), Rules::of(env));
        let mut about = vec![branch_words(rules.branches).to_string()];
        about.extend((rules.wait > 0).then(|| waits(rules.wait)));
        let names: Vec<_> = env.reviewers().iter().map(|r| r.reviewer.label()).collect();
        about.extend((!names.is_empty()).then(|| format!("Approval by {}", names.join(" or "))));
        let label = SharedString::from(format!("Delete {}", env.name));
        let (account, repo, name) = (self.account, self.repo.clone(), env.name.clone());
        let away = Button::new(label.clone()).icon(Octicon::Trash).ghost().accessibility_label(label);
        let away = away.on_click(move |_, window, cx| {
            cx.stop_propagation();
            ask_away(account, &repo, &name, window, cx);
        });
        let words = vstack(2.).flex_1().min_w_0().child(strong(env.name.clone()));
        let words = words.child(small_note(about.join(" · "), cx));
        let row = hstack(12.).id(("environment", env.id)).aria_label(env.name.clone());
        let row = row.py(px(10.)).border_t_1().border_color(color(p.border_muted));
        let row = row.child(octicon(Octicon::Server, p.fg_muted)).child(words).child(away);
        leads_to(row, self.account, Route::Environment { repo: self.repo.clone(), id: env.id })
    }
}

impl Sends for Environments {
    fn sent(&mut self) -> &mut Sent {
        &mut self.sent
    }
}

impl Part for Environments {
    fn account(&self) -> u64 {
        self.account
    }

    fn fresh(&self) -> u64 {
        super::FRESH
    }

    fn wants(&self, _: &App) -> Vec<Want> {
        vec![automation::environments(&self.repo)]
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for Environments {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(list) = all(self.account, &self.repo, cx) else {
            return missing(self, &automation::environments(&self.repo), "There are no environments here.", cx);
        };
        let name = self.name.read(cx).value().trim().to_string();
        let known = list.iter().any(|env| env.name.eq_ignore_ascii_case(&name));
        let new = Button::new("new-environment").primary().label("New environment").loading(self.sent.busy());
        let new = new.disabled(name.is_empty() || known || self.sent.busy());
        let new = new.on_click(cx.listener(move |this, _, _, cx| this.make(name.clone(), cx)));
        let input = div().flex_1().min_w(px(200.)).max_w(px(360.)).child(Input::new(&self.name).aria_label("Name"));
        let known = known.then(|| small_note("There already is an environment with this name.", cx));
        let none = list.is_empty().then(|| small_note("There are none yet.", cx));
        let about = "Places that workflows deploy to. Each can have rules, secrets and variables of its own.";
        let body = card("Environments", about, cx)
            .child(hstack(8.).flex_wrap().child(input).child(new))
            .children(known)
            .children(self.sent.shown(cx))
            .children(none)
            .children(list.iter().map(|env| self.row(env, cx)));
        scrolled("environments-settings", body)
    }
}

/// What is different, with whether it lets more through than before.
fn differences(before: &Rules, after: &Rules, name: impl Fn(&(String, u64)) -> String) -> Vec<(String, bool)> {
    let mut all = vec![];
    // One approval is enough. So another reviewer loosens, unless nobody had to agree so far.
    for new in after.reviewers.iter().filter(|r| !before.reviewers.contains(r)) {
        all.push((format!("{} may approve deployments", name(new)), !before.reviewers.is_empty()));
    }
    for old in before.reviewers.iter().filter(|r| !after.reviewers.contains(r)) {
        all.push((format!("{} may no longer approve deployments", name(old)), false));
    }
    if after.reviewers.is_empty() && !before.reviewers.is_empty() {
        all.push(("Nobody has to approve deployments any more".into(), true));
    }
    match (before.prevent_self_review, after.prevent_self_review) {
        (false, true) => all.push(("Nobody can approve a deployment that they started".into(), false)),
        (true, false) => all.push(("People can approve deployments that they started".into(), true)),
        _ => {}
    }
    if before.wait != after.wait {
        let words = format!("{}, instead of: {}", waits(after.wait), waits(before.wait).to_lowercase());
        all.push((words, after.wait < before.wait));
    }
    if before.branches != after.branches {
        let words = format!("{} may deploy", branch_words(after.branches));
        // Protected and listed ones are different branches, so this can let others in.
        all.push((words, before.branches.is_some()));
    }
    all
}

/// One environment.
pub(super) struct Environment {
    account: u64,
    repo: String,
    id: u64,
    /// As GitHub had it when the changes began.
    before: Option<Rules>,
    draft: Rules,
    /// Names of reviewers, by kind and id.
    names: HashMap<(String, u64), String>,
    wait: Entity<InputState>,
    /// The minutes were taken from GitHub and aren't in their field yet.
    unshown: bool,
    pattern: Entity<InputState>,
    tag: bool,
    values: Option<Values>,
    sent: Sent,
    tries: Tries,
}

impl Environment {
    pub fn new(account: u64, repo: String, id: u64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let wait = cx.new(|cx| InputState::new(window, cx).placeholder("0"));
        cx.subscribe(&wait, |this, wait, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                // What isn't a number stays out, and `wrong` says so.
                if let Some(minutes) = minutes(&wait.read(cx).value()) {
                    this.draft.wait = minutes;
                }
                cx.notify();
            }
        })
        .detach();
        let pattern = field("Name, such as release/*", String::new(), window, cx);
        let mut this = Self {
            account,
            repo,
            id,
            before: None,
            draft: Rules::default(),
            names: HashMap::new(),
            wait,
            unshown: false,
            pattern,
            tag: false,
            values: None,
            sent: Sent::Idle,
            tries: Tries::default(),
        };
        start(&mut this, cx);
        this
    }

    fn env(&self, cx: &App) -> Option<Env> {
        all(self.account, &self.repo, cx)?.into_iter().find(|env| env.id == self.id)
    }

    fn is_org(&self, cx: &App) -> bool {
        meta(self.account, &self.repo, cx).is_some_and(|meta| meta.owner.kind == "Organization")
    }

    fn take(&mut self, rules: Rules, cx: &mut Context<Self>) {
        self.before = Some(rules.clone());
        self.draft = rules;
        self.unshown = true;
        cx.notify();
    }

    fn name(&self, who: &(String, u64)) -> String {
        self.names.get(who).cloned().unwrap_or_else(|| "Somebody".into())
    }

    fn changes(&self) -> Vec<(String, bool)> {
        self.before.as_ref().map(|b| differences(b, &self.draft, |who| self.name(who))).unwrap_or_default()
    }

    fn save(&mut self, env: String, cx: &mut Context<Self>) {
        let rules = self.draft.clone();
        let change = Change::Environment {
            repo: self.repo.clone(),
            name: env,
            before: self.before.clone(),
            rules: rules.clone(),
        };
        // What was typed meanwhile stays, as a change of what is saved now.
        send(self, self.account, change, "Saved", move |this, _, _| this.before = Some(rules), cx);
    }

    fn ask_save(&mut self, env: String, window: &mut Window, cx: &mut Context<Self>) {
        let looser: Vec<_> = self.changes().into_iter().filter(|(_, l)| *l).map(|(words, _)| words).collect();
        if looser.is_empty() {
            return self.save(env, cx);
        }
        let (title, view) = (format!("Let more through to {env}?"), cx.weak_entity());
        let go = move |_: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |this, cx| this.save(env.clone(), cx));
        };
        confirm(title, looser, "Save anyway", go, window, cx);
    }

    fn reviewers(&self, cx: &mut Context<Self>) -> Div {
        let muted = cx.palette().fg_muted;
        let rows: Vec<_> = self
            .draft
            .reviewers
            .iter()
            .cloned()
            .map(|who| {
                let name = self.name(&who);
                let label = SharedString::from(format!("Remove {name}"));
                let away = Button::new(label.clone()).icon(Octicon::X).ghost().accessibility_label(label);
                let icon = if who.0 == "Team" { Octicon::People } else { Octicon::Person };
                let away = away.on_click(cx.listener(move |this, _, _, cx| {
                    this.draft.reviewers.retain(|r| *r != who);
                    // Without reviewers GitHub drops this too.
                    this.draft.prevent_self_review &= !this.draft.reviewers.is_empty();
                    cx.notify();
                }));
                hstack(8.).child(octicon(icon, muted)).child(div().flex_1().min_w_0().child(name)).child(away)
            })
            .collect();
        let mut offers: Vec<_> = self
            .names
            .iter()
            .filter(|(who, _)| !self.draft.reviewers.contains(who))
            .map(|(w, n)| (w.clone(), n.clone()))
            .collect();
        offers.sort_by_key(|(_, name)| name.to_lowercase());
        let view = cx.weak_entity();
        let full = self.draft.reviewers.len() >= Rules::MOST_REVIEWERS;
        let add = Button::new("add-reviewer").label("Add a reviewer").dropdown_caret(true);
        let add = add.disabled(full || offers.is_empty()).dropdown_menu(move |mut menu, _, _| {
            for (who, name) in offers.clone() {
                let view = view.clone();
                menu = menu.item(PopupMenuItem::new(name).on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.draft.reviewers.push(who.clone());
                        cx.notify();
                    });
                }));
            }
            menu.scrollable(true).max_h(px(320.))
        });
        let own = Switch::new("self-review").accessibility_label("Nobody approves their own deployment");
        let own = own.checked(self.draft.prevent_self_review).on_click(cx.listener(|this, on: &bool, _, cx| {
            this.draft.prevent_self_review = *on;
            cx.notify();
        }));
        let own = hstack(16.).child(div().flex_1().min_w_0().child("Nobody approves their own deployment")).child(own);
        vstack(10.)
            .child(strong("Reviewers"))
            .child(small_note("If there are any, one of them has to approve each deployment. Up to six.", cx))
            .children(rows)
            .child(hstack(0.).child(add))
            .children((!self.draft.reviewers.is_empty()).then_some(own))
    }

    fn rules(&self, env: &Env, cx: &mut Context<Self>) -> Div {
        let view = cx.weak_entity();
        let now = self.draft.branches;
        let pick = Button::new("deploy-branches").label(branch_words(now)).dropdown_caret(true);
        let pick = pick.accessibility_label(format!("Which may deploy: {}", branch_words(now)));
        let pick = pick.dropdown_menu(move |mut menu, _, _| {
            for option in [None, Some(Branches::Protected), Some(Branches::Listed)] {
                let view = view.clone();
                let item = PopupMenuItem::new(branch_words(option)).checked(now == option);
                menu = menu.item(item.on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.draft.branches = option;
                        cx.notify();
                    });
                }));
            }
            menu
        });
        let wrong = minutes(&self.wait.read(cx).value()).is_none();
        let wrong = wrong.then(|| trouble("A whole number of minutes, at most 43200, which is 30 days.", cx));
        let wait = div().w(px(120.)).child(Input::new(&self.wait).aria_label("Minutes to wait"));
        let apps = env
            .protection_rules
            .iter()
            .filter_map(|rule| rule.app.as_ref())
            .map(|app| small_note(format!("{} checks deployments too. That stays as it is.", app.name), cx));
        let apps: Vec<_> = apps.collect();
        let admins = (env.can_admins_bypass == Some(true))
            .then(|| small_note("People who administer this repository can skip these rules.", cx));
        card(env.name.clone(), "What has to hold before a workflow deploys here.", cx)
            .child(self.reviewers(cx))
            .child(vstack(8.).child(strong("Minutes to wait")).child(wait).children(wrong))
            .child(vstack(8.).child(strong("Branches and tags that may deploy")).child(hstack(0.).child(pick)))
            .children(apps)
            .children(admins)
    }

    fn save_card(&self, env: &Env, cx: &mut Context<Self>) -> Div {
        let (p, changes) = (cx.palette(), self.changes());
        let lines: Vec<_> = changes
            .iter()
            .map(|(words, looser)| {
                let (icon, hex) = if *looser { (Octicon::Alert, p.fg_attention) } else { (Octicon::Dot, p.fg_muted) };
                hstack(8.).items_start().child(octicon(icon, hex)).child(div().flex_1().min_w_0().child(words.clone()))
            })
            .collect();
        let theirs = Rules::of(env);
        let conflict = !self.sent.busy() && !changes.is_empty() && self.before.as_ref() != Some(&theirs);
        let conflict = conflict.then(|| {
            let take = Button::new("environment-theirs").label("Drop my changes");
            let take = take.on_click(cx.listener(move |this, _, _, cx| this.take(theirs.clone(), cx)));
            let words = "Somebody else changed these rules in the meantime, so yours can't be saved over them.";
            vstack(8.).child(trouble(words, cx)).child(hstack(0.).child(take))
        });
        let bad = minutes(&self.wait.read(cx).value()).is_none();
        let save = Button::new("environment-save").primary().label("Save changes").loading(self.sent.busy());
        let save = save.disabled(changes.is_empty() || conflict.is_some() || bad || self.sent.busy());
        let name = env.name.clone();
        let save = save.on_click(cx.listener(move |this, _, window, cx| this.ask_save(name.clone(), window, cx)));
        let undo = (!changes.is_empty() && conflict.is_none()).then(|| {
            Button::new("environment-undo").label("Undo all").on_click(cx.listener(|this, _, _, cx| {
                if let Some(before) = this.before.clone() {
                    this.take(before, cx);
                }
            }))
        });
        let title = if changes.is_empty() { "No changes yet" } else { "Your changes" };
        // "Saved" is only true as long as nothing else changed.
        let said = self.sent.shown(cx).filter(|_| changes.is_empty() || !matches!(self.sent, Sent::Done(_)));
        card(title, "Nothing is sent before you save.", cx)
            .children(lines)
            .children(conflict)
            .child(hstack(8.).flex_wrap().child(save).children(undo).children(said))
    }

    /// Writes the draft's minutes into the field.
    fn show_wait(&self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.draft.wait.to_string();
        self.wait.update(cx, |wait, cx| wait.set_value(now, window, cx));
    }

    fn patterns(&self, env: &Env, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.draft.branches != Some(Branches::Listed) {
            return None;
        }
        let title = "Listed branches and tags";
        if Rules::of(env).branches != Some(Branches::Listed) {
            let words = "Save first. Then the list opens here, and until something is on it nothing may deploy.";
            return Some(card(title, words, cx).into_any_element());
        }
        let want = automation::patterns(&self.repo, &env.name);
        let list: Option<Vec<DeployPattern>> =
            automation::saved(&hub(cx).read(cx).store, self.account, &want, "branch_policies");
        let Some(list) = list else { return Some(missing(self, &want, "There is no list.", cx)) };
        let p = cx.palette();
        let rows = list.iter().map(|pattern| {
            let tag = pattern.kind.as_deref() == Some("tag");
            let (account, name) = (self.account, pattern.name.clone());
            let change = Change::DropPattern { repo: self.repo.clone(), environment: env.name.clone(), id: pattern.id };
            let label = SharedString::from(format!("Remove {name}"));
            let away = Button::new(label.clone()).icon(Octicon::Trash).ghost().accessibility_label(label);
            let away = away.on_click(move |_, window, cx| {
                let lines = vec!["What fits this name may no longer deploy here.".into()];
                ask(format!("Remove {name}?"), lines, "Remove", account, change.clone(), None, window, cx);
            });
            hstack(12.)
                .py(px(6.))
                .border_t_1()
                .border_color(color(p.border_muted))
                .child(octicon(if tag { Octicon::Tag } else { Octicon::GitBranch }, p.fg_muted))
                .child(div().flex_1().min_w_0().truncate().child(pattern.name.clone()))
                .child(away)
        });
        let rows: Vec<_> = rows.collect();
        let none = rows.is_empty().then(|| trouble("Nothing may deploy here, because the list is empty.", cx));
        let typed = self.pattern.read(cx).value().trim().to_string();
        let (tag, account, repo, name) = (self.tag, self.account, self.repo.clone(), env.name.clone());
        let kind = Button::new("pattern-kind").label(if tag { "Tag" } else { "Branch" });
        let kind = kind.accessibility_label(if tag { "Kind: tag" } else { "Kind: branch" }).on_click(cx.listener(
            |this, _, _, cx| {
                this.tag = !this.tag;
                cx.notify();
            },
        ));
        let add = Button::new("pattern-add").label("Add").disabled(typed.is_empty());
        let add = add.on_click(move |_, window, cx| {
            let what = if tag { "tag" } else { "branch" };
            let lines = vec![
                format!("Workflows on every {what} that fits “{typed}” may deploy to {name}, and get its secrets."),
                format!("Whoever can push such a {what} can start that."),
            ];
            let change = Change::Pattern { repo: repo.clone(), environment: name.clone(), name: typed.clone(), tag };
            ask(format!("Let {typed} deploy?"), lines, "Let it deploy", account, change, None, window, cx);
        });
        let input = div().flex_1().min_w(px(160.)).child(Input::new(&self.pattern).aria_label("Name or pattern"));
        let head = card(title, "Changes here count at once. * stands for anything but a slash.", cx);
        let head = head.children(none).children(rows);
        Some(head.child(hstack(8.).flex_wrap().child(kind).child(input).child(add)).into_any_element())
    }
}

/// `None` for what isn't a wait that GitHub takes.
fn minutes(typed: &str) -> Option<u64> {
    match typed.trim() {
        "" => Some(0),
        typed => typed.parse().ok().filter(|n| *n <= Rules::LONGEST_WAIT),
    }
}

impl Sends for Environment {
    fn sent(&mut self) -> &mut Sent {
        &mut self.sent
    }
}

impl Part for Environment {
    fn account(&self) -> u64 {
        self.account
    }

    fn fresh(&self) -> u64 {
        super::FRESH
    }

    fn wants(&self, cx: &App) -> Vec<Want> {
        let mut all = vec![automation::environments(&self.repo), editing::collaborators(&self.repo)];
        all.extend(self.is_org(cx).then(|| editing::teams(&self.repo)));
        if let Some(env) = self.env(cx) {
            let listed = Rules::of(&env).branches == Some(Branches::Listed);
            all.extend(listed.then(|| automation::patterns(&self.repo, &env.name)));
        }
        all.extend(self.values.iter().flat_map(Values::wants));
        all
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        if let Some(env) = self.env(cx) {
            for r in env.reviewers() {
                self.names.insert((r.kind.clone(), r.reviewer.id), r.reviewer.label().into());
            }
            let rules = Rules::of(&env);
            if self.before.as_ref().is_none_or(|before| *before == self.draft) {
                self.take(rules, cx);
            }
            if self.values.is_none() {
                self.values = Some(Values::of_environment(self.account, &self.repo, &env.name));
            }
        }
        let hub = hub(cx).read(cx);
        for c in hub
            .saved::<Vec<Collaborator>>(self.account, &editing::collaborators(&self.repo))
            .iter()
            .flat_map(|l| l.iter())
        {
            self.names.insert(("User".into(), c.id), c.login.clone());
        }
        for t in hub.saved::<Vec<TeamAccess>>(self.account, &editing::teams(&self.repo)).iter().flat_map(|l| l.iter()) {
            self.names.insert(("Team".into(), t.id), t.name.clone());
        }
        if let Some(values) = &mut self.values {
            values.reload(cx);
        }
        cx.notify();
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for Environment {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let want = automation::environments(&self.repo);
        let Some(env) = self.env(cx) else {
            if all(self.account, &self.repo, cx).is_some() {
                return small_note("This environment doesn't exist any more.", cx).into_any_element();
            }
            return missing(self, &want, "There are no environments here.", cx);
        };
        // Only once they were taken: what is typed can be drawn before the field says that it changed.
        if std::mem::take(&mut self.unshown) && minutes(&self.wait.read(cx).value()) != Some(self.draft.wait) {
            self.show_wait(window, cx);
        }
        let about = ["For jobs that deploy here, as secrets.NAME.", "For jobs that deploy here, as vars.NAME."];
        let values = self.values.as_ref().map(|values| values.shown(self, about, cx));
        let (account, repo, name) = (self.account, self.repo.clone(), env.name.clone());
        let away = Button::new("environment-delete").danger().label("Delete this environment");
        let away = away.on_click(move |_, window, cx| ask_away(account, &repo, &name, window, cx));
        let body = vstack(24.)
            .child(self.rules(&env, cx))
            .child(self.save_card(&env, cx))
            .children(self.patterns(&env, cx))
            .children(values)
            .child(card("Delete it", "With its secrets, variables and rules.", cx).child(hstack(0.).child(away)));
        scrolled("environment-settings", body)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn what_lets_more_through_is_marked() {
        let ada = || ("User".to_string(), 3);
        let strict =
            Rules { wait: 10, prevent_self_review: true, reviewers: vec![ada()], branches: Some(Branches::Listed) };
        let looser = |before: &Rules, after: &Rules| -> Vec<bool> {
            differences(before, after, |who| who.1.to_string()).into_iter().map(|(_, l)| l).collect()
        };
        let open = Rules::default();
        assert_eq!(looser(&open, &strict), [false; 4]);
        // Taking the last reviewer away is what loosens, not that Ada may no longer approve.
        assert_eq!(looser(&strict, &open), [false, true, true, true, true]);
        let more = Rules { reviewers: vec![ada(), ("Team".into(), 3)], ..strict.clone() };
        assert_eq!(looser(&strict, &more), [true], "one more can approve alone");
        let protected = Rules { branches: Some(Branches::Protected), ..strict.clone() };
        assert_eq!(looser(&strict, &protected), [true]);
        assert!(looser(&strict, &strict).is_empty());
    }

    #[test]
    fn minutes_are_whole_and_not_too_many() {
        assert_eq!((minutes(""), minutes(" 30 "), minutes("43200")), (Some(0), Some(30), Some(43_200)));
        assert_eq!((minutes("43201"), minutes("-1"), minutes("1.5"), minutes("a")), (None, None, None, None));
    }

    /// The field is filled from GitHub's answer, which must not undo what is typed after it.
    #[gpui_kit::test]
    fn typed_minutes_stay(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let store = std::sync::Arc::new(store::Store::open(&dir.path().join("oxel.db")).unwrap());
        let ana = github::models::User { id: 1, login: "ana".into(), ..Default::default() };
        store.save_account(&ana).unwrap();
        let save = |wait: u64| {
            let rule = serde_json::json!({ "type": "wait_timer", "wait_timer": wait });
            let env = serde_json::json!({ "id": 7, "name": "production", "protection_rules": [rule] });
            let body = serde_json::json!({ "total_count": 1, "environments": [env] }).to_string();
            store.save_page(1, &automation::environments("acme/rocket").key(), &body, None, None).unwrap();
        };
        save(10);
        crate::code::testing::start(store.clone(), dir.path(), cx);
        let mut page = None;
        let window = cx.add_window(|window, cx| {
            let made = cx.new(|cx| Environment::new(1, "acme/rocket".into(), 7, window, cx));
            page = Some(made.clone());
            gpui_kit::component::Root::new(made, window, cx)
        });
        let page = page.unwrap();
        cx.run_until_parked();
        let now = |cx: &mut TestAppContext| {
            cx.read(|cx| (page.read(cx).wait.read(cx).value().to_string(), page.read(cx).draft.wait))
        };
        assert_eq!(now(cx), ("10".into(), 10));
        window
            .update(cx, |_, window, cx| {
                page.update(cx, |this, cx| this.wait.update(cx, |wait, cx| wait.focus(window, cx)))
            })
            .unwrap();
        cx.simulate_keystrokes(window.into(), "secondary-a");
        for (typed, field, wait) in [("4", "4", 4), ("5", "45", 45), ("x", "45x", 45)] {
            cx.simulate_input(window.into(), typed);
            assert_eq!(now(cx), (field.into(), wait), "after typing {typed}");
        }
        cx.simulate_keystrokes(window.into(), "backspace");
        // The app can draw before the field says that it changed.
        cx.simulate_keystrokes(window.into(), "secondary-a");
        AnyWindowHandle::from(window)
            .update(cx, |_, window, cx| {
                page.update(cx, |this, cx| {
                    this.wait.update(cx, |wait, cx| wait.replace_text_in_range(None, "30", window, cx))
                });
                window.draw(cx).clear(cx);
            })
            .unwrap();
        cx.run_until_parked();
        assert_eq!(now(cx), ("30".into(), 30));
        // A newer answer doesn't take it away either.
        save(20);
        cx.update(|cx| page.update(cx, |this, cx| this.reload(cx)));
        cx.run_until_parked();
        assert_eq!(now(cx), ("30".into(), 30));
    }
}
