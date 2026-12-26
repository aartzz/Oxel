//! Who pushed what when, and the commits that force pushes left behind.

use std::{collections::BTreeSet, ops::Range, rc::Rc};

use github::{activity::Push, models::Repository};
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{
    Action, Priority, Want,
    activity::{self as wants, ActivityFilter, FIRST, KINDS, PERIODS},
    branches::{BranchChange, clean_name},
    code,
};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, DropdownMenu, Input, InputEvent, InputState, Octicon, Palette,
    PopupMenuItem, Scrollbar, WindowExt, color, octicon, time,
};

use super::{FRESH, Refresh, page_heading, short_sha, state_box};
use crate::{
    Page, Route,
    bits::{EMPTY_LIST, has_profile, hstack, leads_to, list_box, page_column, page_row, strong, vstack},
    cards::{self, Subject},
    hub, picture,
};

const ROW: f32 = 64.;

fn real_sha(sha: &str) -> Option<&str> {
    (!sha.is_empty() && !sha.bytes().all(|b| b == b'0')).then_some(sha)
}

fn kind_words(kind: &str) -> &'static str {
    match kind {
        "force_push" => "Force pushed",
        "push" => "Pushed",
        "pr_merge" => "Merged a pull request",
        "merge_queue_merge" => "Merged from the queue",
        "branch_creation" => "Created the branch",
        "branch_deletion" => "Deleted the branch",
        _ => "Updated",
    }
}

fn kind_icon(kind: &str, p: &Palette) -> (Octicon, u32) {
    match kind {
        "push" => (Octicon::GitCommit, p.fg_muted),
        "pr_merge" => (Octicon::GitMerge, p.fg_done),
        "merge_queue_merge" => (Octicon::GitMergeQueue, p.fg_done),
        "force_push" => (Octicon::Alert, p.fg_attention),
        "branch_creation" => (Octicon::GitBranch, p.fg_success),
        "branch_deletion" => (Octicon::Trash, p.fg_danger),
        _ => (Octicon::GitCommit, p.fg_muted),
    }
}

fn compare_range(push: &Push) -> Option<String> {
    let comparable = matches!(push.activity_type.as_str(), "push" | "force_push" | "pr_merge" | "merge_queue_merge");
    comparable.then(|| real_sha(&push.before).zip(real_sha(&push.after))).flatten().map(|(a, b)| format!("{a}...{b}"))
}

fn free_branch_name(branch: &str, seen: &BTreeSet<String>) -> String {
    let stem = clean_name(&format!("restored-{branch}")).unwrap_or_else(|| "restored".into());
    if !seen.contains(&stem) {
        return stem;
    }
    (2..).map(|n| format!("{stem}-{n}")).find(|name| !seen.contains(name)).unwrap_or(stem)
}

struct RestoreForm {
    account: u64,
    repo: String,
    base: String,
    sha: String,
    name: Entity<InputState>,
}

impl RestoreForm {
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = clean_name(&self.name.read(cx).value()) else { return };
        let change = BranchChange::Create { name, sha: self.sha.clone() };
        let action = Action::Branch { repo: self.repo.clone(), base: self.base.clone(), change };
        let done = hub(cx).read(cx).engine.act(self.account, action);
        window.close_dialog(cx);
        if done.is_ok() {
            // There it can be seen, and taken back.
            let (account, route) = (self.account, Route::Branches(self.repo.clone()));
            hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, false, cx));
        }
    }
}

impl Render for RestoreForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let typed = self.name.read(cx).value().to_string();
        let cleaned = clean_name(&typed);
        let note = |text: String, hex| div().text_size(px(12.)).text_color(color(hex)).child(text);
        let feedback = match &cleaned {
            None if !typed.trim().is_empty() => Some(note("Git doesn't allow this name.".into(), p.fg_danger)),
            Some(name) if *name != typed => Some(note(format!("It will be called {name}."), p.fg_muted)),
            _ => None,
        };
        vstack(16.)
            .py(px(8.))
            .child(note(format!("Creates a new branch at {}.", short_sha(&self.sha)), p.fg_muted))
            .child(
                vstack(6.)
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Name"))
                    .child(Input::new(&self.name).aria_label("Name"))
                    .children(feedback),
            )
            .child(
                hstack(8.)
                    .justify_end()
                    .child(Button::new("cancel").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
                    .child(
                        Button::new("restore-branch")
                            .primary()
                            .label("Restore branch")
                            .disabled(cleaned.is_none())
                            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                    ),
            )
    }
}

pub struct ActivityPage {
    account: u64,
    repo: String,
    filter: ActivityFilter,
    whole: bool,
    entries: Vec<Push>,
    /// The first answer was full, so there may be older entries.
    more: bool,
    branches: BTreeSet<String>,
    people: BTreeSet<String>,
    default_branch: String,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
}

impl ActivityPage {
    pub fn new(account: u64, repo: String, filter: ActivityFilter, cx: &mut Context<Self>) -> Self {
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| match change {
            Change::Page(account, key)
                if *account == this.account
                    && (*key == this.want().key() || *key == code::repository(&this.repo).key()) =>
            {
                this.reload(cx);
            }
            Change::Image(_) => cx.notify(),
            _ => {}
        })
        .detach();
        let mut this = Self {
            account,
            repo,
            filter,
            whole: false,
            entries: vec![],
            more: false,
            branches: BTreeSet::new(),
            people: BTreeSet::new(),
            default_branch: String::new(),
            scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
        };
        this.reload(cx);
        this.ask(FRESH, cx);
        this
    }

    fn want(&self) -> Want {
        wants::activity(&self.repo, &self.filter, self.whole)
    }

    fn place(&self) -> Route {
        Route::Activity { repo: self.repo.clone(), filter: self.filter.clone() }
    }

    fn ask(&self, max_age: u64, cx: &App) {
        let engine = &hub(cx).read(cx).engine;
        engine.want(self.account, self.want(), Priority::Now, max_age);
        engine.want(self.account, code::repository(&self.repo), Priority::Now, FRESH);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let hub = hub(cx).read(cx);
        if let Some(info) = hub.saved::<Repository>(self.account, &code::repository(&self.repo))
            && !info.default_branch.is_empty()
        {
            self.default_branch = info.default_branch.clone();
        }
        let key = self.want().key();
        match hub.store.list::<Push>(self.account, &key).ok().flatten() {
            Some(entries) => self.entries = entries,
            // The first ones stay while the rest is on its way.
            None if self.whole => {}
            None => self.entries.clear(),
        }
        self.more = !self.whole && self.entries.len() == FIRST;
        for push in &self.entries {
            let branch = push.branch();
            if !branch.is_empty() {
                self.branches.insert(branch.to_string());
            }
            if let Some(actor) = &push.actor
                && !actor.login.is_empty()
            {
                self.people.insert(actor.login.clone());
            }
        }
        if !self.filter.branch.is_empty() {
            self.branches.insert(self.filter.branch.clone());
        }
        if !self.filter.actor.is_empty() {
            self.people.insert(self.filter.actor.clone());
        }
        cx.notify();
    }

    fn choose(&mut self, filter: ActivityFilter, cx: &mut Context<Self>) {
        if filter != self.filter {
            self.filter = filter;
            self.whole = false;
            self.reload(cx);
            self.ask(FRESH, cx);
        }
    }

    fn open_restore(&self, branch: String, sha: String, window: &mut Window, cx: &mut Context<Self>) {
        let suggested = free_branch_name(&branch, &self.branches);
        let (account, repo, base) = (self.account, self.repo.clone(), self.default_branch.clone());
        let form = cx.new(|cx| {
            let name = cx.new(|cx| InputState::new(window, cx).default_value(suggested).placeholder("restored-branch"));
            cx.subscribe_in(&name, window, |this: &mut RestoreForm, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                _ => {}
            })
            .detach();
            RestoreForm { account, repo, base, sha, name }
        });
        let name = form.read(cx).name.clone();
        window.open_dialog(cx, move |dialog, _, _| dialog.title("Restore as a branch").w(px(460.)).child(form.clone()));
        // The dialog takes the focus first.
        window.defer(cx, move |window, cx| name.focus_handle(cx).focus(window, cx));
    }

    fn filter_bar(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let (view, chosen) = (cx.weak_entity(), self.filter.branch.clone());
        let branches: Vec<String> = self.branches.iter().cloned().collect();
        let says = if chosen.is_empty() { "All branches".into() } else { chosen.clone() };
        let branch = Button::new("activity-branch").small().icon(Octicon::GitBranch).label(says).dropdown_caret(true);
        let branch = branch.dropdown_menu(move |menu, _, _| {
            let item = |name: String, value: String| {
                let view = view.clone();
                PopupMenuItem::new(name).checked(value == chosen).on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.choose(ActivityFilter { branch: value.clone(), ..this.filter.clone() }, cx);
                    });
                })
            };
            let menu = menu.item(item("All branches".into(), String::new())).separator();
            branches.iter().fold(menu, |menu, name| menu.item(item(name.clone(), name.clone())))
        });

        let (view, chosen) = (cx.weak_entity(), self.filter.actor.clone());
        let people: Vec<String> = self.people.iter().cloned().collect();
        let says = if chosen.is_empty() { "All people".into() } else { chosen.clone() };
        let person = Button::new("activity-actor").small().icon(Octicon::Person).label(says).dropdown_caret(true);
        let person = person.dropdown_menu(move |menu, _, _| {
            let item = |name: String, value: String| {
                let view = view.clone();
                PopupMenuItem::new(name).checked(value == chosen).on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.choose(ActivityFilter { actor: value.clone(), ..this.filter.clone() }, cx);
                    });
                })
            };
            let menu = menu.item(item("All people".into(), String::new())).separator();
            people.iter().fold(menu, |menu, login| menu.item(item(login.clone(), login.clone())))
        });

        let (view, chosen) = (cx.weak_entity(), self.filter.kind.clone());
        let says = KINDS.iter().find(|(k, _)| *k == chosen.as_str()).map_or("All activity", |(_, name)| *name);
        let kind = Button::new("activity-kind").small().icon(Octicon::Pulse).label(says).dropdown_caret(true);
        let kind = kind.dropdown_menu(move |menu, _, _| {
            let item = |name: &'static str, value: &'static str| {
                let view = view.clone();
                PopupMenuItem::new(name).checked(value == chosen.as_str()).on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.choose(ActivityFilter { kind: value.into(), ..this.filter.clone() }, cx);
                    });
                })
            };
            let menu = menu.item(item("All activity", "")).separator();
            KINDS.iter().fold(menu, |menu, (value, name)| menu.item(item(name, value)))
        });

        let (view, chosen) = (cx.weak_entity(), self.filter.period.clone());
        let says = PERIODS.iter().find(|(k, _)| *k == chosen.as_str()).map_or("All time", |(_, name)| *name);
        let when = Button::new("activity-period").small().icon(Octicon::Calendar).label(says).dropdown_caret(true);
        let when = when.dropdown_menu(move |menu, _, _| {
            let item = |name: &'static str, value: &'static str| {
                let view = view.clone();
                PopupMenuItem::new(name).checked(value == chosen.as_str()).on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.choose(ActivityFilter { period: value.into(), ..this.filter.clone() }, cx);
                    });
                })
            };
            let menu = menu.item(item("All time", "")).separator();
            PERIODS.iter().fold(menu, |menu, (value, name)| menu.item(item(name, value)))
        });

        let filtered = self.filter != ActivityFilter::default();
        let clear = Button::new("activity-filter-clear").small().ghost().icon(Octicon::X).label("Clear");
        let bar = hstack(8.).flex_wrap().child(branch).child(person).child(kind).child(when).when(filtered, |d| {
            d.child(clear.on_click(cx.listener(|this, _, _, cx| this.choose(ActivityFilter::default(), cx))))
        });
        page_row(window, bar).flex_none().pb(px(8.))
    }

    fn row(&self, i: usize, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let Some(push) = self.entries.get(i) else {
            let loading = hub(cx).read(cx).engine.page_state(self.account, &self.want().key()).loading;
            let button = Button::new("more-activity").label("Show everything").loading(loading);
            let button = button.on_click(cx.listener(|this, _, _, cx| {
                this.whole = true;
                this.reload(cx);
                this.ask(FRESH, cx);
                cx.notify();
            }));
            let line = hstack(0.).w_full().h(px(ROW)).justify_center().border_t_1().border_color(color(p.border_muted));
            return line.child(button).into_any_element();
        };

        let avatar = push.actor.as_ref().map_or("", |u| u.avatar_url.as_str());
        let login = push.actor.as_ref().map_or("", |u| u.login.as_str());
        let (icon, tint) = kind_icon(&push.activity_type, p);
        let branch = push.branch();
        let code_font = cx.look().code_font.clone();

        let branch_badge = (!branch.is_empty()).then(|| {
            div()
                .flex_initial()
                .min_w_0()
                .truncate()
                .px(px(6.))
                .py(px(1.))
                .rounded(px(4.))
                .bg(color(p.bg_neutral_muted))
                .font_family(code_font.clone())
                .text_size(px(12.))
                .text_color(color(p.fg_default))
                .child(branch.to_string())
        });

        let sha_link = |id: (&'static str, usize), sha: &str| {
            let short = short_sha(sha).to_string();
            let route = Route::Commit { repo: self.repo.clone(), sha: sha.into() };
            let el = div()
                .id(id)
                .aria_label(format!("Commit {short}"))
                .flex_none()
                .font_family(code_font.clone())
                .text_color(color(p.fg_muted))
                .hover(|s| s.text_color(color(p.fg_link)).underline())
                .child(short);
            cards::pointed(
                leads_to(el, self.account, route),
                self.account,
                Subject::Commit { repo: self.repo.clone(), rev: sha.into() },
            )
        };

        let commits = match (real_sha(&push.before), real_sha(&push.after)) {
            (Some(before), Some(after)) => Some(
                hstack(4.)
                    .flex_none()
                    .child(sha_link(("push-before", i), before))
                    .child("→")
                    .child(sha_link(("push-after", i), after)),
            ),
            (Some(before), None) => Some(hstack(4.).flex_none().child(sha_link(("push-before", i), before))),
            (None, Some(after)) => Some(hstack(4.).flex_none().child(sha_link(("push-after", i), after))),
            (None, None) => None,
        };

        let when = time::ago(&push.timestamp, now);
        let meta = hstack(6.)
            .min_w_0()
            .text_size(px(12.))
            .text_color(color(p.fg_muted))
            .when(!login.is_empty(), |d| {
                let who = div().min_w_0().truncate().child(login.to_string());
                d.child(if has_profile(login) {
                    cards::pointed(who, self.account, Subject::Person { login: login.into() })
                } else {
                    who
                })
            })
            .when(!when.is_empty(), |d| d.child(div().flex_none().child(when)))
            .children(commits);

        let compare = compare_range(push).map(|range| {
            let account = self.account;
            let route = Route::Compare { repo: self.repo.clone(), range };
            Button::new(("compare-push", i)).small().label("Compare").on_click(move |e, _, cx| {
                let (route, background) = (route.clone(), e.modifiers().secondary(cx));
                hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, background, cx));
            })
        });

        let restore = push.lost().map(|lost| {
            let (branch, sha) = (branch.to_string(), lost.to_string());
            Button::new(("restore-push", i)).small().label("Restore as a branch").on_click(
                cx.listener(move |this, _, window, cx| this.open_restore(branch.clone(), sha.clone(), window, cx)),
            )
        });

        hstack(12.)
            .w_full()
            .h(px(ROW))
            .px(px(16.))
            .when(i > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
            .child(picture(self.account, avatar, 32., 16., cx))
            .child(div().flex_none().child(octicon(icon, tint)))
            .child(
                vstack(2.)
                    .flex_1()
                    .min_w_0()
                    .child(hstack(8.).min_w_0().child(strong(kind_words(&push.activity_type))).children(branch_badge))
                    .child(meta),
            )
            .when(compare.is_some() || restore.is_some(), |d| {
                d.child(hstack(8.).flex_none().children(compare).children(restore))
            })
            .into_any_element()
    }
}

impl Focusable for ActivityPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for ActivityPage {
    fn title(&self, _: &App) -> SharedString {
        self.place().title().into()
    }

    fn heading(&self, _: &App) -> SharedString {
        format!("{} · Activity", self.repo.replace('/', " / ")).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (self.place().icon(), cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(self.place())
    }
}

impl Render for ActivityPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let state = hub(cx).read(cx).engine.page_state(self.account, &self.want().key());
        let list = if self.entries.is_empty() {
            let filtered = self.filter != ActivityFilter::default();
            let empty = if filtered { "No activity matches these filters." } else { "Nothing happened here yet." };
            let view = cx.weak_entity();
            let retry = move |cx: &mut App| {
                let _ = view.update(cx, |this, cx| {
                    this.ask(0, cx);
                    cx.notify();
                });
            };
            list_box(EMPTY_LIST, p).flex().child(state_box(self.account, &state, empty, Rc::new(retry), cx))
        } else {
            let show_more = self.more || (self.whole && state.loading);
            let lines = self.entries.len() + usize::from(show_more);
            let now = time::now();
            let rows = uniform_list(
                "activity",
                lines,
                cx.processor(move |this, range: Range<usize>, _, cx| range.map(|i| this.row(i, now, cx)).collect()),
            );
            list_box(ROW * lines as f32, p)
                .relative()
                .child(rows.track_scroll(&self.scroll).size_full())
                .child(Scrollbar::vertical(&self.scroll))
        };
        div()
            .id("activity-page")
            .key_context("Code")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.ask(0, cx);
                cx.notify();
            }))
            .child(page_heading("Activity", "Who pushed what when", window, cx))
            .child(self.filter_bar(window, cx))
            .child(page_column(window).flex_1().min_h_0().pb(px(24.)).flex().flex_col().child(list))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::{super::testing, *};

    const ZERO: &str = "0000000000000000000000000000000000000000";
    const BEFORE: &str = "1111111111111111111111111111111111111111";
    const AFTER: &str = "2222222222222222222222222222222222222222";

    #[test]
    fn words_for_each_kind() {
        let expected = [
            ("force_push", "Force pushed"),
            ("push", "Pushed"),
            ("pr_merge", "Merged a pull request"),
            ("merge_queue_merge", "Merged from the queue"),
            ("branch_creation", "Created the branch"),
            ("branch_deletion", "Deleted the branch"),
        ];
        for (kind, words) in expected {
            assert_eq!(kind_words(kind), words, "{kind}");
        }
    }

    #[test]
    fn which_rows_offer_restore() {
        let push = |kind: &str, before: &str, after: &str| Push {
            activity_type: kind.into(),
            before: before.into(),
            after: after.into(),
            ..Default::default()
        };
        assert_eq!(push("force_push", BEFORE, AFTER).lost(), Some(BEFORE));
        assert_eq!(push("branch_deletion", BEFORE, ZERO).lost(), Some(BEFORE));
        assert_eq!(push("force_push", ZERO, AFTER).lost(), None);
        assert_eq!(push("branch_deletion", "", ZERO).lost(), None);
        for kind in ["push", "pr_merge", "merge_queue_merge", "branch_creation"] {
            assert_eq!(push(kind, BEFORE, AFTER).lost(), None, "{kind}");
        }
    }

    #[gpui_kit::test]
    fn a_full_page_offers_everything(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        testing::install(dir.path(), cx);
        let save = |key: String, count: usize, next: Option<&str>, cx: &mut TestAppContext| {
            let list: Vec<_> = (0..count)
                .map(|i| serde_json::json!({ "id": i, "ref": "refs/heads/main", "activity_type": "push" }))
                .collect();
            let body = serde_json::to_string(&list).unwrap();
            cx.update(|cx| hub(cx).read(cx).store.save_page(1, &key, &body, None, next).unwrap());
        };
        let all = ActivityFilter::default();
        let base_key = wants::activity("acme/rocket", &all, false).key();
        save(base_key, FIRST, Some("next"), cx);
        let filtered = ActivityFilter { branch: "main".into(), ..Default::default() };
        save(wants::activity("acme/rocket", &filtered, false).key(), 2, None, cx);

        let full = cx.add_window(|_, cx| ActivityPage::new(1, "acme/rocket".into(), all, cx));
        full.update(cx, |page, _, cx| {
            assert_eq!((page.entries.len(), page.more), (FIRST, true));
            page.whole = true;
            page.reload(cx);
            assert_eq!((page.entries.len(), page.more), (FIRST, false));
        })
        .unwrap();

        let whole = wants::activity("acme/rocket", &ActivityFilter::default(), true).key();
        save(whole, FIRST + 3, None, cx);
        full.update(cx, |page, _, cx| {
            page.reload(cx);
            assert_eq!((page.entries.len(), page.more), (FIRST + 3, false));
        })
        .unwrap();

        let short = cx.add_window(|_, cx| ActivityPage::new(1, "acme/rocket".into(), filtered, cx));
        short.update(cx, |page, _, _| assert_eq!((page.entries.len(), page.more), (2, false))).unwrap();
    }
}
