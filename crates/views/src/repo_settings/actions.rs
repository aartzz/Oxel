//! What workflows may do here: whether they run, which actions they may use, and what their token
//! may change. Nothing is sent before "Save", and what opens something asks first and names it.

use github::hooks::{ActionsAccess, ActionsPermissions, ForkApproval, Retention, SelectedActions, WorkflowPermissions};
use gpui_kit::{prelude::*, *};
use serde::de::DeserializeOwned;
use sync::{
    Want,
    automation::Change,
    hooks::HookChange,
    permits::{self, Permit, Step},
};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, DropdownMenu, Input, InputEvent, InputState, Octicon,
    PopupMenuItem, Switch, color, octicon,
};

use super::{
    direct::{Sends, Sent, send},
    meta,
    rules::confirm,
};
use crate::{
    bits::{hstack, strong, vstack},
    hub,
    insights::{Part, Tries, card, missing, scrolled, start},
    repos::{small_note, trouble},
};

/// GitHub's most for private repositories. It says itself when less is allowed.
const LONGEST: u64 = 400;

const TOKEN: [(&str, &str); 2] = [("read", "Only read"), ("write", "Read and write")];

/// From strict to mild.
const OUTSIDERS: [(&str, &str); 3] = [
    ("all_external_contributors", "Everybody from outside"),
    ("first_time_contributors", "Who contributes here for the first time"),
    ("first_time_contributors_new_to_github", "Who contributes for the first time and is new to GitHub"),
];

/// The place in a list. What Oxel doesn't know counts as `unknown`.
fn place(list: &[(&str, &str)], value: &str, unknown: usize) -> usize {
    list.iter().position(|(v, _)| *v == value).unwrap_or(unknown)
}

fn named(list: &[(&str, &'static str)], value: &str) -> String {
    list.iter().find(|(v, _)| *v == value).map_or_else(|| value.to_string(), |(_, name)| (*name).to_string())
}

/// To go on in the middle of a sentence.
fn inside(words: &str) -> String {
    let mut chars = words.chars();
    chars.next().map_or_else(String::new, |first| first.to_lowercase().chain(chars).collect())
}

/// Which actions run, from few to many.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Reach {
    Nothing,
    Own,
    Picked,
    All,
}

impl Reach {
    const EVERY: [Self; 4] = [Self::All, Self::Picked, Self::Own, Self::Nothing];

    fn of(now: &ActionsPermissions) -> Self {
        match now.allowed_actions.as_deref() {
            _ if !now.enabled => Self::Nothing,
            Some("local_only") => Self::Own,
            Some("selected") => Self::Picked,
            _ => Self::All,
        }
    }

    fn words(self) -> &'static str {
        match self {
            Self::Nothing => "Nothing runs",
            Self::Own => "Only actions of the same owner",
            Self::Picked => "Actions of the same owner, and picked ones",
            Self::All => "All actions, whoever wrote them",
        }
    }

    fn put(self, to: &mut ActionsPermissions) {
        to.enabled = self != Self::Nothing;
        let value = match self {
            Self::Nothing => return,
            Self::Own => "local_only",
            Self::Picked => "selected",
            Self::All => "all",
        };
        to.allowed_actions = Some(value.into());
    }
}

/// All settings of the page. `None` is what GitHub didn't say, or doesn't offer here.
#[derive(Debug, Clone, Default, PartialEq)]
struct Setup {
    allowed: Option<ActionsPermissions>,
    picked: Option<SelectedActions>,
    token: Option<WorkflowPermissions>,
    outsiders: Option<ForkApproval>,
    access: Option<ActionsAccess>,
    days: Option<Retention>,
    cache_days: Option<u64>,
    cache_size: Option<u64>,
}

/// Takes GitHub's value wherever nothing was changed here.
fn follow<T: Clone + PartialEq>(before: &mut Option<T>, draft: &mut Option<T>, theirs: &Option<T>) {
    if before == draft {
        before.clone_from(theirs);
        draft.clone_from(theirs);
    }
}

/// Somebody else changed what is also changed here.
fn clash<T: PartialEq>(before: &Option<T>, draft: &Option<T>, theirs: &Option<T>) -> bool {
    before != draft && before.is_some() && theirs.is_some() && before != theirs
}

fn step<T: Clone + PartialEq>(before: &Option<T>, draft: &Option<T>, make: fn(T) -> Permit) -> Option<Step> {
    let after = draft.as_ref().filter(|_| before != draft)?;
    Some((before.clone().map(make), make(after.clone())))
}

const BILLING: &str = "More than 10 GB is billed to the owner.";

impl Setup {
    fn cache(&self) -> [Option<u64>; 2] {
        [self.cache_days, self.cache_size]
    }

    fn reach(&self) -> Option<Reach> {
        self.allowed.as_ref().map(Reach::of)
    }

    /// Actions are picked, but GitHub hasn't said which. Saving now would drop them.
    fn lacks_picked(&self) -> bool {
        self.reach() == Some(Reach::Picked) && self.picked.is_none()
    }

    fn follow(&mut self, draft: &mut Self, theirs: &Self) {
        // Together: a pick means nothing without the setting that it belongs to.
        if self.allowed == draft.allowed && self.picked == draft.picked {
            follow(&mut self.allowed, &mut draft.allowed, &theirs.allowed);
            follow(&mut self.picked, &mut draft.picked, &theirs.picked);
        }
        follow(&mut self.token, &mut draft.token, &theirs.token);
        follow(&mut self.outsiders, &mut draft.outsiders, &theirs.outsiders);
        follow(&mut self.access, &mut draft.access, &theirs.access);
        follow(&mut self.days, &mut draft.days, &theirs.days);
        follow(&mut self.cache_size, &mut draft.cache_size, &theirs.cache_size);
        follow(&mut self.cache_days, &mut draft.cache_days, &theirs.cache_days);
    }

    fn clashes(&self, draft: &Self, theirs: &Self) -> bool {
        let mine = self.allowed != draft.allowed || self.picked != draft.picked;
        let moved = theirs.allowed.is_some() && self.allowed != theirs.allowed;
        (mine && moved)
            || clash(&self.picked, &draft.picked, &theirs.picked)
            || clash(&self.token, &draft.token, &theirs.token)
            || clash(&self.outsiders, &draft.outsiders, &theirs.outsiders)
            || clash(&self.access, &draft.access, &theirs.access)
            || clash(&self.days, &draft.days, &theirs.days)
            || clash(&self.cache_size, &draft.cache_size, &theirs.cache_size)
            || clash(&self.cache_days, &draft.cache_days, &theirs.cache_days)
    }

    /// What to send. The kind of actions goes before the picked ones, which need it.
    fn steps(&self, after: &Self) -> Vec<Step> {
        let picked = (after.reach() == Some(Reach::Picked)).then(|| step(&self.picked, &after.picked, Permit::Picked));
        let days = |keep: Retention| Permit::Days(keep.days);
        [
            step(&self.allowed, &after.allowed, Permit::Allowed),
            picked.flatten(),
            step(&self.token, &after.token, Permit::Token),
            step(&self.outsiders, &after.outsiders, Permit::Outsiders),
            step(&self.access, &after.access, Permit::Access),
            step(&self.days, &after.days, days),
            step(&self.cache_size, &after.cache_size, Permit::CacheSize),
            step(&self.cache_days, &after.cache_days, Permit::CacheDays),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// What changes, in words, and whether it opens something.
    fn differences(&self, after: &Self) -> Vec<(String, bool)> {
        let mut all = vec![];
        if let (Some(was), Some(is)) = (&self.allowed, &after.allowed) {
            let (from, to) = (Reach::of(was), Reach::of(is));
            if from != to {
                let words = match (from, to) {
                    (Reach::Nothing, _) => format!("Workflows run again. {}", to.words()),
                    (_, Reach::Nothing) => "No workflow runs any more".into(),
                    _ => format!("{}, instead of: {}", to.words(), inside(from.words())),
                };
                all.push((words, to > from));
            }
            if to != Reach::Nothing && was.sha_pinning_required != is.sha_pinning_required {
                let must = is.sha_pinning_required == Some(true);
                let words = if must {
                    "Actions have to be named by their full commit"
                } else {
                    "Actions no longer have to be named by their full commit, so their code can change unnoticed"
                };
                all.push((words.into(), !must));
            }
            if to == Reach::Picked
                && let Some(is) = &after.picked
            {
                // Coming from all actions, no pick opens anything.
                let nothing = SelectedActions::default();
                let was = if from == Reach::Picked { self.picked.as_ref() } else { None }.unwrap_or(&nothing);
                picks(was, is, from != Reach::All, &mut all);
            }
        }
        if let (Some(was), Some(is)) = (&self.token, &after.token) {
            if was.default_workflow_permissions != is.default_workflow_permissions {
                let writes = is.default_workflow_permissions != "read";
                let words = if writes {
                    "The token of every workflow may change this repository: push, release, edit issues"
                } else {
                    "The token can only read, unless a workflow asks for more"
                };
                all.push((words.into(), writes));
            }
            if was.can_approve_pull_request_reviews != is.can_approve_pull_request_reviews {
                let may = is.can_approve_pull_request_reviews;
                let words = if may {
                    "Workflows may open pull requests and approve them, which can stand in for a person's review"
                } else {
                    "Workflows may no longer open or approve pull requests"
                };
                all.push((words.into(), may));
            }
        }
        if let (Some(was), Some(is)) = (&self.outsiders, &after.outsiders)
            && was != is
        {
            let words = format!(
                "Has to wait for an approval: {}, instead of: {}",
                inside(&named(&OUTSIDERS, &is.approval_policy)),
                inside(&named(&OUTSIDERS, &was.approval_policy))
            );
            let rank = |one: &ForkApproval| place(&OUTSIDERS, &one.approval_policy, 0);
            all.push((words, rank(is) > rank(was)));
        }
        if let (Some(was), Some(is)) = (&self.access, &after.access)
            && was != is
        {
            let words = match is.access_level.as_str() {
                "none" => "No other repository may use the workflows and actions here",
                "user" => "Workflows in your other private repositories may use the workflows and actions here",
                _ => "Workflows in the organization's other repositories may use the workflows and actions here",
            };
            all.push((words.into(), is.access_level != "none"));
        }
        if let (Some(was), Some(is)) = (&self.days, &after.days)
            && was.days != is.days
        {
            all.push((format!("Logs and artifacts stay for {}, instead of {}", days(is.days), days(was.days)), false));
        }
        if let (Some(was), Some(is)) = (self.cache_days, after.cache_days)
            && was != is
        {
            all.push((format!("Caches stay for {}, instead of {}", days(is), days(was)), false));
        }
        if let (Some(was), Some(is)) = (self.cache_size, after.cache_size)
            && was != is
        {
            let mut words = format!("Cache storage changes from {was} GB to {is} GB.");
            if is > 10 {
                words.push(' ');
                words.push_str(BILLING);
            }
            all.push((words, is > 10));
        }
        all
    }
}

fn days(n: u64) -> String {
    format!("{n} {}", if n == 1 { "day" } else { "days" })
}

fn picks(was: &SelectedActions, is: &SelectedActions, opens: bool, all: &mut Vec<(String, bool)>) {
    for (before, now, who) in [
        (was.github_owned_allowed, is.github_owned_allowed, "GitHub's own actions"),
        (was.verified_allowed, is.verified_allowed, "Actions of every verified maker on the Marketplace"),
    ] {
        if before != now {
            all.push((format!("{who} {}", if now { "may run" } else { "may no longer run" }), now && opens));
        }
    }
    let new = is.patterns_allowed.iter().filter(|p| !was.patterns_allowed.contains(p));
    let gone = was.patterns_allowed.iter().filter(|p| !is.patterns_allowed.contains(p));
    // One with "!" in front keeps something out, so it opens something when it goes.
    all.extend(new.map(|p| match p.strip_prefix('!') {
        Some(kept_out) => (format!("{kept_out} may not run"), false),
        None => (format!("{p} may run"), opens),
    }));
    all.extend(gone.map(|p| match p.strip_prefix('!') {
        Some(kept_out) => (format!("{kept_out} is no longer kept out"), opens),
        None => (format!("{p} is no longer on the list"), false),
    }));
}

/// `None` for what GitHub wouldn't take.
fn parse_days(typed: &str, most: u64) -> Option<u64> {
    typed.trim().parse().ok().filter(|n| (1..=most).contains(n))
}

/// `owner/name@version`, also with `*` and with `!` in front.
fn is_pattern(typed: &str) -> bool {
    let name = typed.strip_prefix('!').unwrap_or(typed);
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_./@*".contains(c);
    name.chars().all(plain) && name.split_once('/').is_some_and(|(owner, rest)| !owner.is_empty() && !rest.is_empty())
}

fn limit(text: &str) -> Option<u64> {
    text.trim().parse().ok().filter(|n| *n > 0)
}

pub(super) struct Actions {
    cache: [Entity<InputState>; 2],
    show_cache: [bool; 2],
    account: u64,
    repo: String,
    before: Setup,
    draft: Setup,
    days: Entity<InputState>,
    /// The days were taken from GitHub and aren't in their field yet.
    unshown: bool,
    pattern: Entity<InputState>,
    sent: Sent,
    tries: Tries,
}

impl Actions {
    pub fn new(account: u64, repo: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let days = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe(&days, |this, days, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let typed = parse_days(&days.read(cx).value(), this.most_days());
                if let (Some(typed), Some(keep)) = (typed, &mut this.draft.days) {
                    keep.days = typed;
                }
                cx.notify();
            }
        })
        .detach();
        let cache = std::array::from_fn(|i| {
            let field = cx.new(|cx| InputState::new(window, cx));
            cx.subscribe(&field, move |this, field, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let draft = if i == 0 { &mut this.draft.cache_days } else { &mut this.draft.cache_size };
                    if draft.is_some()
                        && let Some(n) = limit(&field.read(cx).value())
                    {
                        *draft = Some(n);
                    }
                    cx.notify();
                }
            })
            .detach();
            field
        });
        let pattern = cx.new(|cx| InputState::new(window, cx).placeholder("Such as acme/deploy@v2 or acme/*"));
        let mut this = Self {
            account,
            repo,
            before: Setup::default(),
            draft: Setup::default(),
            days,
            unshown: false,
            cache,
            show_cache: [false; 2],
            pattern: pattern.clone(),
            sent: Sent::Idle,
            tries: Tries::default(),
        };
        cx.observe(&pattern, |_, _, cx| cx.notify()).detach();
        start(&mut this, cx);
        this
    }

    fn most_days(&self) -> u64 {
        self.before.days.as_ref().and_then(|keep| keep.maximum_allowed_days).unwrap_or(LONGEST)
    }

    /// `None` until GitHub said what kind of repository this is.
    fn public(&self, cx: &App) -> Option<bool> {
        meta(self.account, &self.repo, cx).map(|meta| meta.visibility == "public")
    }

    fn is_org(&self, cx: &App) -> bool {
        meta(self.account, &self.repo, cx).is_some_and(|meta| meta.owner.kind == "Organization")
    }

    fn theirs(&self, cx: &App) -> Setup {
        fn get<T: DeserializeOwned + Clone + 'static>(this: &Actions, part: permits::Part, cx: &App) -> Option<T> {
            hub(cx).read(cx).saved::<T>(this.account, &part.want(&this.repo)).map(|saved| (*saved).clone())
        }
        let public = self.public(cx);
        let allowed: Option<ActionsPermissions> = get(self, permits::Part::Allowed, cx);
        // An older answer may still be there from when actions were picked.
        let picks = allowed.as_ref().map(Reach::of) == Some(Reach::Picked);
        let denied = [permits::Part::CacheDays, permits::Part::CacheSize].iter().any(|part| {
            let state = hub(cx).read(cx).engine.page_state(self.account, &part.want(&self.repo).key());
            state.error.is_some_and(|e| e.contains("answered 403") || e.starts_with("not found"))
        });
        let cache = if !denied
            && let (Some(days), Some(size)) = (
                get::<permits::CacheDays>(self, permits::Part::CacheDays, cx),
                get::<permits::CacheSize>(self, permits::Part::CacheSize, cx),
            ) {
            (Some(days.max_cache_retention_days), Some(size.max_cache_size_gb))
        } else {
            (None, None)
        };
        Setup {
            cache_days: cache.0,
            cache_size: cache.1,
            picked: picks.then(|| get(self, permits::Part::Picked, cx)).flatten(),
            token: get(self, permits::Part::Token, cx),
            outsiders: (public == Some(true)).then(|| get(self, permits::Part::Outsiders, cx)).flatten(),
            access: (public == Some(false)).then(|| get(self, permits::Part::Access, cx)).flatten(),
            days: get(self, permits::Part::Days, cx),
            allowed,
        }
    }

    fn set_reach(&mut self, reach: Reach) {
        let Some(allowed) = &mut self.draft.allowed else { return };
        reach.put(allowed);
        // Back to where it was, so that nothing counts as changed.
        if self.before.reach() == Some(reach) && reach == Reach::Nothing {
            self.draft.allowed.clone_from(&self.before.allowed);
        }
        if reach == Reach::Picked {
            let known = self.before.reach() == Some(Reach::Picked);
            // Without the answer about what is picked now, there is nothing to start from.
            if !known {
                self.draft.picked.get_or_insert_with(SelectedActions::default);
            }
        } else {
            self.draft.picked.clone_from(&self.before.picked);
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let after = self.draft.clone();
        let steps = self.before.steps(&after);
        if steps.is_empty() || after.lacks_picked() {
            return;
        }
        let change = Change::Hook { repo: self.repo.clone(), change: HookChange::Permits(steps) };
        // What was changed meanwhile stays, as a change of what is saved now.
        send(self, self.account, change, "Saved", move |this, _, _| this.before = after, cx);
    }

    fn ask_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let all = self.before.differences(&self.draft);
        let opens: Vec<_> = all.into_iter().filter(|(_, opens)| *opens).map(|(words, _)| words).collect();
        if opens.is_empty() {
            return self.save(cx);
        }
        let view = cx.weak_entity();
        let go = move |_: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |this, cx| this.save(cx));
        };
        confirm(format!("Save Actions changes in {}?", self.repo), opens, "Save anyway", go, window, cx);
    }

    /// A button with a menu. `set` gets the place of what was chosen.
    fn choice(
        &self,
        name: &'static str,
        now: Option<usize>,
        options: Vec<SharedString>,
        set: impl Fn(&mut Self, usize) + 'static,
        cx: &Context<Self>,
    ) -> Div {
        let label = now.and_then(|i| options.get(i).cloned()).unwrap_or_else(|| "Something else".into());
        let (view, set) = (cx.weak_entity(), std::rc::Rc::new(set));
        let button =
            Button::new(name).accessibility_label(format!("{name}: {label}")).label(label).dropdown_caret(true);
        hstack(0.).child(button.dropdown_menu(move |mut menu, _, _| {
            for (i, option) in options.iter().enumerate() {
                let (view, set) = (view.clone(), set.clone());
                let item = PopupMenuItem::new(option.clone()).checked(now == Some(i));
                menu = menu.item(item.on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        set(this, i);
                        // An answer may have come while this was changed.
                        this.reload(cx);
                    });
                }));
            }
            menu
        }))
    }

    fn switch(
        &self,
        name: &'static str,
        about: &'static str,
        on: bool,
        set: impl Fn(&mut Self, bool) + 'static,
        cx: &Context<Self>,
    ) -> Div {
        let switch = Switch::new(name).accessibility_label(name).checked(on);
        let switch = switch.on_click(cx.listener(move |this, on: &bool, _, cx| {
            set(this, *on);
            cx.notify();
        }));
        let words = vstack(2.).flex_1().min_w_0().child(strong(name)).child(small_note(about, cx));
        hstack(16.).child(words).child(switch)
    }

    fn allowed(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(allowed) = self.draft.allowed.clone() else {
            let want = permits::Part::Allowed.want(&self.repo);
            return missing(self, &want, "GitHub doesn't say what Actions may do here.", cx);
        };
        let reach = Reach::of(&allowed);
        let options = Reach::EVERY.iter().map(|one| one.words().into()).collect();
        let now = Reach::EVERY.iter().position(|one| *one == reach);
        let choice = self.choice("What may run", now, options, |this, i| this.set_reach(Reach::EVERY[i]), cx);
        let pinned = allowed.sha_pinning_required.filter(|_| reach != Reach::Nothing).map(|on| {
            let about = "owner/name@ and 40 characters, not a tag that somebody can move.";
            let set = |this: &mut Self, on| {
                if let Some(allowed) = &mut this.draft.allowed {
                    allowed.sha_pinning_required = Some(on);
                }
            };
            self.switch("Only actions named by their full commit", about, on, set, cx)
        });
        let picked = (reach == Reach::Picked).then(|| self.picked(cx));
        card("What may run", "Actions and shared workflows that the workflows here use.", cx)
            .child(choice)
            .children(pinned)
            .children(picked)
            .into_any_element()
    }

    fn picked(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(picked) = self.draft.picked.clone() else {
            let want = permits::Part::Picked.want(&self.repo);
            return missing(self, &want, "GitHub doesn't say which actions are picked.", cx);
        };
        let set = |change: fn(&mut SelectedActions, bool)| {
            move |this: &mut Self, on: bool| {
                if let Some(picked) = &mut this.draft.picked {
                    change(picked, on);
                }
            }
        };
        let github = self.switch(
            "Actions by GitHub",
            "Those of the owners actions and github.",
            picked.github_owned_allowed,
            set(|picked, on| picked.github_owned_allowed = on),
            cx,
        );
        let verified = self.switch(
            "Actions by verified makers",
            "Everybody whom the Marketplace shows as verified.",
            picked.verified_allowed,
            set(|picked, on| picked.verified_allowed = on),
            cx,
        );
        let p = cx.palette();
        let rows: Vec<_> = picked
            .patterns_allowed
            .iter()
            .cloned()
            .map(|pattern| {
                let label = SharedString::from(format!("Remove {pattern}"));
                let away = Button::new(label.clone()).icon(Octicon::X).ghost().accessibility_label(label);
                let (icon, name) = match pattern.strip_prefix('!') {
                    Some(name) => (octicon(Octicon::CircleSlash, p.fg_danger), format!("{name}, never")),
                    None => (octicon(Octicon::Check, p.fg_success), pattern.clone()),
                };
                let away = away.on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(picked) = &mut this.draft.picked {
                        picked.patterns_allowed.retain(|old| *old != pattern);
                    }
                    cx.notify();
                }));
                hstack(8.).child(icon).child(div().flex_1().min_w_0().truncate().child(name)).child(away)
            })
            .collect();
        let typed = self.pattern.read(cx).value().trim().to_string();
        let known = picked.patterns_allowed.contains(&typed);
        let wrong = (!typed.is_empty() && !is_pattern(&typed))
            .then(|| trouble("An owner and a name, such as acme/deploy@v2. * stands for anything.", cx));
        let add = Button::new("action-add").label("Add").disabled(!is_pattern(&typed) || known);
        let add = add.on_click(cx.listener(move |this, _, window, cx| {
            if let Some(picked) = &mut this.draft.picked {
                picked.patterns_allowed.push(typed.clone());
            }
            this.pattern.update(cx, |pattern, cx| pattern.set_value("", window, cx));
            cx.notify();
        }));
        let input = div().flex_1().min_w(px(160.)).child(Input::new(&self.pattern).aria_label("Action"));
        let private = (self.public(cx) == Some(false))
            .then(|| small_note("GitHub only follows this list in public repositories.", cx));
        vstack(12.)
            .pl(px(12.))
            .border_l_2()
            .border_color(color(p.border_muted))
            .child(github)
            .child(verified)
            .child(vstack(2.).child(strong("Others by name")).child(small_note("With ! in front they never run.", cx)))
            .children(private)
            .children(rows)
            .child(hstack(8.).flex_wrap().child(input).child(add))
            .children(wrong)
            .into_any_element()
    }

    fn token(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(token) = self.draft.token.clone() else {
            let want = permits::Part::Token.want(&self.repo);
            return missing(self, &want, "GitHub doesn't say what the token may do.", cx);
        };
        let now = TOKEN.iter().position(|(value, _)| *value == token.default_workflow_permissions);
        let options = TOKEN.iter().map(|(_, name)| (*name).into()).collect();
        let set = |this: &mut Self, i: usize| {
            if let Some(token) = &mut this.draft.token {
                token.default_workflow_permissions = TOKEN[i].0.into();
            }
        };
        let choice = self.choice("Rights of the token", now, options, set, cx);
        let approve = |this: &mut Self, on| {
            if let Some(token) = &mut this.draft.token {
                token.can_approve_pull_request_reviews = on;
            }
        };
        let approve = self.switch(
            "Workflows may open and approve pull requests",
            "An approval by a workflow counts like one by a person.",
            token.can_approve_pull_request_reviews,
            approve,
            cx,
        );
        let about = "Each run gets a GITHUB_TOKEN. A workflow can ask for other rights with “permissions”.";
        card("Rights of the token", about, cx).child(choice).child(approve).into_any_element()
    }

    fn outsiders(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(outsiders) = self.draft.outsiders.clone() else {
            let want = permits::Part::Outsiders.want(&self.repo);
            return missing(self, &want, "GitHub doesn't offer this here.", cx);
        };
        let now = OUTSIDERS.iter().position(|(value, _)| *value == outsiders.approval_policy);
        let options = OUTSIDERS.iter().map(|(_, name)| (*name).into()).collect();
        let set = |this: &mut Self, i: usize| {
            this.draft.outsiders = Some(ForkApproval { approval_policy: OUTSIDERS[i].0.into() });
        };
        let choice = self.choice("Who needs an approval", now, options, set, cx);
        let about = "For pull requests from forks: whose workflows wait until somebody with write access agrees.";
        card("Who needs an approval", about, cx).child(choice).into_any_element()
    }

    fn access(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(access) = self.draft.access.clone() else {
            let want = permits::Part::Access.want(&self.repo);
            return missing(self, &want, "GitHub doesn't offer this here.", cx);
        };
        let more = if self.is_org(cx) {
            ("organization", "The organization's other repositories")
        } else {
            ("user", "Your other private repositories")
        };
        let levels = [("none", "Only this repository"), more];
        let now = levels.iter().position(|(value, _)| *value == access.access_level);
        let options = levels.iter().map(|(_, name)| (*name).into()).collect();
        let set = move |this: &mut Self, i: usize| {
            this.draft.access = Some(ActionsAccess { access_level: levels[i].0.into() });
        };
        let choice = self.choice("Who else may use them", now, options, set, cx);
        let about = "The workflows and actions in this private repository.";
        card("Who else may use them", about, cx).child(choice).into_any_element()
    }

    fn keep(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.draft.days.is_none() {
            let want = permits::Part::Days.want(&self.repo);
            return missing(self, &want, "GitHub doesn't say how long logs stay.", cx);
        }
        let most = self.most_days();
        let wrong = parse_days(&self.days.read(cx).value(), most).is_none() && !self.unshown;
        let wrong = wrong.then(|| trouble(format!("A whole number of days, from 1 to {most}."), cx));
        let input = div().w(px(120.)).child(Input::new(&self.days).aria_label("Days that logs stay"));
        let about = "For runs from now on. What older runs left stays as long as it was meant to.";
        card("Days that logs and artifacts stay", about, cx).child(input).children(wrong).into_any_element()
    }

    fn cache_card(&self, cx: &App) -> Option<Div> {
        self.draft.cache_days?;
        let mut part = card("Cache limits", "How long caches stay and how much space they can use.", cx);
        for (field, label) in self.cache.iter().zip(["Days", "Storage in GB"]) {
            let input = div().w(px(120.)).child(Input::new(field).aria_label(label));
            let wrong =
                limit(&field.read(cx).value()).is_none().then(|| trouble("Enter a whole number of 1 or more.", cx));
            part = part.child(hstack(8.).child(input).child(label)).children(wrong);
        }
        let billed = limit(&self.cache[1].read(cx).value()).is_some_and(|gb| gb > 10);
        Some(part.children(billed.then(|| trouble(BILLING, cx))))
    }

    fn save_card(&self, cx: &mut Context<Self>) -> Div {
        let (p, changes) = (cx.palette(), self.before.differences(&self.draft));
        let lines: Vec<_> = changes
            .iter()
            .map(|(words, opens)| {
                let (icon, hex) = if *opens { (Octicon::Alert, p.fg_attention) } else { (Octicon::Dot, p.fg_muted) };
                hstack(8.).items_start().child(octicon(icon, hex)).child(div().flex_1().min_w_0().child(words.clone()))
            })
            .collect();
        let theirs = self.theirs(cx);
        let clash = !self.sent.busy() && self.before.clashes(&self.draft, &theirs);
        let conflict = clash.then(|| {
            let take =
                Button::new("actions-theirs").label("Drop my changes").on_click(cx.listener(|this, _, _, cx| {
                    this.before = this.theirs(cx);
                    this.draft = this.before.clone();
                    this.unshown = true;
                    this.show_cache = [true; 2];
                    cx.notify();
                }));
            let words = "Somebody else changed these settings in the meantime, so yours can't be saved over them.";
            vstack(8.).child(trouble(words, cx)).child(hstack(0.).child(take))
        });
        let unread = (self.draft.cache_days.is_some()
            && self.cache.iter().any(|f| limit(&f.read(cx).value()).is_none()))
            || self.before.days.is_some() && parse_days(&self.days.read(cx).value(), self.most_days()).is_none();
        let none = self.before.steps(&self.draft).is_empty();
        let save = Button::new("actions-save").primary().label("Save changes").loading(self.sent.busy());
        let save = save.disabled(none || clash || unread || self.draft.lacks_picked() || self.sent.busy());
        let save = save.on_click(cx.listener(|this, _, window, cx| this.ask_save(window, cx)));
        let undo = ((!none || unread) && !clash).then(|| {
            Button::new("actions-undo").label("Undo all").disabled(self.sent.busy()).on_click(cx.listener(
                |this, _, _, cx| {
                    this.draft = this.before.clone();
                    this.unshown = true;
                    this.show_cache = [true; 2];
                    cx.notify();
                },
            ))
        });
        let title = if none { "No changes yet" } else { "Your changes" };
        // "Saved" is only true as long as nothing else changed.
        let said = self.sent.shown(cx).filter(|_| none || !matches!(self.sent, Sent::Done(_)));
        card(title, "Nothing is sent before you save.", cx)
            .children(lines)
            .children(conflict)
            .child(hstack(8.).flex_wrap().child(save).children(undo).children(said))
    }
}

impl Sends for Actions {
    fn sent(&mut self) -> &mut Sent {
        &mut self.sent
    }
}

impl Part for Actions {
    fn account(&self) -> u64 {
        self.account
    }

    fn fresh(&self) -> u64 {
        super::FRESH
    }

    fn wants(&self, cx: &App) -> Vec<Want> {
        use permits::Part::{Access, Allowed, Days, Outsiders, Picked, Token};
        let mut parts = vec![Allowed, Token, Days, permits::Part::CacheDays, permits::Part::CacheSize];
        // GitHub refuses to say it otherwise.
        parts.extend((self.theirs(cx).reach() == Some(Reach::Picked)).then_some(Picked));
        parts.extend(self.public(cx).map(|public| if public { Outsiders } else { Access }));
        parts.into_iter().map(|part| part.want(&self.repo)).collect()
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        // While something is on its way, the older answer isn't news.
        if !self.sent.busy() {
            let (theirs, days) = (self.theirs(cx), self.draft.days.clone());
            let cache = self.draft.cache();
            if theirs.cache_days.is_none() {
                self.draft.cache_days = self.before.cache_days;
                self.draft.cache_size = self.before.cache_size;
            }
            self.before.follow(&mut self.draft, &theirs);
            for (i, now) in self.draft.cache().into_iter().enumerate() {
                self.show_cache[i] |= cache[i] != now;
            }
            self.unshown |= self.draft.days != days;
        }
        cx.notify();
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for Actions {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.unshown)
            && let Some(keep) = &self.draft.days
        {
            let now = keep.days.to_string();
            self.days.update(cx, |days, cx| days.set_value(now, window, cx));
        }
        for (i, n) in self.draft.cache().into_iter().enumerate() {
            if std::mem::take(&mut self.show_cache[i])
                && let Some(n) = n
            {
                self.cache[i].update(cx, |field, cx| field.set_value(n.to_string(), window, cx));
            }
        }
        let allowed = self.allowed(cx);
        if self.draft.allowed.is_none() {
            return allowed;
        }
        let public = self.public(cx);
        let token = self.token(cx);
        let others = public.map(|public| if public { self.outsiders(cx) } else { self.access(cx) });
        let keep = self.keep(cx);
        let body = vstack(24.)
            .child(allowed)
            .child(token)
            .children(others)
            .child(keep)
            .children(self.cache_card(cx))
            .child(self.save_card(cx));
        scrolled("actions-settings", body)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn setup(reach: Reach) -> Setup {
        let mut allowed = ActionsPermissions { sha_pinning_required: Some(true), ..Default::default() };
        reach.put(&mut allowed);
        let picked =
            SelectedActions { patterns_allowed: vec!["acme/*".into(), "!acme/old".into()], ..Default::default() };
        Setup {
            allowed: Some(allowed),
            picked: (reach == Reach::Picked).then_some(picked),
            token: Some(WorkflowPermissions {
                default_workflow_permissions: "read".into(),
                can_approve_pull_request_reviews: false,
            }),
            outsiders: Some(ForkApproval { approval_policy: "first_time_contributors".into() }),
            access: Some(ActionsAccess { access_level: "none".into() }),
            cache_days: Some(7),
            cache_size: Some(10),
            days: Some(Retention { days: 30, maximum_allowed_days: Some(90) }),
        }
    }

    /// What opens something when `change` is made, and what comes back when it's undone.
    fn both(from: Reach, change: impl Fn(&mut Setup)) -> (Vec<bool>, Vec<bool>) {
        let before = setup(from);
        let mut after = before.clone();
        change(&mut after);
        let flags = |a: &Setup, b: &Setup| a.differences(b).into_iter().map(|(_, opens)| opens).collect();
        (flags(&before, &after), flags(&after, &before))
    }

    #[test]
    fn cache_changes_follow_only_untouched_fields() {
        let mut before = setup(Reach::Picked);
        let mut draft = before.clone();
        draft.cache_size = Some(10001);
        assert_eq!(before.steps(&draft), vec![(Some(Permit::CacheSize(10)), Permit::CacheSize(10001))]);
        let changes = before.differences(&draft);
        assert!(changes[0].1 && changes[0].0.contains(BILLING));
        assert!(!draft.differences(&before)[0].1);
        let mut theirs = before.clone();
        theirs.cache_days = Some(91);
        theirs.cache_size = Some(20);
        before.follow(&mut draft, &theirs);
        assert_eq!(draft.cache(), [Some(91), Some(10001)]);
        assert!(before.clashes(&draft, &theirs));
        assert_eq!(limit("10001"), Some(10001));
        for bad in ["", "0", "-1", "1.2"] {
            assert_eq!(limit(bad), None);
        }
    }

    #[test]
    fn what_opens_something_is_marked() {
        let reach = |to: Reach| move |s: &mut Setup| to.put(s.allowed.as_mut().unwrap());
        assert_eq!(both(Reach::Nothing, reach(Reach::Own)), (vec![true], vec![false]));
        assert_eq!(both(Reach::Own, reach(Reach::All)), (vec![true], vec![false]));
        let one = |change: fn(&mut Setup)| both(Reach::Picked, change);
        let opens = (vec![true], vec![false]);
        assert_eq!(one(|s| s.allowed.as_mut().unwrap().sha_pinning_required = Some(false)), opens);
        assert_eq!(one(|s| s.picked.as_mut().unwrap().verified_allowed = true), opens);
        assert_eq!(one(|s| s.picked.as_mut().unwrap().github_owned_allowed = true), opens);
        assert_eq!(one(|s| s.picked.as_mut().unwrap().patterns_allowed.push("else/*".into())), opens);
        assert_eq!(one(|s| s.picked.as_mut().unwrap().patterns_allowed.truncate(1)), opens, "what was kept out");
        assert_eq!(one(|s| s.token.as_mut().unwrap().default_workflow_permissions = "write".into()), opens);
        assert_eq!(one(|s| s.token.as_mut().unwrap().can_approve_pull_request_reviews = true), opens);
        assert_eq!(one(|s| s.access.as_mut().unwrap().access_level = "user".into()), opens);
        let milder = |s: &mut Setup| s.outsiders.as_mut().unwrap().approval_policy = OUTSIDERS[2].0.into();
        assert_eq!(one(milder), opens);
        assert_eq!(one(|s| s.days.as_mut().unwrap().days = 5), (vec![false], vec![false]));
    }

    #[test]
    fn each_pick_is_named_unless_everything_ran_before() {
        let after = setup(Reach::Picked);
        let from = |reach: Reach| -> Vec<bool> { setup(reach).differences(&after).into_iter().map(|d| d.1).collect() };
        assert_eq!(from(Reach::Own), [true, true, false]);
        assert_eq!(from(Reach::All), [false, false, false]);
    }

    #[test]
    fn picks_are_sent_last_and_only_if_they_count() {
        let parts = |a: Reach, b: Reach| -> Vec<_> {
            setup(a).steps(&setup(b)).into_iter().map(|(before, after)| (before.is_some(), after.part())).collect()
        };
        use permits::Part::{Allowed, Picked};
        assert_eq!(parts(Reach::All, Reach::Picked), [(true, Allowed), (false, Picked)]);
        assert_eq!(parts(Reach::Picked, Reach::All), [(true, Allowed)]);
        // Before GitHub said which are picked, saving would drop them.
        assert!(Setup { picked: None, ..setup(Reach::Picked) }.lacks_picked());
    }

    #[test]
    fn a_newer_answer_only_replaces_what_is_unchanged() {
        let mut before = setup(Reach::All);
        let mut draft = before.clone();
        draft.days.as_mut().unwrap().days = 5;
        let mut theirs = before.clone();
        theirs.token.as_mut().unwrap().default_workflow_permissions = "write".into();
        before.follow(&mut draft, &theirs);
        assert_eq!((&draft.token, draft.days.as_ref().unwrap().days), (&theirs.token, 5));
        assert!(!before.clashes(&draft, &theirs));
        theirs.days.as_mut().unwrap().days = 7;
        before.follow(&mut draft, &theirs);
        assert!(before.clashes(&draft, &theirs));
    }

    #[test]
    fn names_of_actions_and_days_are_checked() {
        for good in ["acme/deploy@v2", "acme/*", "!acme/old", "acme/tools/.github/workflows/ci.yml@main"] {
            assert!(is_pattern(good), "{good}");
        }
        for bad in ["", "acme", "/deploy", "acme/", "acme/a b", "acme/a,evil/b"] {
            assert!(!is_pattern(bad), "{bad}");
        }
        assert_eq!((parse_days(" 90 ", 90), parse_days("91", 90), parse_days("0", 90)), (Some(90), None, None));
    }
}
