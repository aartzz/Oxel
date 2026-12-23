//! The menus above a repository's list. Each of them edits the search text.

use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use github::{
    editing::OrgIssueType,
    models::{Label, Milestone, User},
    projects::ProjectsAnswer,
};
use gpui_kit::{prelude::*, *};
use sync::{Want, editing, projects};
use ui::{ActiveLook, Octicon};

use super::RepoList;
use crate::{
    create::project_choices,
    hub,
    picker::{Picker, PickerEvent, PickerFooter, PickerItem, PickerVisual},
    terms,
    thread::side::{due_label, type_color},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    Author,
    Label,
    Project,
    Milestone,
    Assignee,
    Type,
}

impl Filter {
    /// GitHub's word for it in a search.
    pub fn key(self) -> &'static str {
        match self {
            Self::Author => "author",
            Self::Label => "label",
            Self::Project => "project",
            Self::Milestone => "milestone",
            Self::Assignee => "assignee",
            Self::Type => "type",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Author => "Filter by author",
            Self::Label => "Filter by label",
            Self::Project => "Filter by project",
            Self::Milestone => "Filter by milestone",
            Self::Assignee => "Filter by who's assigned",
            Self::Type => "Filter by type",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Author | Self::Assignee => "Filter people",
            Self::Label => "Filter labels",
            Self::Project => "Filter projects",
            Self::Milestone => "Filter milestones",
            Self::Type => "Filter types",
        }
    }

    /// The choice for what has none of it.
    fn nothing(self) -> Option<&'static str> {
        match self {
            Self::Author => None,
            Self::Label => Some("No labels"),
            Self::Project => Some("No project"),
            Self::Milestone => Some("No milestone"),
            Self::Assignee => Some("Assigned to nobody"),
            Self::Type => Some("No type"),
        }
    }

    fn wants(self, repo: &str) -> Vec<Want> {
        let owner = repo.split_once('/').map_or(repo, |(owner, _)| owner);
        match self {
            Self::Author | Self::Assignee => vec![editing::assignees(repo)],
            Self::Label => vec![editing::labels(repo)],
            Self::Project => vec![projects::of_repo(repo, false, "", None), projects::of_owner(owner, false, "", None)],
            Self::Milestone => vec![editing::milestones(repo)],
            Self::Type => vec![editing::issue_types(owner)],
        }
    }
}

/// The terms for what was chosen in a menu. The empty choice stands for "none", which goes
/// with nothing else, so the later of the two wins.
fn chosen_terms(key: &str, before: &[String], chosen: &[String]) -> Vec<String> {
    if chosen.iter().any(String::is_empty) && !before.iter().any(String::is_empty) {
        return vec![format!("no:{key}")];
    }
    let some: Vec<_> = chosen.iter().filter(|c| !c.is_empty()).map(|c| terms::term(key, c)).collect();
    if some.is_empty() && !chosen.is_empty() { vec![format!("no:{key}")] } else { some }
}

impl RepoList {
    /// What a filter is set to. An empty text stands for "none".
    fn chosen(&self, filter: Filter) -> Vec<String> {
        let mut chosen = terms::values(&self.query, filter.key());
        if terms::wants_none(&self.query, filter.key()) {
            chosen.push(String::new());
        }
        chosen
    }

    pub(super) fn is_set(&self, filter: Filter) -> bool {
        !self.chosen(filter).is_empty()
    }

    /// Adds a filter for something in a row that was clicked.
    pub(super) fn filter_by(&mut self, key: &str, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut all = if key == "label" { terms::values(&self.query, key) } else { vec![] };
        if !all.iter().any(|v| v == value) {
            all.push(value.into());
        }
        let new: Vec<_> = all.iter().map(|value| terms::term(key, value)).collect();
        self.show(terms::set(&self.query, key, &new), window, cx);
    }

    pub(super) fn toggle_filter(&mut self, filter: Filter, window: &mut Window, cx: &mut Context<Self>) {
        // Pressing the button closed the list already, like a press anywhere else.
        if self.just_closed.take().is_some_and(|(of, at)| of == filter && at.elapsed() < Duration::from_millis(400)) {
            return;
        }
        // A press on the button itself doesn't always count as one outside of the list.
        if let Some((_, open)) = self.picker.clone().filter(|(of, _)| *of == filter) {
            let chosen = open.read(cx).selected().to_vec();
            open.update(cx, |_, cx| cx.emit(PickerEvent::Close(chosen)));
            return;
        }
        for want in filter.wants(&self.repo) {
            self.ask(want, None, cx);
        }
        let before = self.chosen(filter);
        let footer = (!before.is_empty())
            .then(|| PickerFooter { label: "Clear this filter".into(), icon: Some(Octicon::FilterRemove) });
        let (items, loading) = self.choices(filter, cx);
        let several = filter == Filter::Label;
        let picker = cx.new(|cx| {
            Picker::new(filter.title(), filter.hint(), several, items, before.clone(), window, cx)
                .with_footer(footer)
                .with_loading(loading)
        });
        cx.subscribe_in(&picker, window, move |this, _, event: &PickerEvent, window, cx| {
            this.picker = None;
            this.just_closed = Some((filter, Instant::now()));
            this.focus.clone().focus(window, cx);
            let new = match event {
                PickerEvent::Close(chosen) if *chosen == before => return cx.notify(),
                PickerEvent::Close(chosen) => chosen_terms(filter.key(), &before, chosen),
                PickerEvent::Footer => vec![],
            };
            this.show(terms::set(&this.query, filter.key(), &new), window, cx);
        })
        .detach();
        self.picker = Some((filter, picker));
        cx.notify();
    }

    pub(super) fn refresh_picker(&mut self, cx: &mut Context<Self>) {
        let Some((filter, picker)) = self.picker.clone() else { return };
        let (items, loading) = self.choices(filter, cx);
        picker.update(cx, |picker, cx| picker.set_items(items, loading, cx));
    }

    fn choices(&self, filter: Filter, cx: &App) -> (Vec<PickerItem>, bool) {
        let account = self.account;
        let shared = hub(cx).read(cx);
        let wants = filter.wants(&self.repo);
        let key = wants[0].key();
        let store = &shared.store;
        let mut items: Vec<PickerItem> = filter
            .nothing()
            .map(|title| PickerItem {
                id: String::new(),
                title: title.into(),
                detail: None,
                visual: PickerVisual::Icon(Octicon::CircleSlash),
            })
            .into_iter()
            .collect();
        match filter {
            Filter::Author | Filter::Assignee => {
                let person = |id: String, title: String, url: String| PickerItem {
                    id,
                    title,
                    detail: None,
                    visual: PickerVisual::Avatar { account, url },
                };
                let mut people = vec![];
                people.extend(shared.account(account).map(|me| {
                    let mut own = person("@me".into(), me.login.clone(), me.avatar_url.clone());
                    own.detail = Some("You".into());
                    own
                }));
                if filter == Filter::Author {
                    // Most of those who open something can't be assigned, so the rows know better.
                    people.extend(self.items.iter().filter_map(|item| item.author.as_ref()).map(|author| {
                        let id = if author.is_bot() { format!("app/{}", author.login) } else { author.login.clone() };
                        person(id, author.name(), author.avatar_url.clone())
                    }));
                }
                let known: Vec<User> = store.list(account, &key).ok().flatten().unwrap_or_default();
                people.extend(known.into_iter().map(|u| person(u.login.clone(), u.login, u.avatar_url)));
                let mut seen = HashSet::new();
                people.retain(|p| seen.insert(p.title.to_lowercase()));
                items.extend(people);
            }
            Filter::Label => {
                let labels: Vec<Label> = store.list(account, &key).ok().flatten().unwrap_or_default();
                items.extend(labels.into_iter().map(|l| PickerItem {
                    id: l.name.clone(),
                    visual: PickerVisual::Color(u32::from_str_radix(&l.color, 16).unwrap_or(0x00ed_eded)),
                    title: l.name,
                    detail: l.description.filter(|d| !d.is_empty()),
                }));
            }
            Filter::Project => {
                let answers: Vec<_> = wants.iter().filter_map(|w| shared.saved::<ProjectsAnswer>(account, w)).collect();
                items.extend(project_choices(answers.iter().map(std::ops::Deref::deref)));
            }
            Filter::Milestone => {
                let milestones: Vec<Milestone> = store.list(account, &key).ok().flatten().unwrap_or_default();
                items.extend(milestones.into_iter().map(|m| PickerItem {
                    id: m.title.clone(),
                    detail: due_label(m.due_on.as_deref()).or(Some("No due date".into())),
                    title: m.title,
                    visual: PickerVisual::Icon(Octicon::Milestone),
                }));
            }
            Filter::Type => {
                let types: Vec<OrgIssueType> = store.page_as(account, &key).ok().flatten().unwrap_or_default();
                let p = cx.palette();
                items.extend(types.into_iter().filter(|t| t.is_enabled).map(|t| PickerItem {
                    id: t.name.clone(),
                    title: t.name,
                    detail: t.description.filter(|d| !d.is_empty()),
                    visual: PickerVisual::Color(type_color(t.color.as_deref(), p) >> 8),
                }));
            }
        }
        let loading = wants.iter().any(|w| shared.engine.page_state(account, &w.key()).loading);
        (items, loading)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn choices_become_terms() {
        let text = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let of = |before: &[&str], chosen: &[&str]| chosen_terms("label", &text(before), &text(chosen));
        assert_eq!(of(&[], &["bug", "good first issue"]), ["label:bug", "label:\"good first issue\""]);
        assert_eq!(of(&["bug"], &["bug", ""]), ["no:label"]);
        assert_eq!(of(&[""], &["", "bug"]), ["label:bug"]);
        assert_eq!(of(&[""], &[""]), ["no:label"]);
        assert!(of(&["bug"], &[]).is_empty());
    }

    #[test]
    fn project_choices_dedup_and_format() {
        use github::projects::{ProjectCard, ProjectCards, ProjectList, ProjectOwner};

        let card = |owner: &str, number: u64, title: &str, closed: bool| ProjectCard {
            number,
            title: title.into(),
            closed,
            owner: ProjectOwner { kind: "Organization".into(), login: owner.into() },
            ..Default::default()
        };
        let answer = |cards: Vec<ProjectCard>| ProjectsAnswer {
            owner: Some(ProjectList {
                projects: ProjectCards { nodes: cards.into_iter().map(Some).collect(), ..Default::default() },
                ..Default::default()
            }),
        };
        let repo = answer(vec![card("acme", 1, "Roadmap", false), card("acme", 2, "Old", true)]);
        let owner = answer(vec![card("acme", 1, "Roadmap", false), card("acme", 3, "Q3", false)]);
        let items = project_choices([&repo, &owner]);
        let summary: Vec<_> = items.iter().map(|i| (i.id.as_str(), i.title.as_str(), i.detail.as_deref())).collect();
        assert_eq!(summary, [("acme/1", "Roadmap", Some("acme/1")), ("acme/3", "Q3", Some("acme/3"))]);
        assert!(items.iter().all(|i| matches!(i.visual, PickerVisual::Icon(Octicon::Table))));
        assert_eq!(chosen_terms(Filter::Project.key(), &[], &["acme/1".into()]), ["project:acme/1"]);
        assert_eq!(chosen_terms(Filter::Project.key(), &[], &[String::new()]), ["no:project"]);
    }
}
