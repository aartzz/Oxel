//! One box per repository, most recently used first.
use super::{create, menu, permission, secrets::Secrets};
use crate::{
    Page, Route,
    bits::{heading, hstack, leads_to, page_column, vstack},
    code::state_box,
    hub, pace,
};
use github::codespaces::{Codespace, region};
use gpui_kit::{prelude::*, *};
use std::{rc::Rc, time::Duration};
use store::Change;
use sync::{
    Health, Priority,
    codespace_work::{Asked, asked},
    codespaces,
};
use ui::{ActiveLook, Button, Octicon, color, time};

pub struct CodespacesPage {
    account: u64,
    groups: Vec<(String, Vec<Codespace>)>,
    /// Asked for, and nobody knows whether they were made.
    asked: Vec<Asked>,
    secrets: Option<Entity<Secrets>>,
    focus: FocusHandle,
    tick: Option<Task<()>>,
}

fn grouped(mut spaces: Vec<Codespace>) -> Vec<(String, Vec<Codespace>)> {
    spaces.sort_by(|a, b| b.last_used_at.cmp(&a.last_used_at));
    let mut groups: Vec<(String, Vec<Codespace>)> = vec![];
    for space in spaces {
        let repo = &space.repository.full_name;
        if let Some((_, rows)) = groups.iter_mut().find(|(name, _)| name == repo) {
            rows.push(space);
        } else {
            groups.push((repo.clone(), vec![space]));
        }
    }
    groups
}

fn work_words(work: &[String]) -> String {
    if work.is_empty() { "No unsaved work".into() } else { format!("Has {}", work.join(" and ")) }
}

fn denied(account: u64, cx: &App) -> bool {
    let engine = &hub(cx).read(cx).engine;
    match engine.has_scope(account, codespaces::SCOPE) {
        Some(has) => !has,
        None => engine.page_state(account, &codespaces::list().key()).needs_scope,
    }
}

fn ask(account: u64, age: u64, cx: &App) {
    if !denied(account, cx) {
        hub(cx).read(cx).engine.want(account, codespaces::list(), Priority::Now, age);
    }
}

impl CodespacesPage {
    pub fn new(account: u64, cx: &mut Context<Self>) -> Self {
        cx.subscribe(&hub(cx).clone(), |this: &mut Self, _, change: &Change, cx| match change {
            Change::Page(id, key) if *id == this.account && *key == codespaces::list().key() => this.reload(cx),
            Change::Accounts => {
                this.reload(cx);
                ask(this.account, 0, cx);
            }
            _ => {}
        })
        .detach();
        cx.subscribe(&hub(cx).clone(), |this: &mut Self, _, _: &pace::FrontChanged, cx| this.keep_fresh(cx)).detach();
        let mut this =
            Self { account, groups: vec![], asked: vec![], secrets: None, focus: cx.focus_handle(), tick: None };
        this.reload(cx);
        ask(account, 15, cx);
        this
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let store = hub(cx).read(cx).store.clone();
        self.groups = grouped(codespaces::saved(&store, self.account).unwrap_or_default());
        self.asked = asked(&store, self.account);
        if self.secrets.is_none() && !denied(self.account, cx) {
            let account = self.account;
            self.secrets = Some(cx.new(|cx| Secrets::new(account, cx)));
        }
        self.keep_fresh(cx);
        cx.notify();
    }

    fn keep_fresh(&mut self, cx: &mut Context<Self>) {
        if !pace::is_front(cx)
            || denied(self.account, cx)
            || !self.groups.iter().any(|(_, rows)| rows.iter().any(|c| c.state.is_moving()))
        {
            self.tick = None;
        } else if self.tick.is_none() {
            self.tick = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(5)).await;
                let _ = this.update(cx, |this, cx| {
                    this.tick = None;
                    if pace::is_front(cx) {
                        ask(this.account, 0, cx);
                    }
                    this.keep_fresh(cx);
                });
            }));
        }
    }

    fn group(&self, repo: &str, rows: &[Codespace], cx: &App) -> Div {
        let p = cx.palette();
        let link = leads_to(div().id(SharedString::from(repo.to_owned())), self.account, Route::Repo(repo.into()))
            .text_color(color(p.fg_link))
            .font_weight(FontWeight::SEMIBOLD)
            .hover(|s| s.underline())
            .child(repo.to_owned());
        let (account, name) = (self.account, repo.to_string());
        let new = Button::new(SharedString::from(format!("new-in-{repo}"))).label("New codespace").small();
        let new = new.on_click(move |_, window, cx| {
            create::new_codespace(account, name.clone(), None, String::new(), window, cx);
        });
        vstack(0.)
            .flex_shrink_0()
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .overflow_hidden()
            .child(
                hstack(8.)
                    .px(px(16.))
                    .py(px(8.))
                    .bg(color(p.bg_muted))
                    .border_b_1()
                    .border_color(color(p.border_default))
                    .child(div().flex_1().min_w_0().flex().child(link))
                    .child(new),
            )
            .child(vstack(0.).mb(px(-1.)).children(rows.iter().map(|c| self.row(c, cx))))
    }

    fn row(&self, c: &Codespace, cx: &App) -> Div {
        let p = cx.palette();
        let tint = if c.state.is_running() {
            p.fg_success
        } else if c.state.is_moving() {
            p.fg_attention
        } else {
            p.fg_muted
        };
        let title = hstack(8.)
            .flex_wrap()
            .child(div().size(px(8.)).rounded_full().bg(color(tint)))
            .child(
                div()
                    .max_w_full()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(16.))
                    .child(c.title().to_owned()),
            )
            .children(
                c.git_status
                    .branch
                    .clone()
                    .map(|branch| div().max_w_full().truncate().text_color(color(p.fg_muted)).child(branch)),
            );
        let work = c.unsaved();
        let mut details = hstack(12.)
            .flex_wrap()
            .children(c.machine.as_ref().map(|m| m.words()))
            .child(region(&c.location).to_owned())
            .child(c.state.words());
        let last = time::ago(&c.last_used_at, time::now());
        if !last.is_empty() {
            details = details.child(format!("Last used {last}"));
        }
        if c.state.is_running()
            && let Some(minutes) = c.idle_timeout_minutes.filter(|n| *n > 0)
        {
            let unit = if minutes == 1 { "minute" } else { "minutes" };
            details = details.child(format!("Stops after {minutes} {unit} without use"));
        }
        let info = vstack(6.).flex_1().min_w_0().child(title).child(
            vstack(4.)
                .text_size(px(12.))
                .text_color(color(p.fg_muted))
                .child(div().when(!work.is_empty(), |d| d.text_color(color(p.fg_attention))).child(work_words(&work)))
                .child(details),
        );
        hstack(12.)
            .p(px(16.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(info)
            .child(hstack(8.).flex_none().children(menu::buttons(self.account, c)))
    }
}

impl Focusable for CodespacesPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl Page for CodespacesPage {
    fn title(&self, _: &App) -> SharedString {
        "Codespaces".into()
    }
    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Codespaces, cx.palette().fg_muted)
    }
}
impl Render for CodespacesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let account = self.account;
        let root = page_column(window)
            .track_focus(&self.focus)
            .h_full()
            .flex()
            .flex_col()
            .py(px(24.))
            .gap(px(16.))
            .child(heading("Your codespaces"));
        if denied(account, cx) {
            return root.child(permission(account, cx));
        }
        let engine = &hub(cx).read(cx).engine;
        let state = engine.page_state(account, &codespaces::list().key());
        let unclear = self.asked.iter().map(|one| create::unclear(account, one, cx));
        let root = root.children(unclear.collect::<Vec<_>>());
        if self.groups.is_empty() {
            let words = "You have no codespaces. The \"Code\" menu of a repository or a pull request makes one.";
            let nothing = state_box(account, &state, words, Rc::new(move |cx| ask(account, 0, cx)), cx);
            return root.child(nothing).children(self.secrets.clone());
        }
        let mut rows = vstack(16.).id("codespaces").flex_1().min_h_0().overflow_y_scroll();
        if engine.status(account).health == Health::Offline {
            rows = rows.child("You're offline. Showing what's saved.");
        } else if let Some(error) = state.error {
            rows = rows.child(error);
        }
        root.child(
            rows.children(self.groups.iter().map(|(repo, spaces)| self.group(repo, spaces, cx)))
                .children(self.secrets.clone()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Codespace, grouped, work_words};
    use github::codespaces::Repo;

    #[test]
    fn most_recent_use_orders_both_groups_and_rows() {
        let space = |repo: &str, date: &str| Codespace {
            repository: Repo { full_name: repo.into(), ..Default::default() },
            last_used_at: date.into(),
            ..Default::default()
        };
        let groups = grouped(vec![space("a", "2026-01-01"), space("b", "2026-01-02"), space("a", "2026-01-03")]);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].0, "a");
        assert_eq!(groups[0].1.len(), 2);
        assert_eq!(groups[0].1[0].last_used_at, "2026-01-03");
    }

    #[test]
    fn changes_read_as_one_sentence() {
        let mut space = Codespace::default();
        assert_eq!(work_words(&space.unsaved()), "No unsaved work");
        space.git_status.has_uncommitted_changes = true;
        space.git_status.ahead = 2;
        assert_eq!(work_words(&space.unsaved()), "Has changes that aren't committed and 2 commits that aren't pushed");
    }
}
