//! One repository security advisory: details, comments, and admin actions.

use std::{collections::HashSet, rc::Rc};

use github::{
    models::Repository,
    security::{Advisory, AdvisoryComment},
};
use gpui_kit::{prelude::*, *};
use render::html::Block;
use store::{Change, OutboxEntry, OutboxState};
use sync::{
    Action, Priority, Want,
    advisories::{self as wants, AdvisoryChange},
    code,
};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, InputEvent, Octicon, Textarea, TextareaState, WindowExt, color,
    octicon, time,
};

use super::{advisory_form::AdvisoryFormPage, known::affected_table, severity_tag};
use crate::{
    Gap, Page, Route,
    bits::{gutter, heading, hstack, leads_to, page_row, person, strong, tag, vstack},
    code::Refresh,
    content::{Draw, Fold, OnFold},
    hub,
    insights::{Part, Tries, boxed, missing, start},
    leave,
    refused::banners,
    repos::small_note,
    route::SecurityTab,
};

/// Refused outbox entries targeting a specific repository advisory.
fn refused_for(account: u64, repo: &str, ghsa: &str, cx: &App) -> Vec<(OutboxEntry, String)> {
    let entries = hub(cx).read(cx).store.outbox(Some(account)).unwrap_or_default();
    entries
        .into_iter()
        .filter(|e| e.state == OutboxState::Failed)
        .filter_map(|entry| {
            let Action::Advisory { repo: of, ghsa: id, change } = serde_json::from_str(&entry.action).ok()? else {
                return None;
            };
            if of != repo || id != ghsa {
                return None;
            }
            let what = match change {
                AdvisoryChange::Create(_) => "Advisory not created",
                AdvisoryChange::Report(_) => "Report not sent",
                AdvisoryChange::Edit(_) => "Advisory not updated",
                AdvisoryChange::State(s) if s == "published" => "Advisory not published",
                AdvisoryChange::State(s) if s == "closed" => "Advisory not closed",
                AdvisoryChange::State(_) => "State not changed",
                AdvisoryChange::People(_) => "Collaborators not updated",
                AdvisoryChange::AskForCve => "CVE not requested",
                AdvisoryChange::PrivateFork => "Private fork not started",
                AdvisoryChange::Comment(_) => "Comment not posted",
            };
            Some((entry, format!("{ghsa}: {what}")))
        })
        .collect()
}

/// Human label and color pair for an advisory state.
fn state_badge(state: &str, cx: &App) -> Div {
    let p = cx.palette();
    let (label, fg, border) = match state.to_ascii_lowercase().as_str() {
        "published" => ("Published", p.fg_success, p.border_success_muted),
        "triage" => ("In triage", p.fg_attention, p.border_attention_muted),
        "closed" => ("Closed", p.fg_muted, p.border_default),
        _ => ("Draft", p.fg_muted, p.border_default),
    };
    tag(label, fg, border)
}

pub struct AdvisoryPage {
    account: u64,
    repo: String,
    ghsa: String,
    advisory: Option<Rc<Advisory>>,
    comments: Vec<AdvisoryComment>,
    is_admin: bool,
    blocks: Vec<Block>,
    source: String,
    folds: HashSet<Fold>,
    comment_input: Entity<TextareaState>,
    editing: Option<Entity<AdvisoryFormPage>>,
    refused: Vec<(OutboxEntry, String)>,
    tries: Tries,
    focus: FocusHandle,
}

impl AdvisoryPage {
    pub fn new(account: u64, repo: String, ghsa: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let comment_input =
            cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 10).placeholder("Add a comment on this advisory"));
        cx.subscribe(&comment_input, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| {
            if matches!(change, Change::Outbox(acc) if *acc == this.account) {
                this.reload(cx);
                cx.notify();
            }
        })
        .detach();

        let mut this = Self {
            account,
            repo,
            ghsa,
            advisory: None,
            comments: Vec::new(),
            is_admin: false,
            blocks: Vec::new(),
            source: String::new(),
            folds: HashSet::new(),
            comment_input,
            editing: None,
            refused: Vec::new(),
            tries: Tries::new(),
            focus: cx.focus_handle(),
        };
        start(&mut this, cx);
        this
    }

    fn want(&self) -> Want {
        wants::one(&self.repo, &self.ghsa)
    }

    fn act(&self, change: AdvisoryChange, cx: &App) {
        let action = Action::Advisory { repo: self.repo.clone(), ghsa: self.ghsa.clone(), change };
        let _ = hub(cx).read(cx).engine.act(self.account, action);
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.tries.clear();
        for want in self.wants(cx) {
            hub(cx).read(cx).engine.want(self.account, want, Priority::Now, 0);
        }
        cx.notify();
    }

    fn post_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let body = self.comment_input.read(cx).value().trim().to_string();
        if body.is_empty() {
            return;
        }
        self.act(AdvisoryChange::Comment(body), cx);
        self.comment_input.update(cx, |input, cx| input.set_value(String::new(), window, cx));
        cx.notify();
    }

    fn confirm(
        &self,
        (title, message, button_label): (&'static str, &'static str, &'static str),
        danger: bool,
        change: AdvisoryChange,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (account, repo, ghsa) = (self.account, self.repo.clone(), self.ghsa.clone());
        window.open_dialog(cx, move |dialog, _, _| {
            let (repo, ghsa, change) = (repo.clone(), ghsa.clone(), change.clone());
            let confirm_btn = Button::new("advisory-confirm")
                .when(danger, ButtonVariants::danger)
                .when(!danger, ButtonVariants::primary)
                .label(button_label)
                .on_click(move |_, window, cx| {
                    let action = Action::Advisory { repo: repo.clone(), ghsa: ghsa.clone(), change: change.clone() };
                    let _ = hub(cx).read(cx).engine.act(account, action);
                    window.close_dialog(cx);
                });
            let buttons = hstack(8.)
                .justify_end()
                .child(Button::new("advisory-cancel").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
                .child(confirm_btn);
            dialog.title(title).w(px(480.)).child(vstack(16.).py(px(8.)).child(div().child(message)).child(buttons))
        });
    }

    fn section(&self, title: &'static str, inner: impl IntoElement, cx: &App) -> Div {
        let p = cx.palette();
        let head = div()
            .px(px(16.))
            .py(px(10.))
            .bg(color(p.bg_muted))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(strong(title));
        boxed(cx).child(head).child(inner)
    }

    fn description(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        if self.blocks.is_empty() {
            return None;
        }
        let weak = cx.weak_entity();
        let on_fold: OnFold = Rc::new(move |fold, _, cx| {
            let _ = weak.update(cx, |this, cx| {
                if !this.folds.remove(&fold) {
                    this.folds.insert(fold);
                }
                cx.notify();
            });
        });
        let room = f32::from(window.viewport_size().width - gutter(window) * 2.);
        let width = (room - 330.).clamp(280., 860.);
        let drawn = Draw::new(self.account, 0, &self.folds, on_fold, width).blocks(&self.blocks, false, None, cx);
        Some(self.section("Description", vstack(12.).p(px(16.)).children(drawn), cx))
    }

    fn comments_section(&self, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let now = time::now();
        let list: Vec<Div> = self
            .comments
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let who = c.user.as_ref().map(|u| u.login.as_str()).unwrap_or("Someone");
                let ago = time::ago(&c.created_at, now);
                let meta = if ago.is_empty() { who.to_string() } else { format!("{who} · {ago}") };
                vstack(4.)
                    .px(px(16.))
                    .py(px(12.))
                    .when(i > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
                    .child(small_note(meta, cx))
                    .child(div().child(c.body.clone()))
            })
            .collect();

        let empty = list.is_empty().then(|| div().px(px(16.)).py(px(12.)).child(small_note("No comments yet.", cx)));
        let can_send = !self.comment_input.read(cx).value().trim().is_empty();
        let send = Button::new("advisory-comment-send")
            .small()
            .primary()
            .label("Comment")
            .disabled(!can_send)
            .on_click(cx.listener(|this, _, window, cx| this.post_comment(window, cx)));
        let composer = vstack(8.)
            .p(px(16.))
            .border_t_1()
            .border_color(color(p.border_muted))
            .child(Textarea::new(&self.comment_input).aria_label("New comment"))
            .child(hstack(8.).justify_end().child(send));

        self.section("Comments", vstack(0.).children(empty).children(list).child(composer), cx)
    }

    fn admin_actions(&self, adv: &Advisory, cx: &mut Context<Self>) -> Option<Div> {
        if !self.is_admin {
            return None;
        }
        let state = adv.state.to_ascii_lowercase();
        let has_cve = adv.cve_id.as_deref().is_some_and(|s| !s.is_empty());
        let has_fork = adv.private_fork.is_some();

        let edit = Button::new("adv-edit").small().label("Edit").on_click(cx.listener(|this, _, window, cx| {
            if let Some(adv) = this.advisory.clone() {
                let form = cx.new(|cx| AdvisoryFormPage::new(this.account, this.repo.clone(), Some(&adv), window, cx));
                this.editing = Some(form);
                cx.notify();
            }
        }));

        let accept = (state == "triage").then(|| {
            Button::new("adv-accept")
                .small()
                .primary()
                .label("Accept and open as draft")
                .on_click(cx.listener(|this, _, _, cx| this.act(AdvisoryChange::State("draft".into()), cx)))
        });

        let cve = (!has_cve).then(|| {
            Button::new("adv-cve").small().label("Request CVE").on_click(cx.listener(|this, _, window, cx| {
                this.confirm(
                    (
                        "Request CVE",
                        "A CVE request is read by people at GitHub who review the advisory and assign an identifier.",
                        "Request CVE",
                    ),
                    false,
                    AdvisoryChange::AskForCve,
                    window,
                    cx,
                );
            }))
        });

        let fork = (!has_fork).then(|| {
            Button::new("adv-fork")
                .small()
                .label("Start a temporary private fork")
                .on_click(cx.listener(|this, _, _, cx| this.act(AdvisoryChange::PrivateFork, cx)))
        });

        let close = (state != "closed" && state != "published").then(|| {
            Button::new("adv-close").small().label("Close").on_click(cx.listener(|this, _, window, cx| {
                this.confirm(
                    ("Close advisory", "Closing keeps this advisory private without publishing it.", "Close advisory"),
                    false,
                    AdvisoryChange::State("closed".into()),
                    window,
                    cx,
                );
            }))
        });

        let publish = (state == "draft").then(|| {
            Button::new("adv-publish")
                .small()
                .danger()
                .label("Publish advisory")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.confirm(
                        (
                            "Publish advisory",
                            "Publishing cannot be undone. Everyone will see this advisory, and GitHub may alert people who use the package.",
                            "Publish advisory",
                        ),
                        true,
                        AdvisoryChange::State("published".into()),
                        window,
                        cx,
                    );
                }))
        });

        Some(
            vstack(8.)
                .child(small_note("Actions", cx))
                .child(edit)
                .children(accept)
                .children(cve)
                .children(fork)
                .children(close)
                .children(publish),
        )
    }

    fn side(&self, adv: &Advisory, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let mut sections: Vec<Div> = Vec::new();
        if let Some(actions) = self.admin_actions(adv, cx) {
            sections.push(actions);
        }
        let block = |name: &'static str, body: AnyElement, first: bool| {
            vstack(4.)
                .when(!first, |d| d.pt(px(12.)).border_t_1().border_color(color(p.border_muted)))
                .child(small_note(name, cx))
                .child(body)
        };

        let mut ids = vec![adv.ghsa_id.clone()];
        if let Some(cve) = adv.cve_id.as_deref().filter(|s| !s.is_empty()) {
            ids.push(cve.to_string());
        }
        sections.push(block(
            "Identifiers",
            vstack(2.).children(ids.into_iter().map(|id| div().child(id))).into_any_element(),
            sections.is_empty(),
        ));

        if !adv.cwes.is_empty() {
            let list = vstack(2.).children(adv.cwes.iter().map(|c| {
                let line = if c.name.is_empty() { c.cwe_id.clone() } else { format!("{} {}", c.cwe_id, c.name) };
                div().child(line)
            }));
            sections.push(block("Weaknesses", list.into_any_element(), false));
        }

        if !adv.credits.is_empty() {
            let list = vstack(4.).children(adv.credits.iter().map(|c| {
                let login = c.credit_login();
                let kind = c.kind.replace('_', " ");
                let line = if kind.is_empty() { login.to_string() } else { format!("{login} ({kind})") };
                div().child(line)
            }));
            sections.push(block("Credits", list.into_any_element(), false));
        }

        let who = if adv.collaborating_users.is_empty() {
            small_note("Repository administrators", cx).into_any_element()
        } else {
            vstack(6.).children(adv.collaborating_users.iter().map(|u| person(self.account, u, cx))).into_any_element()
        };
        sections.push(block("Who may see it", who, false));

        if let Some(fork) = &adv.private_fork
            && !fork.html_url.is_empty()
        {
            let href = fork.html_url.clone();
            let label = if fork.full_name.is_empty() { href.clone() } else { fork.full_name.clone() };
            let link = div()
                .id("adv-private-fork")
                .role(Role::Link)
                .aria_label(format!("Open private fork {label}"))
                .cursor_pointer()
                .text_color(color(p.fg_link))
                .hover(|s| s.underline())
                .truncate()
                .on_click(move |_, _, cx| leave(&href, Gap::Security, cx))
                .child(label);
            sections.push(block("Private fork", link.into_any_element(), false));
        }

        vstack(12.).children(sections)
    }
}

impl Part for AdvisoryPage {
    fn account(&self) -> u64 {
        self.account
    }

    fn wants(&self, _: &App) -> Vec<Want> {
        vec![self.want(), wants::comments(&self.repo, &self.ghsa), code::repository(&self.repo)]
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let hub_now = hub(cx).read(cx);
        self.advisory = hub_now.saved::<Advisory>(self.account, &self.want());
        self.comments = hub_now
            .saved::<Vec<AdvisoryComment>>(self.account, &wants::comments(&self.repo, &self.ghsa))
            .map_or(Vec::new(), |list| list.to_vec());
        if let Some(meta) = hub_now.saved::<Repository>(self.account, &code::repository(&self.repo)) {
            self.is_admin = meta.permissions.admin;
        }
        let source = self.advisory.as_ref().map(|a| a.description.clone()).unwrap_or_default();
        if source != self.source {
            self.blocks = render::html::parse(&render::preview(&source, false));
            self.source = source;
        }
        self.refused = refused_for(self.account, &self.repo, &self.ghsa, cx);
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Focusable for AdvisoryPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for AdvisoryPage {
    fn title(&self, _: &App) -> SharedString {
        format!("{} · {}", self.ghsa, self.repo).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Megaphone, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(Route::Advisory { repo: self.repo.clone(), ghsa: self.ghsa.clone() })
    }
}

impl Render for AdvisoryPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(form) = self.editing.clone() {
            let cancel = Button::new("adv-edit-cancel").small().label("Back to advisory").on_click(cx.listener(
                |this, _, _, cx| {
                    this.editing = None;
                    cx.notify();
                },
            ));
            return div()
                .id("advisory-edit-wrap")
                .size_full()
                .flex()
                .flex_col()
                .bg(color(cx.palette().bg_default))
                .child(page_row(window, hstack(8.).child(cancel)).pt(px(12.)))
                .child(div().flex_1().min_h_0().child(form));
        }

        let p = cx.palette();
        let back = leads_to(
            hstack(6.)
                .id("back-to-advisories")
                .aria_label("All advisories")
                .text_size(px(12.))
                .text_color(color(p.fg_muted))
                .hover(|s| s.text_color(color(p.fg_link)))
                .child(octicon(Octicon::Megaphone, p.fg_muted).size(px(14.)))
                .child("Advisories"),
            self.account,
            Route::security(&self.repo, SecurityTab::Advisories),
        );

        let refused = banners(&self.refused, cx).map(|b| page_row(window, b).flex_none().pt(px(12.)));

        let content: Div = match self.advisory.clone() {
            None => page_row(
                window,
                vstack(12.).child(div().flex().child(back)).child(missing(
                    self,
                    &self.want(),
                    "Advisory not found.",
                    cx,
                )),
            )
            .py(px(16.)),
            Some(adv) => {
                let title = if adv.summary.is_empty() { adv.ghsa_id.clone() } else { adv.summary.clone() };
                let state = state_badge(&adv.state, cx);
                let sev = adv.severity.as_deref().filter(|s| !s.is_empty()).map(|s| severity_tag(s, p));
                let score = adv.cvss.score.filter(|s| *s > 0.0).map(|s| small_note(format!("CVSS {s:.1} of 10"), cx));
                let top = vstack(8.)
                    .child(div().flex().child(back))
                    .child(heading(title))
                    .child(hstack(8.).flex_wrap().child(state).children(sev).children(score));

                let main = vstack(16.)
                    .flex_1()
                    .min_w_0()
                    .children(affected_table(&adv.vulnerabilities, cx))
                    .children(self.description(window, cx))
                    .child(self.comments_section(cx));
                let side = self.side(&adv, cx);
                let narrow = window.viewport_size().width < px(900.);
                let columns = if narrow {
                    vstack(24.).child(side).child(main)
                } else {
                    hstack(24.).items_start().child(main).child(side.flex_none().w(px(280.)))
                };
                page_row(window, vstack(16.).child(top).child(columns)).py(px(16.)).pb(px(32.))
            }
        };

        div()
            .id("advisory-page")
            .key_context("Code")
            .track_focus(&self.focus)
            .size_full()
            .overflow_y_scroll()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.refresh(cx)))
            .child(vstack(0.).children(refused).child(content))
    }
}
