use std::time::{Duration, Instant};

use github::issue_suggestions::IssueSuggestionsAnswer;
use gpui_kit::{prelude::*, *};
use sync::{Edit, issue_links::LinkChange, wants};
use ui::{ActiveLook, Button, ButtonVariants, Octicon, color, octicon};

use super::ThreadPage;
use crate::{
    bits::{counter, hstack, vstack},
    hub,
};

impl ThreadPage {
    fn decide(&mut self, id: &str, accept: bool, cx: &mut Context<Self>) {
        // The next one moves under the pointer, where a double click would decide it too.
        let too_soon = self.decided.is_some_and(|at| at.elapsed() < Duration::from_millis(600));
        if !self.can_write() || too_soon {
            return;
        }
        // A second click can beat the background reload.
        let key = wants::issue_suggestions(&self.subject.repo, self.subject.number).key();
        let store = &hub(cx).read(cx).store;
        let Ok(Some(answer)) = store.page_as::<IssueSuggestionsAnswer>(self.subject.account, &key) else { return };
        let Some(change) = answer.read().into_iter().find(|s| s.id == id) else { return };
        self.decided = Some(Instant::now());
        self.act(
            Edit::Link(LinkChange::Suggestion { input: change.input(), id: change.id, actor: change.actor_id, accept }),
            cx,
        );
        self.reload(cx);
    }

    pub(super) fn suggestions(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let changes = &self.model.suggestions;
        let head = hstack(8.)
            .bg(color(p.bg_muted))
            .px(px(16.))
            .py(px(10.))
            .child(octicon(Octicon::LightBulb, p.fg_muted))
            .child(div().font_weight(FontWeight::MEDIUM).child("Suggested changes"))
            .child(counter(changes.len(), p));
        let rows = changes.iter().enumerate().map(|(i, change)| {
            let actor = &change.actor_login;
            let reason = change.rationale.as_ref().map_or_else(|| actor.clone(), |why| format!("{actor}: {why}"));
            let accept = change.id.clone();
            let dismiss = change.id.clone();
            hstack(8.)
                .px(px(16.))
                .py(px(12.))
                .border_t_1()
                .border_color(color(p.border_muted))
                .child(
                    vstack(4.)
                        .flex_1()
                        .min_w_0()
                        .child(div().font_weight(FontWeight::MEDIUM).child(change.words()))
                        .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(reason)),
                )
                .child(
                    hstack(6.)
                        .flex_shrink_0()
                        .child(
                            Button::new(("accept-change", i))
                                .small()
                                .primary()
                                .label("Accept")
                                .on_click(cx.listener(move |this, _, _, cx| this.decide(&accept, true, cx))),
                        )
                        .child(
                            Button::new(("dismiss-change", i))
                                .small()
                                .label("Dismiss")
                                .on_click(cx.listener(move |this, _, _, cx| this.decide(&dismiss, false, cx))),
                        ),
                )
        });
        vstack(0.)
            .w_full()
            .rounded(px(6.))
            .overflow_hidden()
            .bg(color(p.bg_default))
            .border_1()
            .border_color(color(p.border_default))
            .child(head)
            .children(rows)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Row, ThreadPage};
    use gpui_kit::TestAppContext;
    use serde_json::json;
    use std::sync::Arc;
    use sync::wants;

    #[gpui_kit::test]
    fn suggestion_leaves_when_queued(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(store::Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&github::models::User { id: 1, login: "ada".into(), ..Default::default() }).unwrap();
        let repo = "acme/rocket";
        let save = |want: sync::Want, body: serde_json::Value| {
            store.save_page(1, &want.key(), &body.to_string(), None, None).unwrap();
        };
        save(
            wants::issue(repo, 38),
            json!({"number":38,"node_id":"I","title":"Telemetry","state":"open","user":{"id":1,"login":"ada","avatar_url":""}}),
        );
        save(wants::issue_extra(repo, 38), json!({"repository":{"viewerPermission":"WRITE","issue":{"id":"I"}}}));
        save(
            wants::issue_suggestions(repo, 38),
            json!({"repository":{"issue":{"pendingSuggestions":[
                {"id":"S","__typename":"PendingCloseSuggestion","actor":{"id":"B","login":"bot"}},
                {"id":"T","__typename":"PendingAssigneeSuggestion","actor":{"id":"B","login":"bot"},
                    "assignee":{"__typename":"User","id":"U","login":"ada"}}
            ]}}}),
        );
        crate::code::testing::start(store.clone(), dir.path(), cx);
        let window = cx.add_window(|window, cx| ThreadPage::new(1, repo.into(), 38, None, window, cx));
        cx.run_until_parked();
        window
            .update(cx, |page, _, cx| {
                assert!(page.rows.ends_with(&[Row::Suggestions, Row::Composer]));
                page.decide("S", true, cx);
                page.decide("S", false, cx);
                // The second click of a double click, on the row that took its place.
                page.decide("T", true, cx);
            })
            .unwrap();
        cx.run_until_parked();
        window.update(cx, |page, _, _| assert_eq!(page.model.suggestions.len(), 1)).unwrap();
        assert_eq!(store.outbox(None).unwrap().len(), 1);
        window
            .update(cx, |page, _, cx| {
                page.decided = None;
                page.decide("T", true, cx);
            })
            .unwrap();
        cx.run_until_parked();
        window.update(cx, |page, _, _| assert!(!page.rows.contains(&Row::Suggestions))).unwrap();
        assert_eq!(store.outbox(None).unwrap().len(), 2);
    }
}
