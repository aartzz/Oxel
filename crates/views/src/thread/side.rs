//! Editable sidebar for issues and pull requests: reviewers, assignees, labels, type, milestone,
//! development links, notifications, participants, lock, and pin.

use std::collections::HashSet;

use github::{
    editing::{Branch, OrgIssueType},
    models::{Label, Team, User},
};
use gpui_kit::{prelude::*, *};
use sync::{Edit, agents, editing, projects};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, DropdownMenu, Octicon, Palette, PopupMenuItem, Switch, Tooltip,
    color, octicon, time,
};

use super::{
    ThreadPage,
    links::Relation,
    offers::{Offer, lock_label},
    projects::project_id,
};
use crate::{
    avatar,
    bits::{code_title, has_profile, hstack, icon_button, label_chip, page_column, person, strong, tag, vstack},
    cards::{self, Subject},
    create, hub, open_link,
    picker::{Picker, PickerEvent, PickerFooter, PickerItem, PickerVisual, Typed},
};

pub(super) const SIDEBAR: f32 = 320.;
/// Between the conversation and the sidebar.
pub(super) const SIDE_GAP: f32 = 24.;

/// Whether the window has room for the sidebar.
pub(super) fn has_sidebar(window: &Window) -> bool {
    window.viewport_size().width >= px(1012.)
}
const FRESH_META: u64 = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PickerKind {
    Reviewers,
    Assignees,
    Labels,
    Type,
    Milestone,
    Projects,
    BaseBranch,
    /// What the issue is tied to.
    Tie(Relation),
}

pub(super) struct ActivePicker {
    pub kind: PickerKind,
    pub initial: Vec<String>,
    pub picker: Entity<Picker>,
}

/// Maps GitHub's issue type color names onto palette foreground colors.
pub(crate) fn type_color(name: Option<&str>, p: &Palette) -> u32 {
    match name.map(|s| s.to_ascii_uppercase()).as_deref() {
        Some("BLUE") => p.fg_note,
        Some("GREEN") => p.fg_success,
        Some("YELLOW") => p.fg_attention,
        Some("ORANGE") => p.fg_severe,
        Some("RED") => p.fg_danger,
        Some("PINK") => p.fg_sponsors,
        Some("PURPLE") => p.fg_done,
        _ => p.fg_muted,
    }
}

/// Copilot among the people of a picker.
fn copilot_item(prefix: &str, does: &str) -> PickerItem {
    PickerItem {
        id: format!("{prefix}{}", agents::COPILOT),
        title: agents::COPILOT.into(),
        detail: Some(does.into()),
        visual: PickerVisual::Icon(Octicon::Agent),
    }
}

pub(crate) fn due_label(due_on: Option<&str>) -> Option<String> {
    Some(format!("Due by {}", time::day(due_on?)?))
}

fn same_set(a: &[String], b: &[String]) -> bool {
    let sa: HashSet<String> = a.iter().map(|s| s.to_lowercase()).collect();
    let sb: HashSet<String> = b.iter().map(|s| s.to_lowercase()).collect();
    sa == sb
}

impl ThreadPage {
    pub(super) fn can_edit_meta(&self, cx: &App) -> bool {
        self.can_change(cx) || self.model.templates.as_ref().is_some_and(|t| t.can_triage())
    }

    pub(super) fn can_push(&self) -> bool {
        self.can_write() || self.model.templates.as_ref().is_some_and(|t| t.can_push())
    }

    pub(super) fn can_triage(&self) -> bool {
        self.model.extra.can_triage() || self.model.templates.as_ref().is_some_and(|t| t.can_triage())
    }

    pub(super) fn open_picker(&mut self, kind: PickerKind, window: &mut Window, cx: &mut Context<Self>) {
        if kind != PickerKind::BaseBranch && !self.can_edit_meta(cx) {
            return;
        }
        if kind == PickerKind::Reviewers && !self.subject.is_pull {
            return;
        }
        if kind == PickerKind::BaseBranch && (!self.subject.is_pull || !self.can_change(cx)) {
            return;
        }
        // Toggle closed if already open for the same kind.
        if let Some(active) = self.picker.take() {
            if active.kind == kind {
                let chosen = active.picker.read(cx).selected().to_vec();
                self.apply_picker(active.kind, active.initial, chosen, window, cx);
                self.focus.clone().focus(window, cx);
                cx.notify();
                return;
            }
            let chosen = active.picker.read(cx).selected().to_vec();
            self.apply_picker(active.kind, active.initial, chosen, window, cx);
        }

        let repo = self.subject.repo.clone();
        let org = repo.split_once('/').map_or(repo.as_str(), |(o, _)| o).to_string();
        match kind {
            PickerKind::Reviewers => {
                self.want(editing::collaborators(&repo), FRESH_META, cx);
                self.want(editing::teams(&repo), FRESH_META, cx);
                self.want(editing::assignees(&repo), FRESH_META, cx);
            }
            PickerKind::Assignees => self.want(editing::assignees(&repo), FRESH_META, cx),
            PickerKind::Labels => self.want(editing::labels(&repo), FRESH_META, cx),
            PickerKind::Type => self.want(editing::issue_types(&org), FRESH_META, cx),
            PickerKind::Milestone => self.want(editing::milestones(&repo), FRESH_META, cx),
            PickerKind::Projects => {
                self.want(projects::of_repo(&repo, false, "", None), FRESH_META, cx);
                self.want(projects::of_owner(&org, false, "", None), FRESH_META, cx);
            }
            PickerKind::BaseBranch => self.want(editing::branches(&repo), FRESH_META, cx),
            PickerKind::Tie(_) => {}
        }

        let (title, placeholder, multi, initial, footer) = match kind {
            PickerKind::Reviewers => {
                let mut cur = Vec::new();
                if let Some(pull) = &self.model.pull {
                    cur.extend(pull.requested_reviewers.iter().map(|u| format!("user:{}", u.login)));
                    cur.extend(pull.requested_teams.iter().map(|t| format!("team:{}", t.slug)));
                }
                ("Request reviewers", "Filter people or teams", true, cur, None)
            }
            PickerKind::Assignees => {
                let cur: Vec<String> = self.model.assignees().iter().map(|u| u.login.clone()).collect();
                let me = self.me(cx).login;
                let footer = (!me.is_empty() && !cur.iter().any(|u| u.eq_ignore_ascii_case(&me)))
                    .then(|| PickerFooter { label: "Assign yourself".into(), icon: Some(Octicon::PersonAdd) });
                ("Assignees", "Filter people", true, cur, footer)
            }
            PickerKind::Labels => {
                let cur = self.model.labels().iter().map(|l| l.name.clone()).collect();
                ("Apply labels", "Filter labels", true, cur, None)
            }
            PickerKind::Type => {
                let cur: Vec<String> =
                    self.model.issue.as_ref().and_then(|i| i.kind_name()).map(|s| s.to_string()).into_iter().collect();
                let footer =
                    (!cur.is_empty()).then(|| PickerFooter { label: "Clear type".into(), icon: Some(Octicon::X) });
                ("Set issue type", "Filter types", false, cur, footer)
            }
            PickerKind::Milestone => {
                let cur: Vec<String> = self.model.milestone().map(|m| m.number.to_string()).into_iter().collect();
                let footer =
                    (!cur.is_empty()).then(|| PickerFooter { label: "Clear milestone".into(), icon: Some(Octicon::X) });
                ("Set milestone", "Filter milestones", false, cur, footer)
            }
            PickerKind::Projects => {
                let cur = self.in_projects(cx).iter().map(|item| project_id(&item.project)).collect();
                ("Projects", "Filter projects", true, cur, None)
            }
            PickerKind::BaseBranch => {
                let cur: Vec<String> = self.model.pull.as_ref().map(|p| p.base.name.clone()).into_iter().collect();
                ("Change base branch", "Filter branches", false, cur, None)
            }
            PickerKind::Tie(relation) => {
                let cur = self.start_finding(relation, cx);
                (relation.title(), "Words, a number or a link", relation.multi(), cur, self.tie_footer(relation))
            }
        };

        let (items, loading) = self.picker_items(kind, cx);
        let init_clone = initial.clone();
        let picker = cx.new(|cx| {
            let picker = Picker::new(title, placeholder, multi, items, init_clone, window, cx)
                .with_footer(footer)
                .with_loading(loading);
            match kind {
                PickerKind::Tie(_) | PickerKind::Milestone => picker.looked_up(),
                PickerKind::Labels => picker.for_labels(self.subject.account, &repo, cx),
                _ => picker,
            }
        });
        if matches!(kind, PickerKind::Milestone) {
            crate::milestones::picker::attach(&picker, self.subject.account, &repo, cx);
        }
        cx.subscribe_in(&picker, window, move |this, _, event: &PickerEvent, window, cx| match event {
            PickerEvent::Close(chosen) => {
                if let Some(active) = this.picker.take() {
                    this.apply_picker(active.kind, active.initial, chosen.clone(), window, cx);
                }
                this.focus.clone().focus(window, cx);
                cx.notify();
            }
            PickerEvent::Footer => {
                this.picker = None;
                match kind {
                    PickerKind::Assignees => {
                        let me = this.me(cx).login;
                        if !me.is_empty() {
                            this.act(Edit::Assignees { add: vec![me], remove: vec![] }, cx);
                        }
                    }
                    PickerKind::Type => this.act(Edit::Type { name: None }, cx),
                    PickerKind::Milestone => this.act(Edit::Milestone { number: None }, cx),
                    PickerKind::Tie(relation) => this.untie(relation, cx),
                    _ => {}
                }
                this.focus.clone().focus(window, cx);
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&picker, |this, _, typed: &Typed, cx| this.typed_in_picker(typed.0.clone(), cx)).detach();
        self.picker = Some(ActivePicker { kind, initial, picker });
        cx.notify();
    }

    pub(super) fn refresh_picker(&mut self, cx: &mut Context<Self>) {
        let Some(kind) = self.picker.as_ref().map(|p| p.kind) else { return };
        if matches!(kind, PickerKind::Milestone) {
            return;
        }
        let (items, loading) = self.picker_items(kind, cx);
        let typed = self.finder_typed();
        if let PickerKind::Tie(relation) = kind {
            self.note_found(relation, cx);
        }
        if let Some(active) = &self.picker {
            active.picker.update(cx, |p, cx| match kind {
                PickerKind::Tie(_) => p.set_found(items, loading, typed, cx),
                _ => p.set_items(items, loading, cx),
            });
        }
    }

    /// Whether Copilot can work on this repository.
    pub(super) fn has_copilot(&self, cx: &App) -> bool {
        let want = agents::copilot(&self.subject.repo);
        let saved = hub(cx).read(cx).saved::<serde_json::Value>(self.subject.account, &want);
        saved.is_some_and(|answer| agents::has_copilot(&answer))
    }

    /// Asks for a review with as much effort as the user picks.
    fn ask_copilot(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.weak_entity();
        Button::new("ask-copilot")
            .small()
            .icon(Octicon::Agent)
            .label("Ask Copilot for a review")
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.label("This uses your plan's credits");
                let usual = std::iter::once((None, "The usual effort"));
                for (effort, words) in usual.chain(agents::EFFORTS.iter().map(|(id, words)| (Some(*id), *words))) {
                    let view = view.clone();
                    menu = menu.item(PopupMenuItem::new(words).on_click(move |_, _, cx| {
                        let edit = Edit::AskCopilot { effort: effort.map(String::from) };
                        let _ = view.update(cx, |this, cx| this.act(edit, cx));
                    }));
                }
                menu
            })
    }

    fn picker_items(&self, kind: PickerKind, cx: &App) -> (Vec<PickerItem>, bool) {
        let hub = hub(cx).read(cx);
        let store = &hub.store;
        let engine = &hub.engine;
        let account = self.subject.account;
        let repo = &self.subject.repo;
        let is_loading = |key: &str| engine.page_state(account, key).loading;

        match kind {
            PickerKind::Reviewers => {
                let col_key = editing::collaborators(repo).key();
                let team_key = editing::teams(repo).key();
                let asg_key = editing::assignees(repo).key();
                let author = self.model.author().map(|u| u.login.to_lowercase());
                let mut seen = HashSet::new();
                let mut items = Vec::new();
                if self.has_copilot(cx) {
                    seen.insert(agents::COPILOT.to_lowercase());
                    items.push(copilot_item("user:", "Reviews the changes, with your plan's credits"));
                }
                let known = self.model.extra.pull_request.iter().flat_map(|extra| &extra.suggested_reviewers);
                for suggested in known.flatten() {
                    let reviewer = &suggested.reviewer;
                    let low = reviewer.login.to_lowercase();
                    if low.is_empty() || author.as_deref() == Some(low.as_str()) || !seen.insert(low) {
                        continue;
                    }
                    let why = match (suggested.is_author, suggested.is_commenter) {
                        (true, _) => "Suggested: changed these files before",
                        (_, true) => "Suggested: commented on these files before",
                        _ => "Suggested",
                    };
                    items.push(PickerItem {
                        id: format!("user:{}", reviewer.login),
                        title: reviewer.login.clone(),
                        detail: Some(why.into()),
                        visual: PickerVisual::Avatar { account, url: reviewer.avatar_url.clone() },
                    });
                }
                let users: Vec<User> = store
                    .list(account, &col_key)
                    .ok()
                    .flatten()
                    .unwrap_or_default()
                    .into_iter()
                    .chain(store.list(account, &asg_key).ok().flatten().unwrap_or_default())
                    .chain(self.model.participants())
                    .collect();
                for u in users {
                    let low = u.login.to_lowercase();
                    if author.as_deref() == Some(low.as_str()) || !seen.insert(low) {
                        continue;
                    }
                    items.push(PickerItem {
                        id: format!("user:{}", u.login),
                        title: u.login,
                        detail: u.name,
                        visual: PickerVisual::Avatar { account, url: u.avatar_url },
                    });
                }
                let teams: Vec<Team> = store.list(account, &team_key).ok().flatten().unwrap_or_default();
                for t in teams {
                    items.push(PickerItem {
                        id: format!("team:{}", t.slug),
                        title: t.name,
                        detail: Some(format!("@{}", t.slug)),
                        visual: PickerVisual::Icon(Octicon::People),
                    });
                }
                (items, is_loading(&col_key) || is_loading(&team_key))
            }
            PickerKind::Assignees => {
                let key = editing::assignees(repo).key();
                let mut seen = HashSet::new();
                let mut items = Vec::new();
                if self.has_copilot(cx) && self.model.pull.is_none() {
                    seen.insert(agents::COPILOT.to_lowercase());
                    items.push(copilot_item("", "Works on it and opens a pull request, with your plan's credits"));
                }
                let users: Vec<User> = store
                    .list(account, &key)
                    .ok()
                    .flatten()
                    .unwrap_or_default()
                    .into_iter()
                    .chain(self.model.participants())
                    .collect();
                for u in users {
                    if !seen.insert(u.login.to_lowercase()) {
                        continue;
                    }
                    items.push(PickerItem {
                        id: u.login.clone(),
                        title: u.login,
                        detail: u.name,
                        visual: PickerVisual::Avatar { account, url: u.avatar_url },
                    });
                }
                (items, is_loading(&key))
            }
            PickerKind::Labels => {
                let key = editing::labels(repo).key();
                let labels: Vec<Label> = store.list(account, &key).ok().flatten().unwrap_or_default();
                let items = labels
                    .into_iter()
                    .map(|l| {
                        let hex = u32::from_str_radix(&l.color, 16).unwrap_or(0x00ed_eded);
                        PickerItem {
                            id: l.name.clone(),
                            title: l.name,
                            detail: l.description.filter(|d| !d.is_empty()),
                            visual: PickerVisual::Color(hex),
                        }
                    })
                    .collect();
                (items, is_loading(&key))
            }
            PickerKind::Type => {
                let org = repo.split_once('/').map_or(repo.as_str(), |(o, _)| o);
                let key = editing::issue_types(org).key();
                let types: Vec<OrgIssueType> = store.page_as(account, &key).ok().flatten().unwrap_or_default();
                let p = cx.palette();
                let items = types
                    .into_iter()
                    .filter(|t| t.is_enabled)
                    .map(|t| {
                        let hex = type_color(t.color.as_deref(), p) >> 8;
                        PickerItem {
                            id: t.name.clone(),
                            title: t.name,
                            detail: t.description.filter(|d| !d.is_empty()),
                            visual: PickerVisual::Color(hex),
                        }
                    })
                    .collect();
                (items, is_loading(&key))
            }
            PickerKind::Milestone => (vec![], false),
            PickerKind::Projects => {
                let owner = repo.split_once('/').map_or(repo.as_str(), |(o, _)| o);
                let keys =
                    [projects::of_repo(repo, false, "", None).key(), projects::of_owner(owner, false, "", None).key()];
                let cards = create::load_projects(account, repo, cx);
                let mut items: Vec<_> = cards.iter().map(create::project_item).collect();
                // One from elsewhere is ticked too, so that it can be taken out.
                for item in self.in_projects(cx) {
                    let id = project_id(&item.project);
                    if !item.project.closed && !items.iter().any(|i| i.id == id) {
                        items.push(PickerItem {
                            title: item.project.title.clone(),
                            detail: Some(id.clone()),
                            id,
                            visual: PickerVisual::Icon(Octicon::Table),
                        });
                    }
                }
                (items, keys.iter().any(|key| is_loading(key)))
            }
            PickerKind::BaseBranch => {
                let key = editing::branches(repo).key();
                let list: Vec<Branch> = store.list(account, &key).ok().flatten().unwrap_or_default();
                let items = list
                    .into_iter()
                    .map(|b| PickerItem {
                        id: b.name.clone(),
                        title: b.name,
                        detail: b.protected.then(|| "protected".into()),
                        visual: PickerVisual::Icon(Octicon::GitBranch),
                    })
                    .collect();
                (items, is_loading(&key))
            }
            PickerKind::Tie(relation) => self.found_items(relation, cx),
        }
    }

    fn apply_picker(
        &mut self,
        kind: PickerKind,
        initial: Vec<String>,
        chosen: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if same_set(&initial, &chosen) {
            return;
        }
        match kind {
            PickerKind::Reviewers => {
                let split = |list: &[String]| -> (Vec<String>, Vec<String>) {
                    let mut users = Vec::new();
                    let mut teams = Vec::new();
                    for id in list {
                        if let Some(u) = id.strip_prefix("user:") {
                            users.push(u.to_string());
                        } else if let Some(t) = id.strip_prefix("team:") {
                            teams.push(t.to_string());
                        }
                    }
                    (users, teams)
                };
                let (old_u, old_t) = split(&initial);
                let (new_u, new_t) = split(&chosen);
                let add_users: Vec<String> =
                    new_u.iter().filter(|u| !old_u.iter().any(|o| o.eq_ignore_ascii_case(u))).cloned().collect();
                let remove_users: Vec<String> =
                    old_u.iter().filter(|u| !new_u.iter().any(|n| n.eq_ignore_ascii_case(u))).cloned().collect();
                let add_teams: Vec<String> =
                    new_t.iter().filter(|t| !old_t.iter().any(|o| o.eq_ignore_ascii_case(t))).cloned().collect();
                let remove_teams: Vec<String> =
                    old_t.iter().filter(|t| !new_t.iter().any(|n| n.eq_ignore_ascii_case(t))).cloned().collect();
                // Another request than the one for people.
                let (copilot, add_users): (Vec<_>, Vec<_>) =
                    add_users.into_iter().partition(|login| agents::is_copilot(login));
                if !copilot.is_empty() {
                    self.act(Edit::AskCopilot { effort: None }, cx);
                }
                if !add_users.is_empty()
                    || !add_teams.is_empty()
                    || !remove_users.is_empty()
                    || !remove_teams.is_empty()
                {
                    self.act(Edit::Reviewers { add_users, add_teams, remove_users, remove_teams }, cx);
                }
            }
            PickerKind::Assignees => {
                let add: Vec<String> =
                    chosen.iter().filter(|u| !initial.iter().any(|o| o.eq_ignore_ascii_case(u))).cloned().collect();
                let remove: Vec<String> =
                    initial.iter().filter(|u| !chosen.iter().any(|n| n.eq_ignore_ascii_case(u))).cloned().collect();
                if !add.is_empty() || !remove.is_empty() {
                    self.act(Edit::Assignees { add, remove }, cx);
                }
            }
            PickerKind::Labels => {
                self.act(Edit::Labels { names: chosen }, cx);
            }
            PickerKind::Type => {
                let name = chosen.into_iter().next();
                self.act(Edit::Type { name }, cx);
            }
            PickerKind::Milestone => {
                if crate::milestones::picker::action(
                    self.subject.account,
                    &self.subject.repo,
                    &chosen,
                    window,
                    cx,
                    |this, n, cx| this.act(Edit::Milestone { number: Some(n) }, cx),
                ) {
                    return;
                }
                let number = chosen.first().and_then(|s| s.parse::<u64>().ok());
                self.act(Edit::Milestone { number }, cx);
            }
            PickerKind::Projects => self.change_projects(&initial, &chosen, cx),
            PickerKind::BaseBranch => {
                if let Some(branch) = chosen.into_iter().next() {
                    self.act(Edit::ChangeBase { branch }, cx);
                }
            }
            PickerKind::Tie(relation) => self.apply_ties(relation, &initial, &chosen, window, cx),
        }
    }

    pub(super) fn picker_overlay(&self, window: &Window) -> Option<AnyElement> {
        let active = self.picker.as_ref().filter(|a| !matches!(a.kind, PickerKind::BaseBranch))?;
        let column = page_column(window).flex().justify_end().child(active.picker.clone());
        let place = div().absolute().top(self.picker_top()).left_0().right_0().child(column);
        Some(deferred(place).with_priority(2).into_any_element())
    }

    /// This one opens under the branch's name instead.
    pub(super) fn base_picker(&self) -> Option<Entity<Picker>> {
        let active = self.picker.as_ref().filter(|a| matches!(a.kind, PickerKind::BaseBranch))?;
        Some(active.picker.clone())
    }

    pub(super) fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let account = self.subject.account;
        let editable = self.can_edit_meta(cx);

        let section = |title: &'static str,
                       kind: Option<PickerKind>,
                       none: &'static str,
                       rows: Vec<AnyElement>,
                       cx: &mut Context<Self>| {
            let empty = rows.is_empty();
            let heading = hstack(4.)
                .w_full()
                .child(
                    div()
                        .flex_1()
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(p.fg_muted))
                        .child(title),
                )
                .when_some(kind.filter(|_| editable), |d, k| {
                    d.child(
                        icon_button(SharedString::from(format!("gear-{title}")), Octicon::Gear, title, p)
                            .size(px(24.))
                            .on_click(cx.listener(move |this, _, window, cx| this.open_picker(k, window, cx))),
                    )
                });
            vstack(8.)
                .py(px(16.))
                .border_b_1()
                .border_color(color(p.border_muted))
                .child(heading)
                .children(rows)
                .when(empty && !none.is_empty(), |d| {
                    d.child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(none))
                })
        };

        // 1. Reviewers (PRs only)
        let mut reviewers = vec![];
        if let Some(extra) = &self.model.extra.pull_request {
            for (i, review) in extra.latest_reviews.iter().enumerate() {
                let Some(author) = &review.author else { continue };
                // A comment after an approval doesn't take the approval away.
                let counts = extra.latest_opinionated_reviews.iter();
                let mut counts = counts.filter(|r| r.author.as_ref().is_some_and(|a| a.login == author.login));
                let review = counts.next().unwrap_or(review);
                let asked = self.model.pull.as_ref().map(|p| &p.requested_reviewers);
                if asked.is_some_and(|asked| asked.iter().any(|u| u.login == author.login)) {
                    continue;
                }
                let (icon, tint) = match review.state.as_str() {
                    "APPROVED" => (Octicon::Check, p.fg_success),
                    "CHANGES_REQUESTED" => (Octicon::FileDiff, p.fg_danger),
                    _ => (Octicon::Comment, p.fg_muted),
                };
                let user =
                    User { login: author.login.clone(), avatar_url: author.avatar_url.clone(), ..Default::default() };
                let login = author.login.clone();
                let row = hstack(6.)
                    .child(person(account, &user, cx).flex_1().min_w_0())
                    .when(editable, |d| {
                        d.child(
                            icon_button(("rerequest", i), Octicon::Sync, "Re-request review", p)
                                .size(px(24.))
                                .tooltip(|window, cx| Tooltip::new("Re-request review").build(window, cx))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.act(
                                        Edit::Reviewers {
                                            add_users: vec![login.clone()],
                                            add_teams: vec![],
                                            remove_users: vec![],
                                            remove_teams: vec![],
                                        },
                                        cx,
                                    );
                                })),
                        )
                    })
                    .children(self.dismiss_button(review, i, cx))
                    .child(octicon(icon, tint));
                reviewers.push(row.into_any_element());
            }
        }
        if let Some(pull) = &self.model.pull {
            let waiting = || octicon(Octicon::DotFill, p.fg_attention);
            let requests = self.model.extra.pull_request.as_ref().map(|e| &e.review_requests);
            let owner = |name: &str| {
                let owns = requests.is_some_and(|all| {
                    all.iter().filter(|r| r.as_code_owner).filter_map(|r| r.requested_reviewer.as_ref()).any(|r| {
                        [&r.login, &r.slug].into_iter().flatten().any(|known| known.eq_ignore_ascii_case(name))
                    })
                });
                owns.then(|| {
                    div()
                        .id(SharedString::from(format!("owner-{name}")))
                        .tooltip(|window, cx| Tooltip::new("Code owner").build(window, cx))
                        .child(octicon(Octicon::ShieldLock, p.fg_muted))
                })
            };
            for (i, user) in pull.requested_reviewers.iter().enumerate() {
                let login = user.login.clone();
                reviewers.push(
                    hstack(6.)
                        .child(person(account, user, cx).flex_1().min_w_0())
                        .children(owner(&user.login))
                        .when(editable, |d| {
                            d.child(
                                icon_button(("rm-rev-user", i), Octicon::X, "Remove reviewer", p)
                                    .size(px(20.))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.act(
                                            Edit::Reviewers {
                                                add_users: vec![],
                                                add_teams: vec![],
                                                remove_users: vec![login.clone()],
                                                remove_teams: vec![],
                                            },
                                            cx,
                                        );
                                    })),
                            )
                        })
                        .child(waiting())
                        .into_any_element(),
                );
            }
            let asked = pull.requested_reviewers.iter().any(|u| agents::is_copilot(&u.login));
            if editable && !asked && pull.state == "open" && self.has_copilot(cx) {
                reviewers.push(hstack(0.).child(self.ask_copilot(cx)).into_any_element());
            }
            for (i, team) in pull.requested_teams.iter().enumerate() {
                let slug = team.slug.clone();
                let team_name = match self.subject.repo.split_once('/') {
                    Some((org, _)) if !team.slug.is_empty() => {
                        let (org, slug) = (org.to_string(), team.slug.clone());
                        let route =
                            crate::Route::Team { org: org.clone(), slug: slug.clone(), tab: crate::TeamTab::default() };
                        let name = strong(&team.name).id(("asked-team", i)).aria_label(team.name.clone());
                        cards::pointed(
                            crate::bits::leads_to(name, account, route),
                            account,
                            Subject::Team { org, slug },
                        )
                        .into_any_element()
                    }
                    _ => strong(&team.name).into_any_element(),
                };
                let name = hstack(8.).flex_1().min_w_0().child(octicon(Octicon::People, p.fg_muted)).child(team_name);
                reviewers.push(
                    hstack(6.)
                        .child(name)
                        .children(owner(&team.slug))
                        .when(editable, |d| {
                            d.child(
                                icon_button(("rm-rev-team", i), Octicon::X, "Remove team reviewer", p)
                                    .size(px(20.))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.act(
                                            Edit::Reviewers {
                                                add_users: vec![],
                                                add_teams: vec![],
                                                remove_users: vec![],
                                                remove_teams: vec![slug.clone()],
                                            },
                                            cx,
                                        );
                                    })),
                            )
                        })
                        .child(waiting())
                        .into_any_element(),
                );
            }
        }

        // 2. Assignees (with "assign yourself")
        let mut assignees: Vec<AnyElement> =
            self.model.assignees().iter().map(|u| person(account, u, cx).into_any_element()).collect();
        if assignees.is_empty() && editable {
            let me = self.me(cx).login;
            if !me.is_empty() {
                assignees.push(
                    hstack(4.)
                        .text_size(px(12.))
                        .text_color(color(p.fg_muted))
                        .child("No one —")
                        .child(
                            div()
                                .id("assign-yourself")
                                .role(Role::Button)
                                .aria_label("Assign yourself")
                                .cursor_pointer()
                                .text_color(color(p.fg_link))
                                .hover(|s| s.underline())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.act(Edit::Assignees { add: vec![me.clone()], remove: vec![] }, cx);
                                }))
                                .child("assign yourself"),
                        )
                        .into_any_element(),
                );
            }
        }

        // 3. Labels
        let labels = match self.model.labels() {
            [] => vec![],
            some => vec![
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(4.))
                    .children(some.iter().map(|l| {
                        cards::pointed(
                            label_chip(l, p),
                            account,
                            Subject::Label { repo: self.subject.repo.clone(), name: l.name.clone() },
                        )
                    }))
                    .into_any_element(),
            ],
        };

        // 4. Type (issues only, when the org has types or one is set)
        let show_type = self.has_types();
        let issue_type_rows: Vec<AnyElement> = self
            .model
            .issue
            .as_ref()
            .and_then(|i| i.kind.as_ref())
            .map(|k| {
                let tint = type_color(k.color.as_deref(), p);
                div().flex().child(tag(k.name.clone(), tint, tint)).into_any_element()
            })
            .into_iter()
            .collect();

        // 5. Milestone (with progress bar and due date)
        let milestone: Vec<AnyElement> = self
            .model
            .milestone()
            .map(|m| {
                let total = m.open_issues + m.closed_issues;
                let pct = if total == 0 { 0.0 } else { m.closed_issues as f32 / total as f32 };
                let bar = div()
                    .w_full()
                    .h(px(8.))
                    .rounded_full()
                    .bg(color(p.bg_neutral_muted))
                    .overflow_hidden()
                    .child(div().h_full().w(relative(pct)).bg(color(p.bg_success_emphasis)));
                vstack(4.)
                    .w_full()
                    .child(bar)
                    .child(
                        hstack(6.).child(octicon(Octicon::Milestone, p.fg_muted)).child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .child(m.title.clone())
                                .id("milestone-link")
                                .aria_label(m.title.clone())
                                .when(m.number != 0, |d| {
                                    let d = cards::pointed(
                                        d,
                                        account,
                                        Subject::Milestone { repo: self.subject.repo.clone(), number: m.number },
                                    );
                                    crate::bits::leads_to(
                                        d,
                                        account,
                                        crate::Route::Milestone { repo: self.subject.repo.clone(), number: m.number },
                                    )
                                }),
                        ),
                    )
                    .children(
                        due_label(m.due_on.as_deref())
                            .map(|due| div().text_size(px(12.)).text_color(color(p.fg_muted)).child(due)),
                    )
                    .into_any_element()
            })
            .into_iter()
            .collect();

        // 6. Development (linked issues/PRs)
        let closes = self.model.extra.pull_request.iter().flat_map(|e| e.closing_issues_references.iter());
        let mut development: Vec<AnyElement> = closes
            .enumerate()
            .map(|(i, issue)| {
                let url = format!("https://github.com/{}/issues/{}", issue.repository.name_with_owner, issue.number);
                let (icon, tint) = match issue.state.as_str() {
                    "OPEN" => (Octicon::IssueOpened, p.fg_open),
                    _ => (Octicon::IssueClosed, p.fg_done),
                };
                let row = hstack(8.)
                    .id(("dev-link", i))
                    .role(Role::Link)
                    .aria_label(issue.title.clone())
                    .cursor_pointer()
                    .hover(|s| s.text_color(color(p.fg_link)))
                    .on_click(move |e, _, cx| open_link(account, &url, e.modifiers().secondary(cx), cx))
                    .child(octicon(icon, tint))
                    .child(div().flex_1().min_w_0().truncate().child(code_title(&issue.title, cx)));
                cards::pointed(
                    row,
                    account,
                    Subject::Thread { repo: issue.repository.name_with_owner.clone(), number: issue.number },
                )
                .into_any_element()
            })
            .collect();
        if !development.is_empty() && self.model.pull.as_ref().is_some_and(|p| p.is_open()) {
            let count = if development.len() == 1 { "this issue" } else { "these issues" };
            let text = format!("Successfully merging this pull request may close {count}.");
            let text = div().text_size(px(12.)).text_color(color(p.fg_muted)).child(text);
            development.insert(0, text.into_any_element());
        }

        // 7. Notifications
        let subscribed = self.subscribed_state();
        let offers = self.offers(cx);
        let quiet = |offer: &Offer, cx: &mut Context<Self>| {
            offer.clone().button(cx).ghost().justify_start().px_0().small().icon(offer.icon)
        };
        let of = |id: &str| offers.iter().find(|offer| offer.id == id);
        let notif_btn = of("toggle-subscribe").map(|offer| offer.clone().button(cx).small().icon(offer.icon));
        let notif_hint =
            if subscribed { "You're receiving notifications." } else { "You're not receiving notifications." };
        let notifications = vec![
            vstack(6.)
                .children(notif_btn)
                .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(notif_hint))
                .into_any_element(),
        ];

        // 8. Participants
        let participants = self.model.participants();
        let part_title = if participants.len() == 1 {
            "1 participant".to_string()
        } else {
            format!("{} participants", participants.len())
        };
        let part_row = div().flex().flex_wrap().gap(px(4.)).children(participants.iter().enumerate().map(|(i, u)| {
            let login = u.login.clone();
            let el = div()
                .id(("participant", i))
                .tooltip(move |window, cx| Tooltip::new(login.clone()).build(window, cx))
                .child(avatar(account, &u.avatar_url, 24., cx));
            if has_profile(&u.login) {
                cards::pointed(el, account, Subject::Person { login: u.login.clone() })
            } else {
                el
            }
        }));

        // 9. Lock conversation & Pin issue
        let locks: Vec<_> = offers.iter().filter(|offer| lock_label(offer.id).is_some()).cloned().collect();
        let view = cx.weak_entity();
        let lock = (!locks.is_empty()).then(|| {
            Button::new("lock-conversation")
                .ghost()
                .justify_start()
                .px_0()
                .small()
                .icon(Octicon::Lock)
                .label("Lock conversation")
                .dropdown_menu(move |mut menu, _, _| {
                    for offer in &locks {
                        let (view, what) = (view.clone(), offer.what.clone());
                        let label = lock_label(offer.id).unwrap_or(offer.name);
                        menu = menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                            let _ = view.update(cx, |this, cx| this.take(what.clone(), window, cx));
                        }));
                    }
                    menu
                })
                .into_any_element()
        });
        let unlock = of("unlock-conversation").map(|offer| quiet(offer, cx).into_any_element());
        let lock_control = lock.or(unlock);
        let pin_control = of("pin-issue").map(|offer| quiet(offer, cx));
        let to_draft = of("to-draft").map(|offer| quiet(offer, cx));
        let maintainer_edits = self.maintainer_edits_control(cx);

        div()
            .id("sidebar")
            .w(px(SIDEBAR))
            .max_h_full()
            .flex_none()
            .overflow_y_scroll()
            .track_scroll(&self.side_scroll)
            // It scrolls on its own only if it has to.
            .when(self.side_scroll.max_offset().y > px(0.), |d| d.occlude())
            .pt(px(8.))
            .pb(px(32.))
            .when(self.subject.is_pull && (!reviewers.is_empty() || self.model.extra.pull_request.is_some()), |d| {
                d.child(section("Reviewers", Some(PickerKind::Reviewers), "No reviews", reviewers, cx))
            })
            .child(section("Assignees", Some(PickerKind::Assignees), "No one assigned", assignees, cx))
            .child(section("Labels", Some(PickerKind::Labels), "None yet", labels, cx))
            .when(show_type, |d| d.child(section("Type", Some(PickerKind::Type), "No type", issue_type_rows, cx)))
            .children(self.fields_section(cx))
            .children(self.projects_section(cx))
            .child(section("Milestone", Some(PickerKind::Milestone), "No milestone", milestone, cx))
            .when(self.subject.is_pull && (!development.is_empty() || self.model.extra.pull_request.is_some()), |d| {
                d.child(section("Development", None, "None yet", development, cx))
            })
            .children(self.relationships(cx))
            .children(self.issue_development(cx))
            .when(!self.model.documents.is_empty(), |d| {
                let rows = self
                    .model
                    .documents
                    .iter()
                    .map(|doc| {
                        let repo = self.subject.repo.clone();
                        let number = self.subject.number;
                        let row = hstack(8.)
                            .id(("issue-document", doc.number))
                            .role(Role::Link)
                            .aria_label(doc.name.clone())
                            .cursor_pointer()
                            .hover(|s| s.text_color(color(p.fg_link)))
                            .child(octicon(Octicon::File, p.fg_muted))
                            .child(div().flex_1().min_w_0().truncate().child(doc.name.clone()));
                        if matches!(doc.kind.as_str(), "plan" | "generic") {
                            crate::bits::leads_to(
                                row,
                                self.subject.account,
                                crate::Route::IssueDocument { repo, number, document: doc.number },
                            )
                        } else {
                            let url = document_url(doc.html_url.as_deref(), &repo, number);
                            row.child(octicon(Octicon::LinkExternal, p.fg_muted))
                                .on_click(move |_, _, cx| crate::leave(&url, crate::Gap::FileType, cx))
                        }
                        .into_any_element()
                    })
                    .collect();
                d.child(section("Documents", None, "", rows, cx))
            })
            .child(section("Notifications", None, "", notifications, cx))
            .when(!participants.is_empty(), |d| {
                d.child(
                    vstack(8.)
                        .py(px(16.))
                        .border_b_1()
                        .border_color(color(p.border_muted))
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(p.fg_muted))
                                .child(part_title),
                        )
                        .child(part_row),
                )
            })
            .when(
                lock_control.is_some() || pin_control.is_some() || to_draft.is_some() || maintainer_edits.is_some(),
                |d| {
                    d.child(
                        vstack(4.)
                            .py(px(12.))
                            .children(maintainer_edits)
                            .children(to_draft)
                            .children(lock_control)
                            .children(pin_control),
                    )
                },
            )
    }

    /// Whether maintainers may push to a personal fork's branch: editable by the author, read-only
    /// for others who can push. GitHub doesn't offer this for organization-owned forks.
    pub(super) fn maintainer_edits_visibility(&self) -> Option<(bool, bool)> {
        if !self.subject.is_pull {
            return None;
        }
        let pull = self.model.pull.as_ref().filter(|p| p.is_open())?;
        let is_personal_fork = pull.head.repo.as_ref().is_some_and(|r| {
            !r.full_name.eq_ignore_ascii_case(&self.subject.repo) && !r.owner.kind.eq_ignore_ascii_case("Organization")
        });
        if !is_personal_fork {
            return None;
        }
        let is_author = pull.user.as_ref().is_some_and(|u| u.id == self.subject.account)
            || self.model.extra.pull_request.as_ref().is_some_and(|e| e.viewer_did_author);
        if !is_author && !self.can_push() {
            return None;
        }
        Some((pull.maintainer_can_modify, is_author))
    }

    fn maintainer_edits_control(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (allowed, editable) = self.maintainer_edits_visibility()?;
        let switch = Switch::new("maintainer-can-modify")
            .accessibility_label("Allow edits by maintainers")
            .label("Allow edits by maintainers")
            .checked(allowed)
            .disabled(!editable)
            .on_click(cx.listener(move |this, on: &bool, _, cx| {
                if editable {
                    this.act(Edit::MaintainerCanModify { allowed: *on }, cx);
                }
            }));
        Some(div().py(px(4.)).child(switch).into_any_element())
    }

    pub(super) fn subscribed_state(&self) -> bool {
        if let Some(pull) = &self.model.extra.pull_request {
            return pull.viewer_subscription.as_deref() == Some("SUBSCRIBED");
        }
        if let Some(issue) = &self.model.links {
            return issue.viewer_subscription.as_deref() == Some("SUBSCRIBED");
        }
        // A refused choice leaves things as they were.
        let refused = |id| self.model.refused.iter().any(|entry| entry.id == id);
        self.subscribed.is_some_and(|(id, on)| on != refused(id))
    }
}

fn document_url(url: Option<&str>, repo: &str, number: u64) -> String {
    url.filter(|url| crate::leave::is_web(url))
        .map(str::to_owned)
        .unwrap_or_else(|| crate::Route::Issue { repo: repo.into(), number }.url())
}

#[cfg(test)]
mod document_tests {
    #[test]
    fn unsafe_documents_open_the_issue() {
        for url in [None, Some("file:///etc/passwd"), Some("javascript:alert(1)")] {
            assert_eq!(super::document_url(url, "acme/rocket", 38), "https://github.com/acme/rocket/issues/38");
        }
        let url = "https://example.org/plan";
        assert_eq!(super::document_url(Some(url), "acme/rocket", 38), url);
    }
}
