//! Choosing whose commits a list shows and from when, and the way from a commit to its files.

use gpui_kit::{prelude::*, *};
use sync::code::CommitFilter;
use ui::{ActiveLook, Button, ButtonVariants, DropdownMenu, Octicon, PopupMenuItem, Tooltip, time};

use super::commits::CommitsPage;
use crate::{
    Route,
    bits::{hstack, icon_button, page_row},
    hub,
    project::dates::format_iso_day,
};

pub(super) const ALWAYS: &str = "All time";
/// How far back, in days.
const PERIODS: [(&str, i64); 5] =
    [(ALWAYS, 0), ("Past 7 days", 7), ("Past 30 days", 30), ("Past 90 days", 90), ("Past year", 365)];

/// The first day of a period that ends now. A day, not a second, so the answer can be found again.
fn first_day(days: i64, now: i64) -> String {
    if days == 0 { String::new() } else { format_iso_day(now.div_euclid(86_400) - days) }
}

impl CommitsPage {
    pub(super) fn filter_bar(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let (view, chosen) = (cx.weak_entity(), self.filter.author.clone());
        let me = hub(cx).read(cx).accounts.iter().find(|a| a.id == self.account).map(|a| a.login.clone());
        // The user first, then the others by name.
        let others = self.people.iter().filter(|login| Some(*login) != me.as_ref()).cloned();
        let people: Vec<String> = me.iter().cloned().chain(others).collect();
        let says = if chosen.is_empty() { "All people".into() } else { chosen.clone() };
        let person = Button::new("commit-author").small().icon(Octicon::Person).label(says).dropdown_caret(true);
        let person = person.dropdown_menu(move |menu, _, _| {
            let item = |name: String, author: String| {
                let view = view.clone();
                PopupMenuItem::new(name).checked(author == chosen).on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.choose(CommitFilter { author: author.clone(), ..this.filter.clone() }, cx);
                    });
                })
            };
            let menu = menu.item(item("All people".into(), String::new())).separator();
            people.iter().fold(menu, |menu, login| menu.item(item(login.clone(), login.clone())))
        });
        let (view, period) = (cx.weak_entity(), self.period);
        let when = Button::new("commit-period").small().icon(Octicon::Calendar).label(period).dropdown_caret(true);
        let when = when.dropdown_menu(move |menu, _, _| {
            PERIODS.iter().fold(menu, |menu, (name, days)| {
                let view = view.clone();
                menu.item(PopupMenuItem::new(*name).checked(*name == period).on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.period = name;
                        this.choose(CommitFilter { since: first_day(*days, time::now()), ..this.filter.clone() }, cx);
                    });
                }))
            })
        });
        let filtered = self.filter != CommitFilter::default();
        let clear = Button::new("commit-filter-clear").small().ghost().icon(Octicon::X).label("Clear");
        let bar = hstack(8.).child(person).child(when).when(filtered, |d| {
            d.child(clear.on_click(cx.listener(|this, _, _, cx| {
                this.period = ALWAYS;
                this.choose(CommitFilter::default(), cx);
            })))
        });
        page_row(window, bar).flex_none().pb(px(8.))
    }

    /// Opens the files as they were at a commit.
    pub(super) fn browse_button(&self, index: usize, sha: &str, cx: &App) -> impl IntoElement + use<> {
        let route = Route::Code { repo: self.repo.clone(), rev: sha.into(), path: self.path.clone() };
        let says = if self.path.is_empty() { "Browse the files at this commit" } else { "View it at this commit" };
        let account = self.account;
        icon_button(("browse-at", index), Octicon::Code, says, cx.palette())
            .tooltip(move |w, cx| Tooltip::new(says).build(w, cx))
            .on_click(move |e, _, cx| {
                let (route, background) = (route.clone(), e.modifiers().secondary(cx));
                hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, background, cx));
            })
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::{super::testing, *};

    #[test]
    fn a_period_starts_with_a_day() {
        let now = time::parse("2026-03-01T22:10:00Z").unwrap();
        assert_eq!(first_day(0, now), "");
        assert_eq!(first_day(7, now), "2026-02-22");
        assert_eq!(first_day(365, now), "2025-03-01");
    }

    #[gpui_kit::test]
    fn a_filter_asks_for_its_own_list(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        testing::install(dir.path(), cx);
        let filter = CommitFilter { author: "ada".into(), ..Default::default() };
        let commit = |login: &str| {
            let day = "2026-03-01T22:10:00Z";
            serde_json::json!([{
                "sha": "a1", "author": { "login": login },
                "commit": { "message": "Fix", "author": { "name": login, "date": day }, "committer": { "date": day } },
            }])
            .to_string()
        };
        cx.update(|cx| {
            let store = &hub(cx).read(cx).store;
            let all = sync::code::commits_by("acme/rocket", "main", "", 1, &CommitFilter::default());
            let who = serde_json::json!({ "repositoryOwner": { "id": "U_ada" } });
            let day = "2026-03-01T22:10:00Z";
            let hers = serde_json::json!({ "repository": { "object": { "history": {
                "pageInfo": { "hasNextPage": true, "endCursor": "b2 29" },
                "nodes": [{
                    "oid": "b2", "message": "Hers", "authoredDate": day, "committedDate": day,
                    "author": { "name": "Ada", "user": { "login": "ada" } }, "committer": { "name": "Ada" },
                    "signature": { "isValid": true, "state": "VALID" },
                }],
            } } } });
            for (want, answer) in [
                (all, commit("mona")),
                (sync::code::person("ada"), who.to_string()),
                (sync::code::commits_of("acme/rocket", "main", "", None, "U_ada", ""), hers.to_string()),
            ] {
                store.save_page(1, &want.key(), &answer, None, None).unwrap();
            }
        });
        let window = cx.add_window(|_, cx| CommitsPage::new(1, "acme/rocket".into(), "main".into(), String::new(), cx));
        window
            .update(cx, |page, _, cx| {
                assert_eq!(page.people.iter().collect::<Vec<_>>(), ["mona"]);
                page.choose(filter, cx);
                assert_eq!(page.titles(), ["Hers"]);
                // Whoever was seen stays in the menu.
                assert_eq!(page.people.iter().collect::<Vec<_>>(), ["ada", "mona"]);
                page.choose(CommitFilter::default(), cx);
                assert_eq!(page.titles(), ["Fix"]);
            })
            .unwrap();
    }
}
