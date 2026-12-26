//! Pure grouping of Home activity feed events.

use std::collections::HashSet;

use github::feed::{Event, EventKind};
use serde::{Deserialize, Serialize};

const WINDOW_SECS: i64 = 24 * 3600;

/// Filter tabs above the Home activity feed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedFilter {
    #[default]
    All,
    Stars,
    Releases,
    Repositories,
    Work,
}

impl FeedFilter {
    pub const ALL: [Self; 5] = [Self::All, Self::Stars, Self::Releases, Self::Repositories, Self::Work];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Stars => "Stars",
            Self::Releases => "Releases",
            Self::Repositories => "Repositories",
            Self::Work => "People's work",
        }
    }

    pub fn matches(self, kind: EventKind) -> bool {
        match self {
            Self::All => true,
            Self::Stars => kind == EventKind::Watch,
            Self::Releases => kind == EventKind::Release,
            Self::Repositories => matches!(kind, EventKind::CreateRepo | EventKind::Public | EventKind::Fork),
            Self::Work => matches!(
                kind,
                EventKind::PullRequest
                    | EventKind::Issues
                    | EventKind::Push
                    | EventKind::Discussion
                    | EventKind::Member
            ),
        }
    }
}

/// One row in the Home activity feed: either one event, several events of the same kind on one
/// repository within 24 hours, or one person's stars across several repositories within 24 hours.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub id: String,
    pub kind: EventKind,
    pub newest_at: String,
    pub newest_unix: i64,
    pub events: Vec<Event>,
    /// True when one person starred multiple repositories within 24 hours (folds out in the UI).
    pub by_actor_stars: bool,
}

impl Group {
    /// Distinct actor logins in newest-first order.
    pub fn actors(&self) -> Vec<&str> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for ev in &self.events {
            if !ev.actor.login.is_empty() && seen.insert(ev.actor.login.to_ascii_lowercase()) {
                out.push(ev.actor.login.as_str());
            }
        }
        out
    }

    /// Distinct repository names in newest-first order.
    pub fn repos(&self) -> Vec<&str> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for ev in &self.events {
            if !ev.repo.name.is_empty() && seen.insert(ev.repo.name.to_ascii_lowercase()) {
                out.push(ev.repo.name.as_str());
            }
        }
        out
    }

    /// Whether this group shows a repository card below its sentence.
    pub fn shows_card(&self) -> bool {
        matches!(self.kind, EventKind::Watch | EventKind::CreateRepo | EventKind::Public | EventKind::Release)
    }
}

/// Unix seconds for GitHub's UTC ISO-8601 timestamps (`YYYY-MM-DDTHH:MM:SSZ`).
pub fn parse_unix(text: &str) -> Option<i64> {
    let number = |r: std::ops::Range<usize>| text.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (h, min, s) = (number(11..13)?, number(14..16)?, number(17..19)?);
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let of_era = y - era * 400;
    let of_year = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    Some(days * 86_400 + h * 3600 + min * 60 + s)
}

/// Deduplicates, filters bots/unknown types, and groups events within 24-hour windows.
pub fn group_events(events: &[Event]) -> Vec<Group> {
    let mut seen_ids = HashSet::new();
    let mut valid: Vec<(i64, EventKind, Event)> = Vec::new();
    for ev in events {
        if !ev.id.is_empty() && !seen_ids.insert(ev.id.as_str()) {
            continue;
        }
        let Some(kind) = ev.event_kind() else { continue };
        if ev.is_bot() && kind != EventKind::Release {
            continue;
        }
        let unix = parse_unix(&ev.created_at).unwrap_or(0);
        valid.push((unix, kind, ev.clone()));
    }
    // Newest first so each group's anchor timestamp is its newest event.
    valid.sort_by_key(|(unix, _, _)| std::cmp::Reverse(*unix));

    // Pass 1: group same kind on the same repository within 24 hours.
    let mut groups: Vec<Group> = Vec::new();
    for (unix, kind, ev) in valid {
        let repo_lower = ev.repo.name.to_ascii_lowercase();
        let target = (!repo_lower.is_empty()).then(|| {
            groups.iter_mut().find(|g| {
                g.kind == kind
                    && g.events[0].repo.name.eq_ignore_ascii_case(&repo_lower)
                    && (g.newest_unix - unix).abs() <= WINDOW_SECS
            })
        });
        if let Some(Some(group)) = target {
            // Avoid listing the same person twice in a Watch group on one repo.
            let dup_watch = kind == EventKind::Watch
                && group.events.iter().any(|e| e.actor.login.eq_ignore_ascii_case(&ev.actor.login));
            if !dup_watch {
                group.events.push(ev);
            }
        } else {
            let id = if !ev.id.is_empty() { ev.id.clone() } else { format!("{kind:?}:{repo_lower}:{unix}") };
            groups.push(Group {
                id,
                kind,
                newest_at: ev.created_at.clone(),
                newest_unix: unix,
                events: vec![ev],
                by_actor_stars: false,
            });
        }
    }

    // Pass 2: group single-actor stars by the same person across multiple repositories within 24 hours.
    let mut out: Vec<Group> = Vec::with_capacity(groups.len());
    for group in groups {
        if group.kind == EventKind::Watch && group.events.len() == 1 {
            let ev = &group.events[0];
            let actor = &ev.actor.login;
            if !actor.is_empty()
                && let Some(existing) = out.iter_mut().find(|g| {
                    g.kind == EventKind::Watch
                        && (g.by_actor_stars || g.events.len() == 1)
                        && g.events[0].actor.login.eq_ignore_ascii_case(actor)
                        && (g.newest_unix - group.newest_unix).abs() <= WINDOW_SECS
                })
            {
                let already = existing.events.iter().any(|e| e.repo.name.eq_ignore_ascii_case(&ev.repo.name));
                if !already {
                    existing.events.push(ev.clone());
                    existing.by_actor_stars = true;
                }
                continue;
            }
        }
        out.push(group);
    }

    out.sort_by_key(|g| std::cmp::Reverse(g.newest_unix));
    out
}

/// Repositories that need a small card below their sentence for the given visible groups.
pub fn card_repos(groups: &[Group]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for g in groups {
        if !g.shows_card() {
            continue;
        }
        for repo in g.repos() {
            if repo.contains('/') && seen.insert(repo.to_ascii_lowercase()) {
                out.push(repo.to_string());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use github::feed::{EventActor, EventRepo, Payload};

    use super::*;

    fn ev(id: &str, kind: &str, actor: &str, repo: &str, at: &str) -> Event {
        Event {
            id: id.into(),
            kind: kind.into(),
            actor: EventActor { login: actor.into(), avatar_url: String::new() },
            repo: EventRepo { name: repo.into() },
            created_at: at.into(),
            ..Default::default()
        }
    }

    #[test]
    fn groups_same_kind_on_same_repo_within_24h_and_splits_older() {
        let input = vec![
            ev("1", "WatchEvent", "mona", "acme/rocket", "2026-12-26T12:00:00Z"),
            ev("2", "WatchEvent", "ada", "acme/rocket", "2026-12-26T06:00:00Z"),
            ev("3", "WatchEvent", "linus", "acme/rocket", "2026-12-25T13:00:00Z"),
            ev("4", "WatchEvent", "priya", "acme/rocket", "2026-12-24T10:00:00Z"),
        ];
        let groups = group_events(&input);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].actors(), ["mona", "ada", "linus"]);
        assert!(!groups[0].by_actor_stars);
        assert_eq!(groups[1].actors(), ["priya"]);
    }

    #[test]
    fn groups_one_person_starring_multiple_repos_within_24h() {
        let input = vec![
            ev("1", "WatchEvent", "ada", "acme/a", "2026-12-26T12:00:00Z"),
            ev("2", "WatchEvent", "ada", "acme/b", "2026-12-26T11:00:00Z"),
            ev("3", "WatchEvent", "ada", "acme/c", "2026-12-26T10:00:00Z"),
            ev("4", "WatchEvent", "ada", "acme/d", "2026-12-26T09:00:00Z"),
        ];
        let groups = group_events(&input);
        assert_eq!(groups.len(), 1);
        assert!(groups[0].by_actor_stars);
        assert_eq!(groups[0].repos(), ["acme/a", "acme/b", "acme/c", "acme/d"]);
    }

    #[test]
    fn deduplicates_ids_skips_unknowns_branches_and_non_release_bots() {
        let mut branch_create = ev("5", "CreateEvent", "ada", "acme/rocket", "2026-12-26T12:00:00Z");
        branch_create.payload = Payload { ref_type: Some("branch".into()), ..Default::default() };
        let mut repo_create = ev("6", "CreateEvent", "ada", "acme/new", "2026-12-26T11:00:00Z");
        repo_create.payload = Payload { ref_type: Some("repository".into()), ..Default::default() };

        let input = vec![
            ev("1", "WatchEvent", "mona", "acme/rocket", "2026-12-26T12:00:00Z"),
            ev("1", "WatchEvent", "mona", "acme/rocket", "2026-12-26T12:00:00Z"),
            ev("2", "MysteryEvent", "mona", "acme/rocket", "2026-12-26T12:00:00Z"),
            ev("3", "PushEvent", "dependabot[bot]", "acme/rocket", "2026-12-26T12:00:00Z"),
            ev("4", "ReleaseEvent", "release-bot[bot]", "acme/rocket", "2026-12-26T10:00:00Z"),
            branch_create,
            repo_create,
        ];
        let groups = group_events(&input);
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].kind, EventKind::Watch);
        assert_eq!(groups[1].kind, EventKind::CreateRepo);
        assert_eq!(groups[2].kind, EventKind::Release);
        assert_eq!(groups[2].actors(), ["release-bot[bot]"]);
    }
}
