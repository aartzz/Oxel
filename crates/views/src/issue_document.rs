use std::rc::Rc;

use github::issue_suggestions::Document;
use gpui_kit::{prelude::*, *};
use render::links::FilePlace;
use store::Change;
use sync::{Priority, Want, wants};
use ui::{ActiveLook, Octicon, color, time};

use crate::{
    Page, Route,
    bits::{heading, leads_to, vstack},
    code::state_box,
    document, hub,
};

gpui_kit::actions!(issue_document, [Refresh]);

pub(crate) fn keys() -> Vec<crate::keys::Key> {
    use crate::keys::key;
    vec![key("cmd-r", Refresh, Some("IssueDocument"), "Refresh", "Issue documents")]
}

pub struct IssueDocumentPage {
    account: u64,
    repo: String,
    number: u64,
    document: u64,
    key: String,
    saved: Option<Document>,
    /// Where the text is as HTML, when it didn't come with the document.
    drawn: Option<String>,
    body: Entity<document::Document>,
    focus: FocusHandle,
}

impl IssueDocumentPage {
    pub fn new(account: u64, repo: String, number: u64, document: u64, cx: &mut Context<Self>) -> Self {
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| {
            if let Change::Page(account, key) = change
                && *account == this.account
                && (*key == this.key || this.drawn.as_ref() == Some(key))
            {
                this.reload(cx);
            }
        })
        .detach();
        let key = wants::issue_documents(&repo, number).key();
        let mut this = Self {
            account,
            repo,
            number,
            document,
            key,
            saved: None,
            drawn: None,
            body: cx.new(|_| document::Document::new(account)),
            focus: cx.focus_handle(),
        };
        this.ask(60, cx);
        this.reload(cx);
        this
    }

    fn ask(&self, age: u64, cx: &App) {
        hub(cx).read(cx).engine.want(self.account, wants::issue_documents(&self.repo, self.number), Priority::Now, age);
    }

    /// GitHub makes HTML of a Markdown text. `None` until it's there.
    fn draw(&mut self, text: String, cx: &App) -> Option<String> {
        let want = Want::Markdown { repo: self.repo.clone(), text };
        let key = want.key();
        let hub = hub(cx).read(cx);
        let page = hub.store.page(self.account, &key).ok().flatten();
        if page.is_none() && self.drawn.as_ref() != Some(&key) {
            hub.engine.want(self.account, want, Priority::Now, u64::MAX);
        }
        self.drawn = Some(key);
        page.map(|page| page.body)
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.saved = hub(cx)
            .read(cx)
            .store
            .list::<Document>(self.account, &self.key)
            .ok()
            .flatten()
            .and_then(|docs| docs.into_iter().find(|doc| doc.number == self.document));
        if let Some(doc) = &self.saved {
            let html = match doc.body_html.clone().filter(|html| !html.is_empty()) {
                Some(html) => Some(html),
                None if doc.body.trim().is_empty() => Some(String::new()),
                None => self.draw(doc.body.clone(), cx),
            };
            if let Some(html) = html {
                self.body.update(cx, |body, cx| body.set_html(&html, FilePlace::new(&self.repo, "", ""), cx));
            }
        }
        cx.notify();
    }
}

impl Focusable for IssueDocumentPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for IssueDocumentPage {
    fn title(&self, _: &App) -> SharedString {
        self.saved.as_ref().map_or_else(|| format!("Document {}", self.document), |doc| doc.name.clone()).into()
    }
    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::File, cx.palette().fg_muted)
    }
    fn route(&self) -> Option<Route> {
        Some(Route::IssueDocument { repo: self.repo.clone(), number: self.number, document: self.document })
    }
}

impl Render for IssueDocumentPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let issue = Route::Issue { repo: self.repo.clone(), number: self.number };
        let back = leads_to(div().id("issue").text_color(color(p.fg_link)), self.account, issue)
            .child(format!("{} #{}", self.repo, self.number));
        let head = vstack(8.).w_full().max_w(px(1012.)).mx_auto().px(px(32.)).pt(px(24.)).child(back);
        let page = vstack(0.)
            .id("issue-document")
            .key_context("IssueDocument")
            .track_focus(&self.focus)
            .size_full()
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.ask(0, cx)));
        if let Some(doc) = &self.saved {
            let mut meta = vec![];
            if let Some(user) = &doc.creator {
                meta.push(user.login.clone());
            }
            if let Some(at) = &doc.updated_at {
                meta.push(format!("updated {}", time::ago(at, time::now())));
            }
            page.child(
                head.child(heading(doc.name.clone()))
                    .child(div().text_color(color(p.fg_muted)).child(meta.join(" · "))),
            )
            .child(div().flex_1().min_h_0().child(self.body.clone()))
        } else {
            let state = hub(cx).read(cx).engine.page_state(self.account, &self.key);
            let view = cx.weak_entity();
            let retry = Rc::new(move |cx: &mut App| {
                let _ = view.update(cx, |this, cx| this.ask(0, cx));
            });
            page.child(head).child(state_box(self.account, &state, "This document isn't there any more.", retry, cx))
        }
    }
}
