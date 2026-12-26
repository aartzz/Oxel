//! What the graph shows, kept by clone: hidden branches, first parents, merges closed. And the marks at a commit:
//! its author's picture, whether it is yours, and whether it is pushed.

use super::{
    LocalPage,
    drag_branch::{branch_name, full_name},
    history::lane_color,
};
use crate::{
    bits::{hstack, vstack},
    hub,
};
use git::{Commit, LogOptions};
use gpui_kit::{prelude::*, *};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, path::Path};
use ui::{
    ActiveLook, Button, Checkbox, Disableable, DropdownMenu, Input, InputEvent, InputState, Octicon, PopupMenuItem,
    Scrollbar, WindowExt, color, octicon,
};

#[derive(Default, Clone, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub(super) struct GraphChoice {
    hidden: Vec<String>,
    first_parent: bool,
    pub collapse: bool,
    pub mine: bool,
}

impl GraphChoice {
    fn key(path: &Path) -> String {
        format!("graph:{}", path.display())
    }
    pub fn load(path: &Path, cx: &App) -> Self {
        hub(cx).read(cx).store.setting(&Self::key(path)).ok().flatten().unwrap_or_default()
    }
    fn save(&self, path: &Path, cx: &App) {
        let store = &hub(cx).read(cx).store;
        let key = Self::key(path);
        if self == &Self::default() {
            let _ = store.forget_setting(&key);
        } else {
            let _ = store.set_setting(&key, self);
        }
    }
    pub fn options(&self, search: Option<String>, opened: &HashSet<String>, skip: usize, limit: usize) -> LogOptions {
        let sha = search.as_ref().is_some_and(|q| q.len() >= 7 && q.bytes().all(|b| b.is_ascii_hexdigit()));
        LogOptions {
            all: true,
            skip,
            limit,
            hidden: if sha { vec![] } else { self.hidden.clone() },
            first_parent: search.is_none() && self.first_parent,
            collapse: (search.is_none() && self.collapse).then(|| opened.clone()),
            search,
            ..Default::default()
        }
    }
}

enum Visibility {
    All,
    Current,
    Toggle(String),
}

impl GraphChoice {
    /// `branch` is a full name. Earlier versions kept short ones.
    pub(super) fn hides(&self, branch: &str) -> bool {
        let short = branch.strip_prefix("refs/heads/").or_else(|| branch.strip_prefix("refs/remotes/"));
        self.hidden.iter().any(|name| name == branch || Some(&name[..]) == short)
    }

    fn change_hidden(&mut self, branches: impl Iterator<Item = (String, bool)>, change: Visibility) {
        let hidden = branches
            .filter(|(name, current)| {
                !current
                    && match &change {
                        Visibility::All => false,
                        Visibility::Current => true,
                        Visibility::Toggle(target) => self.hides(name) ^ (target == name),
                    }
            })
            .map(|(name, _)| name)
            .collect();
        self.hidden = hidden;
    }
}

impl LocalPage {
    fn apply_choice(&mut self, cx: &mut Context<Self>) {
        self.history.choice.save(&self.path, cx);
        self.restart_history(cx);
        cx.notify();
    }
    pub(super) fn graph_menu(&self, cx: &Context<Self>) -> impl IntoElement {
        let c = &self.history.choice;
        let flags = [
            ("Only the first parent", c.first_parent),
            ("Collapse merged branches", c.collapse),
            ("Mark my commits", c.mine),
        ];
        let count = flags.iter().filter(|(_, on)| *on).count() + usize::from(!c.hidden.is_empty());
        let page = cx.weak_entity();
        Button::new("graph-show")
            .small()
            .label(if count == 0 { "Show".into() } else { format!("Show · {count}") })
            .dropdown_menu(move |mut menu, _, _| {
                for (i, (title, on)) in flags.into_iter().enumerate() {
                    let page = page.clone();
                    menu = menu.item(PopupMenuItem::new(title).checked(on).on_click(move |_, _, cx| {
                        let _ = page.update(cx, |page, cx| {
                            let c = &mut page.history.choice;
                            match i {
                                0 => c.first_parent = !on,
                                1 => c.collapse = !on,
                                _ => c.mine = !on,
                            }
                            page.apply_choice(cx);
                        });
                    }));
                }
                let page = page.clone();
                menu.separator().item(PopupMenuItem::new("Branches…").on_click(move |_, window, cx| {
                    let Some(page) = page.upgrade() else { return };
                    let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter branches…"));
                    let list = cx.new(|cx: &mut Context<BranchList>| {
                        cx.observe(&page, |_, _, cx| cx.notify()).detach();
                        cx.subscribe(&filter, |this, _, event: &InputEvent, cx| {
                            if matches!(event, InputEvent::Change) {
                                this.scroll.scroll_to_item(0, ScrollStrategy::Nearest);
                                cx.notify();
                            }
                        })
                        .detach();
                        BranchList { page, filter, scroll: UniformListScrollHandle::new() }
                    });
                    window.open_dialog(cx, move |dialog, _, _| dialog.title("Branches").child(list.clone()));
                }))
            })
    }

    pub(super) fn read_unpushed(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else { return };
        let seq = self.history.seq;
        let work = cx.background_spawn(async move { repo.unpushed(20_000).ok().flatten() });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |page, cx| {
                if page.history.seq == seq {
                    page.history.unpushed = result;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn push_mark(&self, i: usize, c: &Commit, cx: &App) -> impl IntoElement {
        div().size(px(12.)).flex_none().when(
            self.history.unpushed.as_ref().is_some_and(|u| u.oids.contains(&c.oid)),
            |d| {
                d.child(
                    div()
                        .id(("not-pushed", i))
                        .child(octicon(Octicon::ArrowUp, cx.palette().fg_attention).size(px(12.)))
                        .tooltip(|w, cx| ui::Tooltip::new("Not pushed yet").build(w, cx)),
                )
            },
        )
    }

    pub(super) fn author_mark(&self, c: &Commit, window: &Window, cx: &App) -> impl IntoElement {
        let hub = hub(cx).read(cx);
        let p = cx.palette();
        let mine = self.history.choice.mine
            && (self.history.email.as_ref().is_some_and(|s| s.eq_ignore_ascii_case(&c.email))
                || noreply(&c.email)
                    .is_some_and(|(_, login)| hub.accounts.iter().any(|a| a.login.eq_ignore_ascii_case(login))));
        hstack(4.)
            .flex_none()
            .text_size(px(12.))
            .text_color(color(p.fg_muted))
            .when(window.viewport_size().width >= px(900.), |d| {
                if let Some(account) = hub.main_account()
                    && let Some(url) = avatar_url(&c.email)
                {
                    return d.child(crate::hub::avatar(account.id, &url, 18., cx));
                }
                d.child(
                    div()
                        .size(px(18.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(color(lane_color(letter_color(&c.email), p)))
                        .text_color(color(p.bg_default))
                        .child(c.author.chars().next().unwrap_or('?').to_uppercase().to_string()),
                )
            })
            .when(mine, |d| {
                d.font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(p.fg_default))
                    .child(octicon(Octicon::Person, p.fg_accent).size(px(12.)))
            })
            .child(c.author.clone())
    }
}

fn noreply(email: &str) -> Option<(Option<&str>, &str)> {
    let (user, host) = email.split_once('@')?;
    if !host.eq_ignore_ascii_case("users.noreply.github.com") {
        return None;
    }
    let (id, login) = match user.split_once('+') {
        Some((id, login)) if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) => (Some(id), login),
        Some(_) => return None,
        None => (None, user),
    };
    (!login.is_empty() && login.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
        .then_some((id, login))
}

/// Only for GitHub's private addresses, which hold the account. Any other would tell GitHub someone's address.
fn avatar_url(email: &str) -> Option<String> {
    let (id, login) = noreply(email)?;
    Some(match id {
        Some(id) => format!("https://avatars.githubusercontent.com/u/{id}"),
        None => format!("https://github.com/{login}.png"),
    })
}

fn letter_color(email: &str) -> usize {
    email.bytes().fold(0u32, |hash, b| hash.wrapping_mul(31).wrapping_add(u32::from(b))) as usize
}

struct BranchList {
    page: Entity<LocalPage>,
    filter: Entity<InputState>,
    scroll: UniformListScrollHandle,
}

impl BranchList {
    fn change(&self, change: Visibility, cx: &mut Context<Self>) {
        self.page.update(cx, |page, cx| {
            page.history.choice.change_hidden(page.branches.iter().map(|b| (full_name(b), b.is_head)), change);
            page.apply_choice(cx);
        });
    }
}

impl Render for BranchList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let q = self.filter.read(cx).value().trim().to_lowercase();
        let page = self.page.read(cx);
        let rows: Vec<_> = page
            .branches
            .iter()
            .map(|b| (branch_name(b), full_name(b), b.is_head))
            .filter(|(name, ..)| name.to_lowercase().contains(&q))
            .map(|(name, full, current)| {
                let shown = current || !page.history.choice.hides(&full);
                (name, full, current, shown)
            })
            .collect();
        let list = uniform_list(
            "graph-branches",
            rows.len(),
            cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let (name, full, current, shown) = rows[i].clone();
                        div().h(px(32.)).overflow_hidden().child(
                            Checkbox::new(("graph-branch", i)).label(name).checked(shown).disabled(current).on_change(
                                cx.listener(move |this, _, _, cx| this.change(Visibility::Toggle(full.clone()), cx)),
                            ),
                        )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full();
        vstack(8.)
            .child(Input::new(&self.filter))
            .child(
                hstack(8.)
                    .child(
                        Button::new("show-all")
                            .small()
                            .label("Show all")
                            .on_click(cx.listener(|this, _, _, cx| this.change(Visibility::All, cx))),
                    )
                    .child(
                        Button::new("hide-others")
                            .small()
                            .label("Hide all but the current")
                            .on_click(cx.listener(|this, _, _, cx| this.change(Visibility::Current, cx))),
                    ),
            )
            .child(div().relative().h(px(320.)).child(list).child(Scrollbar::vertical(&self.scroll)))
    }
}

#[cfg(test)]
mod tests {
    use super::{GraphChoice, Visibility, avatar_url, hub, letter_color};
    use gpui_kit::TestAppContext;
    #[gpui_kit::test]
    fn default_is_absent(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        crate::code::testing::install(dir.path(), cx);
        cx.read(|cx| {
            let path = dir.path();
            let choice = GraphChoice { mine: true, ..Default::default() };
            choice.save(path, cx);
            assert_eq!(GraphChoice::load(path, cx), choice);
            GraphChoice::default().save(path, cx);
            assert!(hub(cx).read(cx).store.setting::<GraphChoice>(&GraphChoice::key(path)).unwrap().is_none());
        });
    }
    #[test]
    fn search_reaches_merged_commits_and_sha_reaches_hidden_branches() {
        let c = GraphChoice { hidden: vec!["topic".into()], first_parent: true, collapse: true, mine: false };
        let open = std::collections::HashSet::from(["merge".to_owned()]);
        let all = c.options(None, &open, 100, 100);
        assert!(all.first_parent);
        assert_eq!(all.collapse.as_ref(), Some(&open));
        assert_eq!(all.skip, 100);
        for q in ["message", "abcdef"] {
            let filtered = c.options(Some(q.into()), &open, 0, 100);
            assert!(!filtered.first_parent && filtered.collapse.is_none());
            assert_eq!(filtered.hidden, c.hidden);
        }
        assert!(c.options(Some("abcdef0".into()), &open, 0, 100).hidden.is_empty());
    }

    #[test]
    fn clean_hidden() {
        let mut c = GraphChoice { hidden: vec!["gone".into(), "main".into()], ..Default::default() };
        let (next, far) = ("refs/heads/origin/next".to_owned(), "refs/remotes/origin/next".to_owned());
        let branches = || [("refs/heads/main".into(), true), (next.clone(), false), (far.clone(), false)].into_iter();
        c.change_hidden(branches(), Visibility::Toggle(next.clone()));
        assert_eq!(c.hidden, std::slice::from_ref(&next));
        // Kept by an earlier version.
        c.hidden = vec!["origin/next".into()];
        c.change_hidden(branches(), Visibility::Toggle(next.clone()));
        assert_eq!(c.hidden, std::slice::from_ref(&far));
    }
    #[test]
    fn avatars() {
        assert_eq!(
            avatar_url("123+me@users.noreply.github.com").as_deref(),
            Some("https://avatars.githubusercontent.com/u/123")
        );
        assert_eq!(avatar_url("me@users.noreply.github.com").as_deref(), Some("https://github.com/me.png"));
        for email in [
            "me@example.com",
            "me@github.com",
            "bad+me@users.noreply.github.com",
            "me@users.noreply.github.com.invalid",
        ] {
            assert_eq!(avatar_url(email), None);
        }
    }
    #[test]
    fn stable_color() {
        assert_eq!(letter_color("abc"), 96354);
    }
}
