//! Reverting a merged pull request from the timeline's merged box.

use gpui_kit::{prelude::*, *};
use store::{ItemState, OutboxState};
use sync::{Action, Created, Edit};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, Input, InputEvent, InputState, Switch, Textarea, TextareaState,
    color,
};

use super::{Tab, ThreadPage};
use crate::{
    Route,
    bits::{hstack, vstack},
    hub,
};

pub(super) struct RevertForm {
    pub(super) title: Entity<InputState>,
    pub(super) body: Entity<TextareaState>,
    pub(super) draft: bool,
}

impl ThreadPage {
    pub(super) fn revert_pull_id(&self) -> String {
        self.model
            .extra
            .pull_request
            .as_ref()
            .map(|extra| extra.id.as_str())
            .filter(|id| !id.is_empty())
            .or_else(|| self.model.pull.as_ref().map(|pull| pull.node_id.as_str()).filter(|id| !id.is_empty()))
            .unwrap_or_default()
            .to_string()
    }

    pub(super) fn can_revert(&self) -> bool {
        self.model.state() == ItemState::Merged
            && self.can_push()
            && !self.model.reverting
            && !self.revert_pull_id().is_empty()
    }

    pub(super) fn open_revert_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pull) = &self.model.pull else { return };
        let title_text = format!("Revert \"{}\"", pull.title);
        let body_text = format!("Reverts {}#{}", self.subject.repo, self.subject.number);
        let title = cx.new(|cx| InputState::new(window, cx).default_value(title_text));
        title.update(cx, |title, cx| title.focus(window, cx));
        cx.subscribe(&title, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let body = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 10).default_value(body_text));
        self.revert_form = Some(RevertForm { title, body, draft: false });
        self.list.remeasure();
        cx.notify();
    }

    pub(super) fn submit_revert(&mut self, cx: &mut Context<Self>) {
        let pull = self.revert_pull_id();
        if pull.is_empty() {
            return;
        }
        let Some(form) = self.revert_form.as_ref() else { return };
        let title = form.title.read(cx).value().trim().to_string();
        if title.is_empty() {
            return;
        }
        let body = form.body.read(cx).value().to_string();
        let draft = form.draft;
        self.revert_form = None;
        let action = Action::edit(&self.subject.repo, self.subject.number, Edit::Revert { pull, title, body, draft });
        if let Ok(id) = hub(cx).read(cx).engine.create(self.subject.account, action) {
            self.reverting_id = Some(id);
        }
        self.list.remeasure();
        cx.notify();
    }

    /// Opens the revert pull request in this tab once GitHub has created it.
    pub(super) fn check_reverted(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.reverting_id else { return };
        let hub_ent = hub(cx).clone();
        let store = hub_ent.read(cx).store.clone();
        if let Ok(Some(created)) = store.setting::<Created>(&format!("created:{id}")) {
            self.reverting_id = None;
            let account = self.subject.account;
            let route = Route::Pull { repo: created.repo, number: created.number, tab: Tab::Conversation };
            // "Here" is the tab in front. Somebody who went on to another one keeps that one.
            let elsewhere = hub_ent.read(cx).front.is_some_and(|front| front != cx.entity_id());
            hub_ent.update(cx, |hub, cx| hub.open(account, route, elsewhere, cx));
            return;
        }
        let waiting = store
            .outbox(Some(self.subject.account))
            .ok()
            .is_some_and(|entries| entries.iter().any(|e| e.id == id as i64 && e.state != OutboxState::Failed));
        if !waiting {
            self.reverting_id = None;
        }
    }

    pub(super) fn revert_form(&self, form: &RevertForm, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let empty = form.title.read(cx).value().trim().is_empty();
        let submit_label = if form.draft { "Create draft pull request" } else { "Create pull request" };
        vstack(12.)
            .p(px(16.))
            .bg(color(p.bg_muted))
            .child(Input::new(&form.title))
            .child(Textarea::new(&form.body))
            .child(
                Switch::new("revert-draft")
                    .accessibility_label("Create as a draft")
                    .label("Create as a draft")
                    .checked(form.draft)
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        if let Some(form) = &mut this.revert_form {
                            form.draft = *on;
                            cx.notify();
                        }
                    })),
            )
            .child(
                hstack(8.)
                    .child(
                        Button::new("confirm-revert")
                            .primary()
                            .disabled(empty)
                            .label(submit_label)
                            .on_click(cx.listener(|this, _, _, cx| this.submit_revert(cx))),
                    )
                    .child(Button::new("cancel-revert").label("Cancel").on_click(cx.listener(|this, _, _, cx| {
                        this.revert_form = None;
                        this.list.remeasure();
                        cx.notify();
                    }))),
            )
    }
}
