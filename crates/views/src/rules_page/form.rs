use super::*;
use crate::query::Query;
use settings::{Then, When};
use ui::{Checkbox, Disableable, Input, InputEvent, InputState};

gpui_kit::actions!(inbox_rule, [Cancel]);
pub(crate) fn keys() -> Vec<crate::keys::Key> {
    use crate::keys::key;
    vec![
        key("escape", Cancel, Some("RuleForm"), "Cancel", "Inbox rules"),
        key("escape", Cancel, Some("RuleField > Input"), "Cancel", "Inbox rules"),
    ]
}

const KINDS: &[(&str, &str)] = &[
    ("pull_request", "pull request"),
    ("issue", "issue"),
    ("discussion", "discussion"),
    ("release", "release"),
    ("commit", "commit"),
    ("check_suite", "check suite"),
    ("workflow_run", "workflow run"),
    ("gist", "gist"),
    ("repository_invitation", "repository invitation"),
    // Both of GitHub's kinds.
    ("repository_*alert*", "security alert"),
];
const STATES: &[(&str, &str)] = &[("open", "open"), ("draft", "draft"), ("closed", "closed"), ("merged", "merged")];
const CHECKS: &[(&str, &str)] = &[("passing", "passing"), ("failing", "failing"), ("pending", "pending")];
const ACTIONS: [&str; 6] = ["Skip the inbox", "Snooze", "Highlight", "Alert me", "Mute", "Put in a group"];

#[derive(Clone, Debug, PartialEq)]
struct Draft {
    name: String,
    enabled: bool,
    when: When,
    action: usize,
    hours: String,
    group: String,
}

impl Draft {
    fn from_rule(rule: Rule) -> Self {
        let mut hours = "24".to_owned();
        let mut group = String::new();
        let action = match rule.then {
            Then::Archive => 0,
            Then::Snooze { hours: n } => {
                hours = n.to_string();
                1
            }
            Then::Highlight => 2,
            Then::Alert => 3,
            Then::Mute => 4,
            Then::Group(s) => {
                group = s;
                5
            }
        };
        Self { name: rule.name, enabled: rule.enabled, when: rule.when, action, hours, group }
    }
    fn rule(&self) -> Rule {
        let then = match self.action {
            0 => Then::Archive,
            1 => Then::Snooze { hours: self.hours.trim().parse().unwrap_or_default() },
            2 => Then::Highlight,
            3 => Then::Alert,
            4 => Then::Mute,
            _ => Then::Group(self.group.trim().to_string()),
        };
        Rule { name: self.name.clone(), enabled: self.enabled, when: self.when.clone(), then }
    }
}

fn problem(rule: &Rule) -> Option<&'static str> {
    let w = &rule.when;
    if [&w.repo, &w.author, &w.label, &w.reason, &w.kind, &w.state, &w.checks]
        .iter()
        .all(|v| v.iter().all(|s| s.trim().is_empty()))
        && w.title.as_ref().is_none_or(|s| s.trim().is_empty())
    {
        return Some("Add a condition under When. Otherwise this rule catches everything.");
    }
    match &rule.then {
        Then::Group(s) if s.trim().is_empty() => Some("Enter a group name."),
        Then::Snooze { hours: 0 } => Some("Enter a whole number of hours greater than zero."),
        _ => None,
    }
}

fn caught<'a>(threads: &'a [Thread], rule: &Rule) -> Vec<&'a Thread> {
    threads.iter().filter(|t| rules::matches(rule, t)).collect()
}

pub struct RuleForm {
    focus: FocusHandle,
    route: Route,
    original: Option<(usize, Rule)>,
    draft: Draft,
    fields: Vec<Entity<InputState>>,
    threads: Vec<Thread>,
    error: Option<String>,
}

impl RuleForm {
    pub fn new(index: Option<usize>, from: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let original = index.and_then(|i| hub(cx).read(cx).settings.rules.get(i).cloned().map(|r| (i, r)));
        let mut error = None;
        let rule = if let Some((_, rule)) = &original {
            rule.clone()
        } else {
            let when = if from.is_empty() {
                When::default()
            } else {
                Query::parse(&from).to_when().unwrap_or_else(|why| {
                    error = Some(why.into());
                    When::default()
                })
            };
            Rule { name: String::new(), enabled: true, when, then: Then::Archive }
        };
        let draft = Draft::from_rule(rule);
        let w = &draft.when;
        let values = [
            draft.name.clone(),
            w.repo.join(", "),
            w.author.join(", "),
            w.label.join(", "),
            w.title.clone().unwrap_or_default(),
            draft.hours.clone(),
            draft.group.clone(),
        ];
        let fields = values
            .into_iter()
            .enumerate()
            .map(|(i, value)| {
                let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
                cx.subscribe(&input, move |this, input, event: &InputEvent, cx| {
                    if !matches!(event, InputEvent::Change) {
                        return;
                    }
                    let value = input.read(cx).value().to_string();
                    let list = || value.split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect();
                    let d = &mut this.draft;
                    match i {
                        0 => d.name = value,
                        1 => d.when.repo = list(),
                        2 => d.when.author = list(),
                        3 => d.when.label = list(),
                        4 => d.when.title = (!value.is_empty()).then_some(value),
                        5 => d.hours = value,
                        _ => d.group = value,
                    }
                    cx.notify();
                })
                .detach();
                input
            })
            .collect();
        watch(cx, Self::reload);
        let mut form = Self {
            focus: cx.focus_handle(),
            route: Route::InboxRule { index, from },
            original,
            draft,
            fields,
            threads: vec![],
            error,
        };
        form.reload(cx);
        form
    }

    fn reload(&mut self, cx: &App) {
        let h = hub(cx).read(cx);
        let since = format!("{}T00:00:00Z", time::iso_day(time::now() - 60 * 86400));
        self.threads = h.store.threads_since(&since).unwrap_or_default();
        self.threads.retain(|t| h.scope.is_none_or(|id| id == t.account) && h.account(t.account).is_some());
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let rule = self.draft.rule();
        if problem(&rule).is_some() {
            return;
        }
        match save(
            |file| match &self.original {
                None => file.add_rule(&rule),
                Some((i, old)) => file.replace_rule(*i, old, &rule),
            },
            cx,
        ) {
            Ok(()) => open(Route::InboxRules, cx),
            Err(e) => {
                self.error = Some(e.to_string());
                cx.notify()
            }
        }
    }

    fn field(&self, index: usize, label: &'static str) -> Div {
        vstack(6.)
            .key_context("RuleField")
            .child(strong(label))
            .child(Input::new(&self.fields[index]).aria_label(label))
    }

    fn choices(
        &self,
        label: &'static str,
        known: &[(&str, &str)],
        field: fn(&mut When) -> &mut Vec<String>,
        cx: &Context<Self>,
    ) -> Div {
        let mut when = self.draft.when.clone();
        let selected = field(&mut when);
        let extra =
            selected.iter().filter(|s| !known.iter().any(|(key, _)| key == s)).map(|s| (s.as_str(), s.as_str()));
        let boxes = known.iter().copied().chain(extra).map(|(key, name)| {
            let key = key.to_owned();
            let on = selected.contains(&key);
            Checkbox::new(SharedString::from(format!("{label}-{key}"))).label(name.to_owned()).checked(on).on_change(
                cx.listener(move |this, on: &bool, _, cx| {
                    let values = field(&mut this.draft.when);
                    values.retain(|v| v != &key);
                    if *on {
                        values.push(key.clone())
                    }
                    cx.notify();
                }),
            )
        });
        vstack(8.).child(strong(label)).child(hstack(16.).flex_wrap().children(boxes))
    }

    fn action(&self, cx: &Context<Self>) -> Div {
        let view = cx.weak_entity();
        let current = self.draft.action;
        let pick =
            Button::new("effect").label(ACTIONS[current]).dropdown_caret(true).dropdown_menu(move |mut menu, _, _| {
                for (i, label) in ACTIONS.into_iter().enumerate() {
                    let view = view.clone();
                    menu = menu.item(PopupMenuItem::new(label).checked(i == current).on_click(move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.draft.action = i;
                            cx.notify()
                        });
                    }));
                }
                menu
            });
        let part = vstack(10.).child(heading("Then")).child(hstack(0.).child(pick));
        match current {
            1 => part.child(self.field(5, "Hours")),
            4 => part.child("Stays in the inbox, but never counts as unread and never alerts"),
            5 => {
                let groups = hub(cx)
                    .read(cx)
                    .settings
                    .rules
                    .iter()
                    .filter_map(|r| match &r.then {
                        Then::Group(name) => Some(name.clone()),
                        _ => None,
                    })
                    .collect::<std::collections::BTreeSet<_>>();
                let names = groups.into_iter().enumerate().map(|(i, name)| {
                    let input = self.fields[6].clone();
                    Button::new(("group", i)).label(name.clone()).on_click(move |_, window, cx| {
                        input.update(cx, |state, cx| state.set_value(name.clone(), window, cx))
                    })
                });
                part.child(self.field(6, "Group name")).child(hstack(8.).flex_wrap().children(names))
            }
            _ => part,
        }
    }

    fn preview(&self, rule: &Rule, cx: &App) -> Div {
        let p = cx.palette();
        let now = time::now();
        let hits = caught(&self.threads, rule);
        let n = hits.len();
        let rows = hits.into_iter().take(50).map(|t| {
            hstack(12.)
                .py(px(8.))
                .border_t_1()
                .border_color(color(p.border_muted))
                .child(strong(t.repo.clone()))
                .child(div().flex_1().min_w_0().truncate().child(t.title.clone()))
                .child(rules::reason(&t.reason).to_owned())
                .child(time::timestamp(&t.updated_at, now))
        });
        vstack(8.)
            .child(strong(format!("Catches {n} of {} notifications of the last 60 days", self.threads.len())))
            .children(rows)
            .when(n > 50, |d| d.child(format!("and {} more", n - 50)))
    }
}

impl Focusable for RuleForm {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl Page for RuleForm {
    fn title(&self, _: &App) -> SharedString {
        self.route.title().into()
    }
    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Filter, cx.palette().fg_muted)
    }
    fn route(&self) -> Option<Route> {
        Some(self.route.clone())
    }
}

impl Render for RuleForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let rule = self.draft.rule();
        let issue = problem(&rule);
        let cancel = Button::new("cancel").label("Cancel").on_click(|_, _, cx| open(Route::InboxRules, cx));
        let save = Button::new("save")
            .primary()
            .label("Save")
            .disabled(issue.is_some())
            .on_click(cx.listener(|this, _, _, cx| this.save(cx)));
        let missing = matches!(self.route, Route::InboxRule { index: Some(_), .. }) && self.original.is_none();
        let top = vstack(16.).child(heading(self.route.title()));
        let body = if missing {
            top.child("This rule no longer exists.").child(hstack(0.).child(cancel))
        } else {
            let card = || vstack(16.).p(px(16.)).rounded(px(6.)).border_1().border_color(color(p.border_default));
            let help = "All conditions must match. Any value within a condition can match. Separate repositories, authors and labels with commas. Use acme/* for an organization.";
            let when = card()
                .child(heading("When"))
                .child(help)
                .child(self.field(1, "Repository or organization"))
                .child(self.choices("Reason", &rules::REASONS, |w| &mut w.reason, cx))
                .child(self.field(2, "Author"))
                .child(self.field(3, "Label"))
                .child(self.choices("Kind", KINDS, |w| &mut w.kind, cx))
                .child(self.field(4, "Title words"))
                .child(self.choices("State", STATES, |w| &mut w.state, cx))
                .child(self.choices("Checks", CHECKS, |w| &mut w.checks, cx));
            top.child("Rules only change what Oxel shows. Nothing is sent to GitHub.")
                .child(self.field(0, "Name"))
                .child(when)
                .child(card().child(self.action(cx)))
                .children(self.error.iter().map(|s| div().text_color(color(p.fg_danger)).child(s.clone())))
                .child(
                    hstack(12.)
                        .child(save)
                        .child(cancel)
                        .children(issue.map(|why| div().text_color(color(p.fg_muted)).child(why))),
                )
                .child(self.preview(&rule, cx))
        };
        frame(&self.focus, window, cx, body)
            .key_context("RuleForm")
            .on_action(|_: &Cancel, _, cx| open(Route::InboxRules, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    #[test]
    fn draft_round_trip() {
        let when = When {
            reason: vec!["mention".into(), "*_mention".into()],
            kind: vec!["special".into()],
            ..Default::default()
        };
        for then in [
            Then::Mute,
            Then::Snooze { hours: 6 },
            Then::Group("Releases".into()),
            Then::Archive,
            Then::Alert,
            Then::Highlight,
        ] {
            let rule = Rule { name: "Team".into(), enabled: false, when: when.clone(), then };
            let draft = Draft::from_rule(rule.clone());
            assert_eq!(draft.rule(), rule);
            assert_eq!(Draft::from_rule(draft.rule()), draft);
        }
    }
    #[test]
    fn every_kind_of_alert_is_one_choice() {
        let alerts = KINDS.iter().find(|k| k.1 == "security alert").unwrap().0;
        let when = When { kind: vec![alerts.into()], ..Default::default() };
        let rule = Rule { name: String::new(), enabled: true, when, then: Then::Mute };
        for (kind, fits) in [
            ("RepositoryVulnerabilityAlert", true),
            ("RepositoryDependabotAlertsThread", true),
            ("RepositoryInvitation", false),
        ] {
            assert_eq!(rules::matches(&rule, &Thread { kind: kind.into(), ..Default::default() }), fits);
        }
    }
    #[test]
    fn preview_matches_all_conditions() {
        let when = Query::parse("repo:acme/* reason:mention reason:team_mention").to_when().unwrap();
        let rule = Rule { name: String::new(), enabled: true, when, then: Then::Mute };
        let threads = [("acme/a", "mention"), ("acme/b", "team_mention"), ("other/c", "mention"), ("acme/d", "author")]
            .map(|(repo, reason)| Thread { repo: repo.into(), reason: reason.into(), ..Default::default() });
        assert_eq!(caught(&threads, &rule).len(), 2);
    }
}
