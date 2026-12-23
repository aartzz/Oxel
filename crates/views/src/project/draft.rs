//! Slide-over draft issue editor and viewer panel (480px wide, anchored at right).

use std::{collections::HashSet, rc::Rc};

use github::projects::{DraftAnswer, DraftIssue};
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{
    Priority,
    projects::{self as wants, ProjectChange},
};
use ui::{
    ActiveLook, Button, ButtonVariant, ButtonVariants, Disableable, Input, InputEvent, InputState, Octicon, Spinner,
    WindowExt, color, octicon, time,
};

use crate::{
    avatar,
    bits::{hstack, icon_button, strong, vstack},
    content::{Draw, Fold, OnFold},
    editor::{EditorEvent, MarkdownEditor},
    hub,
    picker::{Picker, PickerEvent, PickerItem, PickerVisual},
};

gpui_kit::actions!(project_draft, [SaveDraft, CloseDraft]);

pub fn bind_keys(cx: &mut App) {
    let ctx = Some("DraftPanel");
    cx.bind_keys([
        KeyBinding::new("cmd-enter", SaveDraft, ctx),
        KeyBinding::new("escape", CloseDraft, ctx),
        KeyBinding::new("escape", CloseDraft, Some("DraftPanel > Input")),
    ]);
}

pub enum DraftPanelEvent {
    Close,
    Act(ProjectChange),
}

impl EventEmitter<DraftPanelEvent> for DraftPanel {}

pub struct DraftPanel {
    account: u64,
    item_id: String,
    draft_id: String,
    draft_key: String,
    can_update: bool,
    project_repos: Vec<String>,
    draft: Option<DraftIssue>,
    loaded: bool,
    title_input: Entity<InputState>,
    body_editor: Entity<MarkdownEditor>,
    saved_title: String,
    saved_body: String,
    dirty: bool,
    preview: bool,
    folds: HashSet<Fold>,
    repo_picker: Option<Entity<Picker>>,
    focus: FocusHandle,
}

pub struct DraftInit {
    pub account: u64,
    pub item_id: String,
    pub draft_id: String,
    pub initial_title: String,
    pub can_update: bool,
    pub project_repos: Vec<String>,
}

impl DraftPanel {
    pub fn new(init: DraftInit, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let DraftInit { account, item_id, draft_id, initial_title, can_update, project_repos } = init;
        let title_for_input = initial_title.clone();
        let title_input = cx.new(|cx| InputState::new(window, cx).placeholder("Title").default_value(title_for_input));
        cx.subscribe(&title_input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.dirty = true;
                cx.notify();
            }
        })
        .detach();

        let default_repo = project_repos.first().cloned().unwrap_or_default();
        let body_editor =
            cx.new(|cx| MarkdownEditor::new(account, default_repo, "Add a description…", "", (8, 24), window, cx));
        cx.subscribe(&body_editor, |this, _, event: &EditorEvent, cx| {
            if matches!(event, EditorEvent::Change) {
                this.dirty = true;
                cx.notify();
            }
        })
        .detach();

        let want = wants::draft(&draft_id);
        let draft_key = want.key();
        hub(cx).read(cx).engine.want(account, want, Priority::Now, 30);

        let shared = hub(cx).clone();
        cx.subscribe_in(&shared, window, |this, _, change: &Change, window, cx| {
            if let Change::Page(acc, key) = change
                && *acc == this.account
                && *key == this.draft_key
            {
                this.reload(window, cx);
            }
        })
        .detach();

        let mut this = Self {
            account,
            item_id,
            draft_id,
            draft_key,
            can_update,
            project_repos,
            draft: None,
            loaded: false,
            title_input,
            body_editor,
            saved_title: initial_title,
            saved_body: String::new(),
            dirty: false,
            preview: false,
            folds: HashSet::new(),
            repo_picker: None,
            focus: cx.focus_handle(),
        };
        this.reload(window, cx);
        this
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let want = wants::draft(&self.draft_id);
        let Some(answer) = hub(cx).read(cx).saved::<DraftAnswer>(self.account, &want) else {
            return;
        };
        self.loaded = true;
        if let Some(d) = &answer.node {
            self.draft = Some(d.clone());
            if !self.dirty {
                self.saved_title = d.title.clone();
                self.saved_body = d.body.clone();
                let t = d.title.clone();
                let b = d.body.clone();
                self.title_input.update(cx, |inp, cx| inp.set_value(t, window, cx));
                self.body_editor.update(cx, |ed, cx| ed.set_value(b, window, cx));
                self.dirty = false;
            }
        }
        cx.notify();
    }

    fn has_unsaved_changes(&self, cx: &App) -> bool {
        if !self.can_update {
            return false;
        }
        let title = self.title_input.read(cx).value().to_string();
        let body = self.body_editor.read(cx).value(cx).to_string();
        title != self.saved_title || body != self.saved_body
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if !self.can_update {
            return;
        }
        let title = self.title_input.read(cx).value().trim().to_string();
        if title.is_empty() {
            return;
        }
        let body = self.body_editor.read(cx).value(cx).to_string();
        if title == self.saved_title && body == self.saved_body {
            return;
        }
        self.saved_title = title.clone();
        self.saved_body = body.clone();
        self.dirty = false;
        cx.emit(DraftPanelEvent::Act(ProjectChange::EditDraft {
            draft: self.draft_id.clone(),
            item: self.item_id.clone(),
            title,
            body,
        }));
        cx.notify();
    }

    fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.repo_picker.take().is_some() {
            self.focus.clone().focus(window, cx);
            cx.notify();
            return;
        }
        if !self.has_unsaved_changes(cx) {
            cx.emit(DraftPanelEvent::Close);
            return;
        }
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .title("Discard changes?")
                .description("You have unsaved edits to this draft.")
                .show_cancel(true)
                .ok_text("Discard")
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |_, cx| cx.emit(DraftPanelEvent::Close));
                    true
                })
        });
    }

    fn open_convert_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.repo_picker.take().is_some() {
            self.focus.clone().focus(window, cx);
            cx.notify();
            return;
        }
        let mut repos: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for r in &self.project_repos {
            if seen.insert(r.to_ascii_lowercase()) {
                repos.push(r.clone());
            }
        }
        if let Some(mine) = hub(cx).read(cx).my_repos(self.account) {
            for r in mine.iter() {
                if seen.insert(r.full_name.to_ascii_lowercase()) {
                    repos.push(r.full_name.clone());
                }
            }
        }
        let items: Vec<PickerItem> = repos
            .into_iter()
            .map(|r| PickerItem { id: r.clone(), title: r, detail: None, visual: PickerVisual::Icon(Octicon::Repo) })
            .collect();
        let picker =
            cx.new(|cx| Picker::new("Convert to issue", "Choose a repository", false, items, vec![], window, cx));
        cx.subscribe_in(&picker, window, |this, _, event: &PickerEvent, window, cx| {
            this.repo_picker = None;
            this.focus.clone().focus(window, cx);
            if let PickerEvent::Close(chosen) = event
                && let Some(repo) = chosen.first()
            {
                cx.emit(DraftPanelEvent::Act(ProjectChange::Convert {
                    item: this.item_id.clone(),
                    repo: repo.clone(),
                }));
                cx.emit(DraftPanelEvent::Close);
            }
            cx.notify();
        })
        .detach();
        self.repo_picker = Some(picker);
        cx.notify();
    }

    fn confirm_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        let item_id = self.item_id.clone();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            let item_id = item_id.clone();
            dialog
                .title("Delete this draft?")
                .description("The draft is only in this project, so it's gone for good.")
                .show_cancel(true)
                .ok_text("Delete")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |_, cx| {
                        cx.emit(DraftPanelEvent::Act(ProjectChange::Delete { item: item_id.clone() }));
                        cx.emit(DraftPanelEvent::Close);
                    });
                    true
                })
        });
    }

    fn preview_html(&self, cx: &App) -> String {
        let current = self.body_editor.read(cx).value(cx).to_string();
        if let Some(d) = &self.draft
            && current == d.body
            && !d.body_html.is_empty()
        {
            return d.body_html.clone();
        }
        markdown_preview_html(&current)
    }
}

/// Lightweight local markdown-to-HTML for previewing unsaved draft edits without network calls.
fn markdown_preview_html(md: &str) -> String {
    if md.trim().is_empty() {
        return "<p><em>Nothing to preview.</em></p>".into();
    }
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let mut out = String::new();
    for para in md.split("\n\n") {
        let p = para.trim();
        if p.is_empty() {
            continue;
        }
        if let Some(rest) = p.strip_prefix("### ") {
            out.push_str(&format!("<h3>{}</h3>", esc(rest)));
        } else if let Some(rest) = p.strip_prefix("## ") {
            out.push_str(&format!("<h2>{}</h2>", esc(rest)));
        } else if let Some(rest) = p.strip_prefix("# ") {
            out.push_str(&format!("<h1>{}</h1>", esc(rest)));
        } else {
            out.push_str(&format!("<p>{}</p>", esc(p).replace('\n', "<br/>")));
        }
    }
    out
}

impl Focusable for DraftPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for DraftPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let dirty = self.has_unsaved_changes(cx);
        let creator_line = self.draft.as_ref().map(|d| {
            let who = d.creator.as_ref().map_or("Someone", |c| c.login.as_str());
            let when = time::ago(&d.created_at, time::now());
            if when.is_empty() { format!("Created by {who}") } else { format!("Created by {who} {when}") }
        });
        let assignees: Vec<_> = self.draft.as_ref().map(|d| d.assignees.iter().cloned().collect()).unwrap_or_default();

        let head = hstack(8.)
            .flex_none()
            .px(px(16.))
            .py(px(12.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(octicon(Octicon::IssueDraft, p.fg_muted))
            .child(div().flex_1().min_w_0().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child("Draft issue"))
            .child(
                icon_button("close-draft-panel", Octicon::X, "Close draft panel", p)
                    .on_click(cx.listener(|this, _, window, cx| this.request_close(window, cx))),
            );

        let body_section: AnyElement = if !self.loaded && self.draft.is_none() {
            div().py(px(24.)).flex().justify_center().child(Spinner::new()).into_any_element()
        } else if !self.can_update {
            let html = self
                .draft
                .as_ref()
                .map(|d| if !d.body_html.is_empty() { d.body_html.clone() } else { markdown_preview_html(&d.body) });
            let blocks = html.map(|h| render::html::parse(&h)).unwrap_or_default();
            let view = cx.weak_entity();
            let on_fold: OnFold = Rc::new(move |fold, _, cx| {
                let _ = view.update(cx, |this, cx| {
                    if !this.folds.remove(&fold) {
                        this.folds.insert(fold);
                    }
                    cx.notify();
                });
            });
            vstack(8.)
                .children(blocks.iter().enumerate().map(|(i, b)| {
                    Draw::new(self.account, 1, &self.folds, on_fold.clone(), 440.).at(i, i as u64).block(
                        b,
                        Some(window),
                        cx,
                    )
                }))
                .into_any_element()
        } else {
            let tab = |id: &'static str, label: &'static str, is_preview: bool| {
                let on = self.preview == is_preview;
                div()
                    .id(id)
                    .role(Role::Tab)
                    .aria_label(label)
                    .aria_selected(on)
                    .px(px(12.))
                    .py(px(6.))
                    .rounded_t(px(6.))
                    .cursor_pointer()
                    .text_size(px(12.))
                    .text_color(color(if on { p.fg_default } else { p.fg_muted }))
                    .when(on, |d| {
                        d.bg(color(p.bg_default))
                            .border_t_1()
                            .border_x_1()
                            .border_color(color(p.border_default))
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.preview = is_preview;
                        cx.notify();
                    }))
                    .child(label)
            };
            let editor_body: AnyElement = if self.preview {
                let blocks = render::html::parse(&self.preview_html(cx));
                let view = cx.weak_entity();
                let on_fold: OnFold = Rc::new(move |fold, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        if !this.folds.remove(&fold) {
                            this.folds.insert(fold);
                        }
                        cx.notify();
                    });
                });
                vstack(8.)
                    .p(px(12.))
                    .min_h(px(160.))
                    .rounded_b(px(6.))
                    .border_1()
                    .border_color(color(p.border_default))
                    .children(blocks.iter().enumerate().map(|(i, b)| {
                        Draw::new(self.account, 1, &self.folds, on_fold.clone(), 420.).at(i, i as u64).block(
                            b,
                            Some(window),
                            cx,
                        )
                    }))
                    .into_any_element()
            } else {
                div().w_full().child(self.body_editor.clone()).into_any_element()
            };
            vstack(0.)
                .w_full()
                .child(hstack(4.).child(tab("draft-write", "Write", false)).child(tab(
                    "draft-preview",
                    "Preview",
                    true,
                )))
                .child(editor_body)
                .into_any_element()
        };

        let footer = self.can_update.then(|| {
            let convert_btn = Button::new("draft-convert")
                .small()
                .icon(Octicon::IssueOpened)
                .label("Convert to issue…")
                .on_click(cx.listener(|this, _, window, cx| this.open_convert_picker(window, cx)));
            let picker_el = self.repo_picker.as_ref().map(|pk| {
                deferred(anchored().anchor(Anchor::BottomLeft).snap_to_window_with_margin(px(8.)).child(pk.clone()))
                    .with_priority(3)
            });
            vstack(8.).flex_none().p(px(16.)).border_t_1().border_color(color(p.border_muted)).child(
                hstack(8.)
                    .child(
                        Button::new("draft-save")
                            .primary()
                            .small()
                            .label("Save")
                            .disabled(!dirty)
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    )
                    .child(div().relative().child(convert_btn).children(picker_el))
                    .child(div().flex_1())
                    .child(Button::new("draft-archive").small().ghost().label("Archive").on_click(cx.listener(
                        |this, _, _, cx| {
                            cx.emit(DraftPanelEvent::Act(ProjectChange::Archive { item: this.item_id.clone() }));
                            cx.emit(DraftPanelEvent::Close);
                        },
                    )))
                    .child(
                        Button::new("draft-delete")
                            .small()
                            .danger()
                            .label("Delete")
                            .on_click(cx.listener(|this, _, window, cx| this.confirm_delete(window, cx))),
                    ),
            )
        });

        vstack(0.)
            .id("draft-panel")
            .key_context("DraftPanel")
            .track_focus(&self.focus)
            .occlude()
            .w(px(480.))
            .h_full()
            .bg(color(p.bg_default))
            .border_l_1()
            .border_color(color(p.border_default))
            .shadow_lg()
            .on_action(cx.listener(|this, _: &SaveDraft, _, cx| this.save(cx)))
            .on_action(cx.listener(|this, _: &CloseDraft, window, cx| this.request_close(window, cx)))
            .child(head)
            .child(
                vstack(12.)
                    .id("draft-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(16.))
                    .child(if self.can_update {
                        Input::new(&self.title_input).aria_label("Draft title").into_any_element()
                    } else {
                        div()
                            .text_size(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.saved_title.clone())
                            .into_any_element()
                    })
                    .children(
                        creator_line.map(|line| div().text_size(px(12.)).text_color(color(p.fg_muted)).child(line)),
                    )
                    .when(!assignees.is_empty(), |d| {
                        d.child(
                            hstack(6.)
                                .flex_wrap()
                                .child(strong("Assignees").text_size(px(12.)).text_color(color(p.fg_muted)))
                                .children(assignees.iter().map(|u| {
                                    hstack(4.)
                                        .child(avatar(self.account, &u.avatar_url, 18., cx))
                                        .child(div().text_size(px(12.)).child(u.login.clone()))
                                })),
                        )
                    })
                    .child(body_section),
            )
            .children(footer)
    }
}
