use crate::{
    Page, Route,
    bits::{heading, hstack, leads_to, page_column, subheading, tag, vstack},
    find, hub,
    pace::{self, Pace},
    page::Question,
    refused,
};
use github::merge_queue::{Entry, Queue};
use gpui_kit::{prelude::*, *};
use store::{Change, OutboxEntry, OutboxState};
use sync::{Action, Edit, Health, Priority, Want, merge_queue::queue};
use ui::{ActiveLook, Button, Octicon, Scrollbar, color, octicon, time};

fn state(s: &str) -> &str {
    match s {
        "QUEUED" => "Queued",
        "AWAITING_CHECKS" => "Checks running",
        "MERGEABLE" => "Ready to merge",
        "UNMERGEABLE" => "Can't be merged",
        "LOCKED" => "Locked",
        other => other,
    }
}
fn estimate(seconds: u64) -> String {
    match seconds.div_ceil(60) {
        0 => "less than a minute".into(),
        1 => "about a minute".into(),
        n => format!("about {n} minutes"),
    }
}
pub struct MergeQueuePage {
    account: u64,
    repo: String,
    branch: String,
    want: Want,
    key: String,
    saved: Option<Result<Option<Queue>, &'static str>>,
    refused: Vec<(OutboxEntry, String)>,
    focus: FocusHandle,
    find: find::Find,
    hits: Vec<usize>,
    list: ListState,
}
impl MergeQueuePage {
    pub fn new(account: u64, repo: String, branch: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| match change {
            Change::Page(a, key) if *a == this.account && *key == this.key => this.reload(cx),
            Change::Outbox(a) if *a == this.account => this.reload(cx),
            Change::Status(..) => cx.notify(),
            _ => {}
        })
        .detach();
        let want = queue(&repo, &branch);
        let mut this = Self {
            account,
            repo,
            branch,
            key: want.key(),
            want,
            saved: None,
            refused: vec![],
            focus: cx.focus_handle(),
            find: find::Find::new("Find in merge queue", window, cx),
            hits: vec![],
            list: ListState::new(0, ListAlignment::Top, px(600.)),
        };
        this.reload(cx);
        this.ask(15, cx);
        pace::keep_looking(|_, _| Pace::Queue, |this, cx| this.ask(0, cx), cx);
        this
    }
    fn ask(&self, age: u64, cx: &App) {
        hub(cx).read(cx).engine.want(self.account, self.want.clone(), Priority::Now, age);
    }
    fn rows(&self) -> &[Entry] {
        match &self.saved {
            Some(Ok(Some(q))) => &q.rows,
            _ => &[],
        }
    }
    fn reload(&mut self, cx: &mut Context<Self>) {
        let store = hub(cx).read(cx).store.clone();
        self.saved = match store.page_as(self.account, &self.key) {
            Ok(doc) => doc.as_ref().map(Queue::read),
            Err(_) => Some(Err("Couldn't read the saved merge queue.")),
        };
        self.refused = store
            .outbox(Some(self.account))
            .unwrap_or_default()
            .into_iter()
            .filter(|e| e.state == OutboxState::Failed)
            .filter_map(|e| {
                let Action::Edit { repo, number, edit: Edit::Queue { branch, .. } } =
                    serde_json::from_str(&e.action).ok()?
                else {
                    return None;
                };
                (repo == self.repo && branch == self.branch).then(|| (e, format!("Merge queue · #{number}")))
            })
            .collect();
        self.list.splice(0..self.list.item_count(), self.rows().len());
        find::refresh(self, cx);
        cx.notify();
    }
    fn button(&self, r: &Entry, jump: bool) -> Button {
        let label = if jump { "Jump to the front" } else { "Leave the queue" };
        let action = Action::edit(
            self.repo.clone(),
            r.number,
            Edit::Queue { pull: r.id.clone(), queued: jump, sha: r.sha.clone(), branch: self.branch.clone(), jump },
        );
        let account = self.account;
        let title = format!("Move #{} to the front?", r.number);
        Button::new((label, r.number))
            .small()
            .label(label)
            .accessibility_label(format!("{label} · #{}", r.number))
            .on_click(move |_, window, cx| {
                let action = action.clone();
                let send = move |_: &mut Window, cx: &mut App| {
                    let _ = hub(cx).read(cx).engine.act(account, action.clone());
                };
                if jump {
                    Question {
                        title: title.clone(),
                        about: "Checks start again for every pull request this one passes.".into(),
                        danger: false,
                    }
                    .ask(label, window, cx, send)
                } else {
                    send(window, cx)
                }
            })
    }
    fn row(&self, i: usize, cx: &App) -> AnyElement {
        let Some(Ok(Some(q))) = &self.saved else { return div().into_any_element() };
        let Some(r) = q.rows.get(i) else { return div().into_any_element() };
        let p = cx.palette();
        let title = format!("{} #{}", r.title, r.number);
        let link = leads_to(
            subheading(title.clone()).id(("pull", r.number)).aria_label(title).text_color(color(p.fg_accent)),
            self.account,
            Route::pull(&self.repo, r.number),
        );
        let checks = match r.checks.as_str() {
            "SUCCESS" => Some((Octicon::CheckCircleFill, p.fg_success)),
            "FAILURE" | "ERROR" => Some((Octicon::Alert, p.fg_danger)),
            "PENDING" | "EXPECTED" => Some((Octicon::Clock, p.fg_attention)),
            _ => None,
        };
        let meta = hstack(8.)
            .flex_wrap()
            .text_size(px(12.))
            .text_color(color(p.fg_muted))
            .when(!r.author.is_empty(), |d| d.child(format!("By {}", r.author)))
            .when(!r.by.is_empty(), |d| d.child(format!("Queued by {}", r.by)))
            .when(!r.at.is_empty(), |d| d.child(time::timestamp(&r.at, time::now())))
            .when(r.jump, |d| d.child(tag("Jump", p.fg_muted, p.border_muted)))
            .when(r.solo, |d| d.child(tag("Solo", p.fg_muted, p.border_muted)));
        let write = q.write && !r.id.is_empty();
        let active = self.find.open && self.hits.get(self.find.current) == Some(&i);
        hstack(12.)
            .w_full()
            .p(px(16.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .when(active, |d| d.bg(color(p.bg_accent_muted)))
            .children(r.position.map(|n| subheading(n.to_string())))
            .child(vstack(4.).flex_1().min_w_0().child(link).child(meta))
            .children(checks.map(|(icon, tint)| octicon(icon, tint)))
            .child(
                vstack(4.)
                    .w(px(130.))
                    .flex_none()
                    .child(state(&r.state).to_string())
                    .children(r.eta.map(|s| div().text_size(px(12.)).text_color(color(p.fg_muted)).child(estimate(s)))),
            )
            .when(write && i > 0 && !r.sha.is_empty(), |d| d.child(self.button(r, true)))
            .when(write, |d| d.child(self.button(r, false)))
            .into_any_element()
    }
}
impl Focusable for MergeQueuePage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl Page for MergeQueuePage {
    fn title(&self, _: &App) -> SharedString {
        format!("Merge queue · {}", self.branch).into()
    }
    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::GitMergeQueue, cx.palette().fg_muted)
    }
    fn route(&self) -> Option<Route> {
        Some(Route::MergeQueue { repo: self.repo.clone(), branch: self.branch.clone() })
    }
}
impl find::Findable for MergeQueuePage {
    fn find(&mut self) -> &mut find::Find {
        &mut self.find
    }
    fn look(&mut self, needle: &str, _: &mut Context<Self>) -> usize {
        self.hits = self
            .rows()
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                (!needle.is_empty()
                    && format!("{} #{} {} {} {}", r.title, r.number, r.author, r.by, state(&r.state))
                        .to_lowercase()
                        .contains(needle))
                .then_some(i)
            })
            .collect();
        self.hits.len()
    }
    fn go(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(&i) = self.hits.get(index) {
            self.list.scroll_to_reveal_item(i);
            cx.notify()
        }
    }
}
impl Render for MergeQueuePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let engine = hub(cx).read(cx).engine.clone();
        let mut status = engine.page_state(self.account, &self.key);
        let p = cx.palette();
        let mut body = page_column(window)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .py(px(16.))
            .gap(px(12.))
            .child(heading(format!("{} · Merge queue · {}", self.repo, self.branch)))
            .children(refused::banners(&self.refused, cx));
        if let Some(Err(message)) = &self.saved {
            status.error.get_or_insert(message.to_string());
        }
        let view = cx.entity();
        if let Some(Ok(answer)) = &self.saved {
            if engine.status(self.account).health == Health::Offline {
                body = body.child("Offline · Showing the saved merge queue.");
            } else if let Some(error) = &status.error {
                body = body.child(refused::failed(self.account, error, Octicon::Alert, cx));
            }
            match answer {
                None => body = body.child(format!("{} has no merge queue.", self.branch)),
                Some(q) if q.rows.is_empty() => {
                    body = body.child(format!("Nothing is waiting to merge into {}.", self.branch))
                }
                Some(q) => {
                    let count = q.total.map(|n| {
                        if n > q.rows.len() as u64 {
                            format!("Showing {} of {n}", q.rows.len())
                        } else {
                            format!("{n} in queue")
                        }
                    });
                    body = body
                        .child(
                            hstack(16.)
                                .children(count)
                                .children(q.next.map(|s| format!("Next merge in {}", estimate(s)))),
                        )
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .min_h_0()
                                .border_1()
                                .border_color(color(p.border_muted))
                                .rounded(px(6.))
                                .overflow_hidden()
                                .child(list(self.list.clone(), move |i, _, cx| view.read(cx).row(i, cx)).size_full())
                                .child(Scrollbar::vertical(&self.list)),
                        );
                }
            }
        } else {
            status.loading |= status.error.is_none();
            body = body.child(crate::code::state_box(
                self.account,
                &status,
                "Loading…",
                std::rc::Rc::new(move |cx| view.read(cx).ask(0, cx)),
                cx,
            ));
        }
        vstack(0.)
            .size_full()
            .track_focus(&self.focus)
            .key_context("Findable")
            .on_action(cx.listener(|this, _: &find::Open, w, cx| find::open(this, w, cx)))
            .on_action(cx.listener(|this, _: &find::Next, _, cx| find::step(this, true, cx)))
            .on_action(cx.listener(|this, _: &find::Previous, _, cx| find::step(this, false, cx)))
            .on_action(cx.listener(|this, _: &find::Close, w, cx| {
                find::close(this, w, cx);
            }))
            .when(self.find.open, |d| d.child(find::bar(self, "Find in merge queue", cx)))
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;
    use crate::code::testing::{self, Opened};

    #[test]
    fn states_and_times_are_said_in_words() {
        assert_eq!(
            ["QUEUED", "AWAITING_CHECKS", "MERGEABLE", "UNMERGEABLE", "LOCKED", "NEW"].map(state),
            ["Queued", "Checks running", "Ready to merge", "Can't be merged", "Locked", "NEW"]
        );
        assert_eq!(estimate(720), "about 12 minutes");
        assert_eq!(estimate(60), "about a minute");
    }

    fn open(branch: &'static str, cx: &mut TestAppContext) -> Opened<MergeQueuePage> {
        let window =
            Opened::new(cx, move |window, cx| MergeQueuePage::new(1, "acme/website".into(), branch.into(), window, cx));
        testing::until(cx, "the queue", |cx| window.update(cx, |page, _, _| page.saved.is_some()));
        window
    }

    #[gpui_kit::test]
    fn the_demo_queue_is_listed_in_order(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let _github = testing::demo(dir.path(), cx);
        let window = open("main", cx);
        window.update(cx, |page, _, _| {
            let Some(Ok(Some(queue))) = &page.saved else { panic!("no queue") };
            assert!(queue.write);
            assert_eq!(queue.rows.iter().map(|r| r.position).collect::<Vec<_>>(), [Some(1), Some(2), Some(3)]);
            assert_eq!(queue.rows[0].state, "MERGEABLE");
        });
        let window = open("feat/none", cx);
        window.update(cx, |page, _, _| assert!(matches!(page.saved, Some(Ok(None)))));
    }
}
