//! Drawing the page: header, tabs, conversation and sidebar.

use std::rc::Rc;

use gpui_kit::{prelude::*, *};
use store::{ItemState, OutboxEntry, OutboxState};
use sync::{Edit, Remark};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, DropdownMenu, Input, Octicon, Palette, PopupMenuItem, Scrollbar,
    TextBetween, badge, color, keep_selection, octicon, time,
};

use super::{
    At, CheckoutPull, Entry, NEW_SIDE, NextTab, PickAssignees, PickLabels, PickMilestone, PickReviewers, PreviousTab,
    Refresh, Row, Send, SubIssueMode, Tab, Target, ThreadPage,
    model::{Note, Outcome, Piece, Post, REACTIONS, Tone, short},
    side::{PickerKind, SIDE_GAP, SIDEBAR, has_sidebar},
};
use crate::{
    Route, avatar,
    bits::{
        PAGE, counter, diff_colors, gutter, hstack, icon_button, label_chip, line_counts, login, page_column,
        page_room, page_row, person, shown_text, strong, tag, vstack,
    },
    content::{Draw, OnFold, PART},
    hub, open_link,
};

/// Space left of the comments, for pictures.
const GUTTER: f32 = 56.;
/// Lines of code shown above a comment on them.
const HUNK_LINES: usize = 6;

fn role_name(role: &str) -> Option<&'static str> {
    Some(match role {
        "OWNER" => "Owner",
        "MEMBER" => "Member",
        "COLLABORATOR" => "Collaborator",
        "CONTRIBUTOR" => "Contributor",
        "FIRST_TIME_CONTRIBUTOR" | "FIRST_TIMER" => "First-time contributor",
        _ => return None,
    })
}

fn state_name(state: ItemState) -> &'static str {
    match state {
        ItemState::Open => "Open",
        ItemState::Draft => "Draft",
        ItemState::Merged => "Merged",
        ItemState::Closed | ItemState::NotPlanned => "Closed",
        ItemState::Unknown => "",
    }
}

fn state_background(state: ItemState, is_pull: bool, p: &Palette) -> u32 {
    match state {
        ItemState::Open => p.bg_open_emphasis,
        ItemState::Merged => p.bg_done_emphasis,
        ItemState::Closed if is_pull => p.bg_closed_emphasis,
        ItemState::Closed => p.bg_done_emphasis,
        _ => p.bg_draft_emphasis,
    }
}

impl ThreadPage {
    fn post(&self, at: At) -> &Post {
        match at {
            At::Entry(i) => match &self.model.entries[i] {
                Entry::Post(post) => post,
                _ => unreachable!("rows point at posts"),
            },
            At::Reply(t, n) => &self.model.threads[t].posts[n],
        }
    }

    /// How far a post is from the left, and how much room its text has.
    fn place(&self, at: At, width: f32) -> (f32, f32) {
        match at {
            At::Entry(_) => (GUTTER, width - GUTTER - 34.),
            At::Reply(..) => (self.thread_left(), (width - self.thread_left() - 34.).min(self.thread_width())),
        }
    }

    /// Threads are indented in the conversation, and almost at the edge in a diff.
    fn thread_left(&self) -> f32 {
        if self.tab == Tab::Files { 16. } else { GUTTER + 40. }
    }

    fn thread_width(&self) -> f32 {
        if self.tab == Tab::Files { 760. } else { PAGE }
    }

    fn row(&self, index: usize, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.rows.get(index).copied() else { return div().into_any_element() };
        let p = cx.palette();
        let content = match row {
            Row::Head(at) => self.head(at, cx),
            Row::Block(at, block) => self.block(index, at, block, width, window, cx),
            Row::Editor(at) => self.editor(at, width, cx),
            Row::Foot(at) => self.foot(at, width, cx),
            Row::Note(i) => self.note(i, cx),
            Row::Commit(i) => self.commit(i, cx),
            Row::ThreadHead(t) => self.thread_head(t, cx),
            Row::Hunk(t) => self.hunk(t, cx),
            Row::ThreadFoot(t) => self.thread_foot(t, cx),
            Row::SubIssues => self.sub_issues_box(cx),
            Row::Merge => div().pl(px(GUTTER)).pt(px(24.)).child(self.merge_box(cx)).into_any_element(),
            Row::Composer => self.comment_box(cx),
        };
        // The line that ties the timeline together, behind everything.
        let line = !matches!(row, Row::Composer) && index > 0;
        let beside = if has_sidebar(window) { px(SIDEBAR + SIDE_GAP) } else { px(0.) };
        div()
            .id(("row", index))
            .w_full()
            .child(
                page_column(window)
                    .pr(gutter(window) + beside)
                    .relative()
                    // Without this a child's margin leaks out of the row.
                    .flex()
                    .flex_col()
                    .when(line, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left(gutter(window) + px(GUTTER + 15.))
                                .w(px(2.))
                                .bg(color(p.border_muted)),
                        )
                    })
                    .child(div().relative().w_full().child(content)),
            )
            .into_any_element()
    }

    pub(super) fn head(&self, at: At, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let post = self.post(at);
        let account = self.subject.account;
        let mine = post.user.id == account;
        let author = self.model.author().is_some_and(|a| a.id == post.user.id);
        let entry = matches!(at, At::Entry(_));
        let url = post.url.clone();
        let when = div()
            .id("when")
            .role(Role::Button)
            .aria_label("Copy link")
            .text_color(color(p.fg_muted))
            .cursor_pointer()
            .hover(|s| s.text_color(color(p.fg_link)))
            .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(url.clone())))
            .tooltip(|window, cx| ui::Tooltip::new("Copy link").build(window, cx))
            .child(match post.when.as_str() {
                "" => String::new(),
                when => time::ago(when, time::now()),
            });
        let name = hstack(6.)
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .child(login(self.subject.account, &post.user.login))
            .child(when)
            .when(post.edited, |d| d.child(div().text_color(color(p.fg_muted)).child("· edited")));
        let bar = hstack(8.)
            .w_full()
            .min_h(px(38.))
            .child(name)
            .when(author && entry && at != At::Entry(0), |d| d.child(tag("Author", p.fg_muted, p.border_default)))
            .children(role_name(&post.role).map(|name| tag(name, p.fg_muted, p.border_default)))
            .children(post.on.is_some().then(|| self.post_menu(at, cx)));
        let border = if mine { p.border_accent_muted } else { p.border_default };
        if !entry {
            return div()
                .pl(px(self.thread_left()))
                .child(
                    hstack(8.)
                        .w_full()
                        .max_w(px(self.thread_width()))
                        .px(px(16.))
                        .pt(px(8.))
                        .bg(color(p.bg_default))
                        .border_l_1()
                        .border_r_1()
                        .border_color(color(p.border_default))
                        .child(avatar(account, &post.user.avatar_url, 24., cx))
                        .child(bar),
                )
                .into_any_element();
        }
        div()
            .flex()
            .pt(px(if at == At::Entry(0) { 24. } else { 16. }))
            .child(div().w(px(GUTTER)).flex_none().child(avatar(account, &post.user.avatar_url, 40., cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .rounded_t(px(6.))
                    // The accent color is see-through, and the timeline runs behind it.
                    .bg(color(p.bg_default))
                    .child(
                        div()
                            .pl(px(16.))
                            .pr(px(6.))
                            .rounded_t(px(6.))
                            .border_1()
                            .border_color(color(border))
                            .bg(color(if mine { p.bg_accent_muted } else { p.bg_muted }))
                            .child(bar),
                    ),
            )
            .into_any_element()
    }

    fn post_menu(&self, at: At, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let post = self.post(at);
        let Some(on) = post.on else { return div().into_any_element() };
        let mine = post.user.id == self.subject.account;
        let can_edit = mine || self.can_write();
        let (view, source, url) = (cx.weak_entity(), post.source.clone(), post.url.clone());
        let react = {
            let (view, mine) = (view.clone(), post.mine.clone());
            Button::new(("react", post.key))
                .ghost()
                .small()
                .icon(Octicon::Smiley)
                .tooltip("Add a reaction")
                .dropdown_menu(move |mut menu, _, _| {
                    for (content, emoji, _) in REACTIONS {
                        let view = view.clone();
                        menu = menu.item(PopupMenuItem::new(emoji).checked(mine.contains(&content)).on_click(
                            move |_, _, cx| {
                                let _ = view.update(cx, |this, cx| this.react(on, content, cx));
                            },
                        ));
                    }
                    menu
                })
        };
        let more = Button::new(("more", post.key))
            .ghost()
            .small()
            .icon(Octicon::KebabHorizontal)
            .tooltip("More")
            .dropdown_menu(move |menu, _, _| {
                let copy = |label: &'static str, text: String| {
                    PopupMenuItem::new(label)
                        .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())))
                };
                let quote: String = source.lines().map(|l| format!("> {l}\n")).collect();
                let menu = menu.item(copy("Copy link", url.clone())).item(copy("Copy Markdown", source.clone())).item(
                    PopupMenuItem::new("Quote reply").on_click({
                        let view = view.clone();
                        move |_, window, cx| {
                            let quote = format!("{quote}\n");
                            let _ = view.update(cx, |this, cx| this.quote(&quote, window, cx));
                        }
                    }),
                );
                if !can_edit {
                    return menu;
                }
                let (edit, delete, source) = (view.clone(), view.clone(), source.clone());
                let menu = menu.separator().item(PopupMenuItem::new("Edit").on_click(move |_, window, cx| {
                    let _ = edit.update(cx, |this, cx| this.write(Target::Edit(on), &source, window, cx));
                }));
                if on == Remark::Description {
                    return menu;
                }
                menu.item(PopupMenuItem::new("Delete").danger().on_click(move |_, window, cx| {
                    let _ = delete.update(cx, |this, cx| this.confirm_delete(on, window, cx));
                }))
            });
        hstack(0.).flex_none().text_color(color(p.fg_muted)).child(react).child(more).into_any_element()
    }

    /// The sides of a comment's box.
    fn body_box(&self, at: At, cx: &App) -> Div {
        let p = cx.palette();
        let mine = self.post(at).user.id == self.subject.account && matches!(at, At::Entry(_));
        div()
            .w_full()
            .when(matches!(at, At::Reply(..)), |d| d.max_w(px(self.thread_width())))
            .px(px(16.))
            .bg(color(p.bg_default))
            .border_l_1()
            .border_r_1()
            .border_color(color(if mine { p.border_accent_muted } else { p.border_default }))
    }

    /// The text of a drawn block that lies strictly between two places, for copying.
    pub(super) fn block_text(
        &self,
        index: usize,
        at: At,
        block: usize,
        from: u64,
        to: u64,
        cx: &App,
    ) -> Vec<SharedString> {
        let post = self.post(at);
        let Some(content) = post.blocks.get(block) else { return vec![] };
        let place = index as u64 | NEW_SIDE >> PART;
        let draw = Draw::new(self.subject.account, post.key, &self.folds, Rc::new(|_, _, _| {}), 0.);
        let texts = draw.at(block, place).texts(content, cx).into_iter();
        texts.filter(|(order, _)| from < *order && *order < to).map(|(_, text)| text).collect()
    }

    pub(super) fn block(
        &self,
        index: usize,
        at: At,
        block: usize,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let post = self.post(at);
        let (left, room) = self.place(at, width);
        let view = cx.weak_entity();
        let on_fold: OnFold = Rc::new(move |fold, _, cx| {
            let _ = view.update(cx, |this, cx| {
                if !this.folds.remove(&fold) {
                    this.folds.insert(fold);
                }
                this.list.remeasure();
                cx.notify();
            });
        });
        let mut draw = Draw::new(self.subject.account, post.key, &self.folds, on_fold, room)
            .at(block, index as u64 | NEW_SIDE >> PART);
        let entry = matches!(at, At::Entry(_));
        let top = if block == 0 && entry { 16. } else { 0. };
        // The row below adds the rest: rounded corners need some height.
        let bottom = if entry && block + 1 == post.blocks.len() { 10. } else { 16. };
        let content = draw.block(&post.blocks[block], Some(window), cx);
        div()
            .pl(px(left))
            .child(
                self.body_box(at, cx)
                    .pt(px(top))
                    .pb(px(bottom))
                    .flex()
                    .flex_col()
                    // Ids in the content only differ inside one block.
                    .child(div().id(("post", post.key)).w_full().child(content))
                    .children(self.suggestion_foot(at, block, cx)),
            )
            .into_any_element()
    }

    pub(super) fn editor(&self, at: At, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let Some(writing) = &self.writing else { return div().into_any_element() };
        let (left, _) = self.place(at, width);
        let field = vstack(8.).py(px(12.)).child(writing.editor.clone()).child(self.writing_buttons("Save", cx));
        let boxed = self.body_box(at, cx).child(field);
        let boxed = if matches!(at, At::Entry(_)) { boxed.border_b_1().rounded_b(px(6.)) } else { boxed };
        div().pl(px(left)).child(boxed).into_any_element()
    }

    fn writing_buttons(&self, send: &'static str, cx: &mut Context<Self>) -> Div {
        hstack(8.)
            .justify_end()
            .child(
                Button::new("cancel")
                    .label("Cancel")
                    .on_click(cx.listener(|this, _, window, cx| this.finish_writing(false, window, cx))),
            )
            .child(
                Button::new("send")
                    .primary()
                    .label(send)
                    .on_click(cx.listener(|this, _, window, cx| this.finish_writing(true, window, cx))),
            )
    }

    /// The button that commits a suggested change.
    fn suggestion_foot(&self, at: At, block: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let post = self.post(at);
        let suggestion = self.model.suggestion(post, block)?;
        let busy = self.model.committing.contains(&suggestion.comment);
        let button = Button::new(("commit-suggestion", block))
            .small()
            .label(if busy { "Committing…" } else { "Commit suggestion" })
            .disabled(busy)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.confirm_suggestion(suggestion.clone(), window, cx);
            }));
        Some(hstack(8.).pt(px(8.)).justify_end().child(button).into_any_element())
    }

    /// Reactions, and what became of a comment that isn't on GitHub yet.
    pub(super) fn foot(&self, at: At, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let post = self.post(at);
        let (left, _) = self.place(at, width);
        let entry = matches!(at, At::Entry(_));
        let mut reactions = vec![];
        for (content, emoji, count) in REACTIONS {
            let (n, Some(on)) = (count(&post.reactions), post.on) else { continue };
            if n == 0 {
                continue;
            }
            let mine = post.mine.contains(&content);
            reactions.push(
                hstack(4.)
                    .id(content)
                    .role(Role::Button)
                    .aria_label(format!("{content}: {n}{}", if mine { ", including you" } else { "" }))
                    .h(px(26.))
                    .px(px(8.))
                    .rounded_full()
                    .border_1()
                    .border_color(color(if mine { p.border_accent_emphasis } else { p.border_default }))
                    .when(mine, |d| d.bg(color(p.bg_accent_muted)).text_color(color(p.fg_accent)))
                    .text_size(px(12.))
                    .cursor_pointer()
                    .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                    .on_click(cx.listener(move |this, _, _, cx| this.react(on, content, cx)))
                    .child(emoji)
                    .child(n.to_string()),
            );
        }
        let empty = post.blocks.is_empty() && post.waiting.is_none();
        let none =
            empty.then(|| div().py(px(16.)).italic().text_color(color(p.fg_muted)).child("No description provided."));
        let waiting = post.waiting.as_ref().map(|entry| self.waiting(entry, cx));
        let some = !reactions.is_empty();
        let boxed = self
            .body_box(at, cx)
            .children(none)
            .when(some, |d| {
                d.child(hstack(8.).pt(px(if entry { 6. } else { 0. })).pb(px(16.)).flex_wrap().children(reactions))
            })
            .children(waiting)
            .map(|d| match entry {
                true => d.min_h(px(7.)).border_b_1().rounded_b(px(6.)),
                false => d,
            });
        div().id(("foot", post.key)).pl(px(left)).child(boxed).into_any_element()
    }

    fn waiting(&self, entry: &OutboxEntry, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        if entry.state != OutboxState::Failed {
            return hstack(6.)
                .pb(px(12.))
                .text_size(px(12.))
                .text_color(color(p.fg_muted))
                .child(octicon(Octicon::Clock, p.fg_muted).size(px(12.)))
                .child("Not on GitHub yet")
                .into_any_element();
        }
        self.refusal("Not sent", entry, cx).mb(px(16.)).into_any_element()
    }

    /// An edit that didn't go through, with a way out.
    fn refusal(&self, what: &'static str, entry: &OutboxEntry, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let why = crate::refused::why(entry.error.as_deref().unwrap_or_default());
        let (again, away) = (entry.clone(), entry.clone());
        hstack(12.)
            .px(px(12.))
            .py(px(8.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_danger_muted))
            .bg(color(p.bg_danger_muted))
            .child(octicon(Octicon::Alert, p.fg_danger))
            .child(div().flex_1().min_w_0().child(format!("{what}: {why}.")))
            .child(
                Button::new(("retry", entry.id as u64))
                    .small()
                    .label("Try again")
                    .on_click(cx.listener(move |this, _, _, cx| this.retry(&again, cx))),
            )
            .child(
                Button::new(("discard", entry.id as u64))
                    .small()
                    .label("Discard")
                    .on_click(cx.listener(move |this, _, _, cx| this.discard(&away, cx))),
            )
    }

    fn pieces(&self, pieces: &[Piece], cx: &App) -> Vec<AnyElement> {
        let p = cx.palette();
        let account = self.subject.account;
        pieces
            .iter()
            .enumerate()
            .map(|(i, piece)| match piece {
                Piece::Text(text) => div().text_color(color(p.fg_muted)).child(text.clone()).into_any_element(),
                Piece::Strong(text) => strong(text.clone()).flex_shrink(1.).min_w_0().into_any_element(),
                Piece::Struck(text) => {
                    div().line_through().text_color(color(p.fg_muted)).child(text.clone()).into_any_element()
                }
                Piece::Label(label) => label_chip(label, p).into_any_element(),
                Piece::Link { text, url } => {
                    let url = url.clone();
                    div()
                        .id(("link", i))
                        .role(Role::Link)
                        .min_w_0()
                        .cursor_pointer()
                        .text_color(color(p.fg_default))
                        .font_weight(FontWeight::MEDIUM)
                        .hover(|s| s.text_color(color(p.fg_link)))
                        .on_click(move |e, _, cx| open_link(account, &url, e.modifiers().platform, cx))
                        .child(text.clone())
                        .into_any_element()
                }
            })
            .collect()
    }

    fn note(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Entry::Note(Note { icon, tone, user, text, when, .. }) = &self.model.entries[index] else {
            return div().into_any_element();
        };
        let p = cx.palette();
        let (tint, background) = match tone {
            Tone::Plain => (p.fg_muted, p.timeline_badge_bg),
            Tone::Good => (p.fg_on_emphasis, p.bg_success_emphasis),
            Tone::Bad => (p.fg_on_emphasis, p.bg_danger_emphasis),
            Tone::Done => (p.fg_on_emphasis, p.bg_done_emphasis),
        };
        div()
            .pl(px(GUTTER))
            .pt(px(16.))
            .flex()
            .gap(px(8.))
            .child(
                // The ring cuts the timeline's line off around the badge.
                div()
                    .rounded_full()
                    .border_2()
                    .m(px(-2.))
                    .border_color(color(p.bg_default))
                    .child(badge(*icon, tint, background)),
            )
            .child(
                hstack(5.)
                    .flex_1()
                    .min_w_0()
                    .min_h(px(32.))
                    .flex_wrap()
                    .children(user.as_ref().map(|user| person(self.subject.account, user, cx)))
                    .children(self.pieces(text, cx))
                    .child(div().text_color(color(p.fg_muted)).child(time::ago(when, time::now()))),
            )
            .into_any_element()
    }

    fn commit(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Entry::Commit { sha, title, author, when } = &self.model.entries[index] else {
            return div().into_any_element();
        };
        let p = cx.palette();
        let url = format!("https://github.com/{}/commit/{sha}", self.subject.repo);
        let account = self.subject.account;
        div()
            .pl(px(GUTTER + 8.))
            .pt(px(8.))
            .child(
                hstack(8.)
                    .min_h(px(24.))
                    .child(div().bg(color(p.bg_default)).py(px(2.)).child(octicon(Octicon::GitCommit, p.fg_muted)))
                    .child(
                        div()
                            .id("commit")
                            .role(Role::Link)
                            .aria_label(title.clone())
                            .ml(px(8.))
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .cursor_pointer()
                            .text_color(color(p.fg_muted))
                            .hover(|s| s.text_color(color(p.fg_link)))
                            .on_click(move |e, _, cx| open_link(account, &url, e.modifiers().platform, cx))
                            .child(title.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(12.))
                            .text_color(color(p.fg_muted))
                            .child(format!("{author}, {}", time::ago(when, time::now()))),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(12.))
                            .font_family(cx.look().code_font.clone())
                            .text_color(color(p.fg_muted))
                            .child(short(sha).to_string()),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn thread_head(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let thread = &self.model.threads[index];
        let root = thread.root;
        let shown = !thread.resolved || self.unfolded.contains(&root);
        let place = match thread.line {
            Some(line) => format!("{}:{line}", thread.path),
            None => thread.path.clone(),
        };
        let toggle = thread.resolved.then(|| {
            Button::new("toggle").ghost().small().label(if shown { "Hide resolved" } else { "Show resolved" }).on_click(
                cx.listener(move |this, _, _, cx| {
                    if !this.unfolded.remove(&root) {
                        this.unfolded.insert(root);
                    }
                    this.arrange(cx);
                }),
            )
        });
        div()
            .pl(px(self.thread_left()))
            .pt(px(if self.tab == Tab::Files { 12. } else { 16. }))
            .child(
                hstack(8.)
                    .w_full()
                    .max_w(px(self.thread_width()))
                    .min_h(px(38.))
                    .px(px(12.))
                    .bg(color(p.bg_muted))
                    .border_1()
                    .border_color(color(p.border_default))
                    .map(|d| if shown { d.rounded_t(px(6.)) } else { d.rounded(px(6.)) })
                    .child(
                        div()
                            .id("place")
                            .role(Role::Link)
                            .aria_label(place.clone())
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .cursor_pointer()
                            .font_family(cx.look().code_font.clone())
                            .text_size(px(12.))
                            .hover(|s| s.text_color(color(p.fg_link)))
                            .on_click(cx.listener(move |this, _, window, cx| this.go_to_line(index, window, cx)))
                            .child(place),
                    )
                    .when(thread.outdated, |d| d.child(tag("Outdated", p.fg_attention, p.border_attention_muted)))
                    .children(toggle),
            )
            .into_any_element()
    }

    fn hunk(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let look = cx.look();
        let hunk = &self.model.threads[index].hunk;
        let from = hunk.rows.len().saturating_sub(HUNK_LINES);
        let number = |n: Option<u32>, background: u32| {
            div()
                .w(px(44.))
                .flex_none()
                .px(px(8.))
                .text_right()
                .bg(color(background))
                .text_color(color(p.fg_muted))
                .child(n.map(|n| n.to_string()).unwrap_or_default())
        };
        let lines = (from..hunk.rows.len()).map(|i| {
            let row = &hunk.rows[i];
            let (background, side) = diff_colors(row.kind, p);
            let sign = match row.kind {
                render::diff::RowKind::Added => "+",
                render::diff::RowKind::Removed => "−",
                _ => "",
            };
            div()
                .flex()
                .w_full()
                .h(look.code_size * 1.6)
                .overflow_hidden()
                .whitespace_nowrap()
                .bg(color(background))
                .child(number(row.old, side))
                .child(number(row.new, side))
                .child(div().w(px(18.)).flex_none().text_center().child(sign))
                .child(div().flex_1().min_w_0().child(shown_text(hunk, i)))
        });
        div()
            .pl(px(GUTTER + 40.))
            .child(
                div()
                    .w_full()
                    .border_l_1()
                    .border_r_1()
                    .border_b_1()
                    .border_color(color(p.border_default))
                    .font_family(look.code_font.clone())
                    .text_size(look.code_size)
                    .line_height(look.code_size * 1.6)
                    .children(lines),
            )
            .into_any_element()
    }

    pub(super) fn thread_foot(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let thread = &self.model.threads[index];
        let root = thread.root;
        let writing = self.writing.as_ref().filter(|w| w.on == Target::Reply(root));
        let resolve = thread.id.clone().filter(|_| thread.can_resolve).map(|id| {
            let resolved = !thread.resolved;
            Button::new("resolve").label(if resolved { "Resolve conversation" } else { "Unresolve" }).on_click(
                cx.listener(move |this, _, _, cx| this.act(Edit::Resolve { thread: id.clone(), resolved }, cx)),
            )
        });
        let body = match writing {
            Some(writing) => {
                vstack(8.).child(writing.editor.clone()).child(self.writing_buttons("Reply", cx)).children(resolve)
            }
            None => hstack(8.)
                .child(
                    div()
                        .id("reply")
                        .role(Role::Button)
                        .aria_label("Reply")
                        .flex_1()
                        .h(px(32.))
                        .px(px(12.))
                        .flex()
                        .items_center()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(color(p.border_default))
                        .text_color(color(p.fg_muted))
                        .cursor_text()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.write(Target::Reply(root), "", window, cx);
                        }))
                        .child("Reply…"),
                )
                .children(resolve),
        };
        div()
            .pl(px(self.thread_left()))
            .child(
                div()
                    .w_full()
                    .max_w(px(self.thread_width()))
                    .p(px(12.))
                    .bg(color(p.bg_muted))
                    .border_1()
                    .border_color(color(p.border_default))
                    .rounded_b(px(6.))
                    .child(body),
            )
            .into_any_element()
    }

    fn sub_issues_box(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let account = self.subject.account;
        let editable = self.can_edit_meta(cx);
        let subs = &self.model.sub_issues;
        let (completed, total) = match self.model.issue.as_ref().and_then(|i| i.sub_issues_summary.as_ref()) {
            Some(s) if s.total > 0 => (s.completed, s.total),
            _ => {
                let done = subs.iter().filter(|i| !i.is_open()).count() as u64;
                (done, subs.len() as u64)
            }
        };
        let pct = if total == 0 { 0.0 } else { completed as f32 / total as f32 };
        let header = hstack(8.)
            .px(px(14.))
            .py(px(10.))
            .bg(color(p.bg_muted))
            .when(!subs.is_empty() || self.sub_issue_mode.is_some(), |d| {
                d.border_b_1().border_color(color(p.border_muted))
            })
            .child(octicon(Octicon::IssueTracks, p.fg_muted))
            .child(strong("Sub-issues"))
            .when(total > 0, |d| {
                d.child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(format!("{completed} of {total}")))
                    .child(
                        div()
                            .w(px(64.))
                            .h(px(6.))
                            .rounded_full()
                            .bg(color(p.bg_neutral_muted))
                            .overflow_hidden()
                            .child(div().h_full().w(relative(pct)).bg(color(p.bg_done_emphasis))),
                    )
            })
            .child(div().flex_1())
            .when(editable, |d| {
                d.child(
                    Button::new("add-existing-sub")
                        .ghost()
                        .small()
                        .label("Add existing")
                        .on_click(cx.listener(|this, _, window, cx| this.start_add_sub_issue(false, window, cx))),
                )
                .child(
                    Button::new("create-new-sub")
                        .ghost()
                        .small()
                        .icon(Octicon::Plus)
                        .label("Create sub-issue")
                        .on_click(cx.listener(|this, _, window, cx| this.start_add_sub_issue(true, window, cx))),
                )
            });

        let rows: Vec<AnyElement> = subs
            .iter()
            .enumerate()
            .map(|(i, sub)| {
                let state = if sub.is_open() {
                    ItemState::Open
                } else if sub.state_reason.as_deref() == Some("not_planned") {
                    ItemState::NotPlanned
                } else {
                    ItemState::Closed
                };
                let (glyph, tint) = super::state_icon(false, state, p);
                let repo = sub.repo_full_name().unwrap_or(&self.subject.repo).to_string();
                let number = sub.number;
                let sub_id = sub.id;
                let label = if sub.title.is_empty() { format!("#{number}") } else { sub.title.clone() };
                hstack(8.)
                    .id(("sub-issue", i))
                    .px(px(14.))
                    .py(px(8.))
                    .when(i > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
                    .child(octicon(glyph, tint))
                    .child(
                        div()
                            .id(("sub-open", i))
                            .role(Role::Link)
                            .aria_label(label.clone())
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .cursor_pointer()
                            .hover(|s| s.text_color(color(p.fg_link)))
                            .on_click(move |e, _, cx| {
                                let route = Route::Issue { repo: repo.clone(), number };
                                hub(cx).clone().update(cx, |h, cx| h.open(account, route, e.modifiers().platform, cx));
                            })
                            .child(label),
                    )
                    .when(number > 0, |d| {
                        d.child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(format!("#{number}")))
                    })
                    .when(editable && sub_id > 0, |d| {
                        d.child(icon_button(("rm-sub", i), Octicon::X, "Remove sub-issue", p).size(px(22.)).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.act(Edit::RemoveSubIssue { id: sub_id }, cx);
                            }),
                        ))
                    })
                    .into_any_element()
            })
            .collect();

        let input_row = self.sub_issue_mode.as_ref().map(|mode| {
            let (input, action_label) = match mode {
                SubIssueMode::AddExisting(input) => (input, "Add"),
                SubIssueMode::CreateNew(input) => (input, "Create"),
            };
            vstack(6.)
                .p(px(12.))
                .when(!rows.is_empty(), |d| d.border_t_1().border_color(color(p.border_muted)))
                .child(
                    hstack(8.)
                        .child(div().flex_1().child(Input::new(input)))
                        .child(
                            Button::new("submit-sub")
                                .primary()
                                .small()
                                .label(action_label)
                                .on_click(cx.listener(|this, _, window, cx| this.submit_sub_issue(window, cx))),
                        )
                        .child(
                            Button::new("cancel-sub")
                                .small()
                                .label("Cancel")
                                .on_click(cx.listener(|this, _, window, cx| this.cancel_sub_issue(window, cx))),
                        ),
                )
                .children(
                    self.sub_issue_error
                        .as_ref()
                        .map(|err| div().text_size(px(12.)).text_color(color(p.fg_danger)).child(err.clone())),
                )
        });

        div()
            .pl(px(GUTTER))
            .pt(px(16.))
            .child(
                vstack(0.)
                    .w_full()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(color(p.border_default))
                    .bg(color(p.bg_default))
                    .overflow_hidden()
                    .child(header)
                    .children(rows)
                    .children(input_row),
            )
            .into_any_element()
    }

    fn comment_box(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let me = self.me(cx);
        let state = self.model.state();
        let empty = self.composer.read(cx).value(cx).trim().is_empty();
        let is_pull = self.subject.is_pull;
        let can_close = self.can_change(cx) && state != ItemState::Merged;
        let open = matches!(state, ItemState::Open | ItemState::Draft);
        let label = match (open, is_pull, empty) {
            (false, _, true) => "Reopen",
            (false, _, false) => "Reopen with comment",
            (_, _, false) => "Close with comment",
            (_, true, _) => "Close pull request",
            (_, false, _) => "Close issue",
        };
        let close = Button::new("close").label(label).on_click(cx.listener(move |this, _, window, cx| {
            let reason = (open && !is_pull).then(|| "completed".to_string());
            this.comment(Some(Edit::State { open: !open, reason }), window, cx);
        }));
        let not_planned = (open && !is_pull).then(|| {
            Button::new("not-planned").label("Close as not planned").on_click(cx.listener(|this, _, window, cx| {
                let edit = Edit::State { open: false, reason: Some("not_planned".into()) };
                this.comment(Some(edit), window, cx);
            }))
        });
        let buttons = hstack(8.).justify_end().when(can_close, |d| d.children(not_planned).child(close)).child(
            Button::new("comment")
                .primary()
                .label("Comment")
                .disabled(empty)
                .on_click(cx.listener(|this, _, window, cx| this.comment(None, window, cx))),
        );
        div()
            .flex()
            .pt(px(24.))
            .pb(px(48.))
            .child(div().w(px(GUTTER)).flex_none().child(avatar(self.subject.account, &me.avatar_url, 40., cx)))
            .child(
                vstack(12.)
                    .flex_1()
                    .min_w_0()
                    .p(px(12.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(color(p.border_default))
                    .child(self.composer.clone())
                    .child(buttons),
            )
            .into_any_element()
    }

    // Around the conversation

    fn header(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let state = self.model.state();
        let is_pull = self.subject.is_pull;
        let (icon, _) = super::state_icon(is_pull, state, p);
        let pill = (state != ItemState::Unknown).then(|| {
            hstack(4.)
                .flex_none()
                .h(px(28.))
                .px(px(10.))
                .rounded_full()
                .bg(color(state_background(state, is_pull, p)))
                .text_color(color(p.fg_on_emphasis))
                .font_weight(FontWeight::MEDIUM)
                .child(octicon(icon, p.fg_on_emphasis))
                .child(state_name(state))
        });
        let author = self.model.author().map(|a| a.login.clone()).unwrap_or_default();
        let meta = match (&self.model.pull, &self.model.issue) {
            (Some(pull), _) => {
                let branch = |name: &str| {
                    div()
                        .px(px(6.))
                        .rounded(px(6.))
                        .bg(color(p.bg_accent_muted))
                        .text_color(color(p.fg_link))
                        .font_family(cx.look().code_font.clone())
                        .text_size(px(12.))
                        .line_height(px(20.))
                        .truncate()
                        .child(name.to_string())
                };
                let commits = if pull.commits == 1 { "1 commit".into() } else { format!("{} commits", pull.commits) };
                let verb = if pull.is_merged() { "merged" } else { "wants to merge" };
                let who = match &pull.merged_by {
                    Some(by) if pull.is_merged() => by.login.clone(),
                    _ => author,
                };
                let can_edit_base = pull.is_open() && self.can_change(cx);
                let base_el: AnyElement = if can_edit_base {
                    hstack(4.)
                        .id("change-base-branch")
                        .role(Role::Button)
                        .aria_label(format!("Change base branch {}", pull.base.name))
                        .px(px(6.))
                        .rounded(px(6.))
                        .bg(color(p.bg_accent_muted))
                        .text_color(color(p.fg_link))
                        .font_family(cx.look().code_font.clone())
                        .text_size(px(12.))
                        .line_height(px(20.))
                        .cursor_pointer()
                        .hover(|s| s.opacity(0.85))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.open_picker(PickerKind::BaseBranch, window, cx)),
                        )
                        .child(pull.base.name.clone())
                        .child(octicon(Octicon::TriangleDown, p.fg_link).size(px(12.)))
                        .into_any_element()
                } else {
                    branch(&pull.base.name).into_any_element()
                };
                hstack(5.)
                    .child(login(self.subject.account, &who))
                    .child(div().flex_none().child(format!("{verb} {commits} into")))
                    .child(base_el)
                    .child("from")
                    .child(branch(pull.head.label.as_deref().unwrap_or(&pull.head.name)))
            }
            (_, Some(issue)) => {
                let comments =
                    if issue.comments == 1 { "1 comment".into() } else { format!("{} comments", issue.comments) };
                let when = time::ago(&issue.created_at, time::now());
                hstack(5.).child(login(self.subject.account, &author)).child(format!("opened this {when} · {comments}"))
            }
            _ => hstack(5.),
        };
        let title = match &self.new_title {
            Some(input) => hstack(8.)
                .child(div().flex_1().child(Input::new(input)))
                .child(
                    Button::new("save-title")
                        .primary()
                        .label("Save")
                        .on_click(cx.listener(|this, _, window, cx| this.finish_title(true, window, cx))),
                )
                .child(
                    Button::new("cancel-title")
                        .label("Cancel")
                        .on_click(cx.listener(|this, _, window, cx| this.finish_title(false, window, cx))),
                ),
            None => hstack(8.)
                .group("title")
                .text_size(px(24.))
                .line_height(px(32.))
                .child(
                    div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(self.model.title().to_string()),
                )
                .child(div().flex_none().text_color(color(p.fg_muted)).child(format!("#{}", self.subject.number)))
                .when(self.can_change(cx), |d| {
                    d.child(
                        icon_button("edit-title", Octicon::Pencil, "Edit title", p)
                            .invisible()
                            .group_hover("title", |s| s.visible())
                            .on_click(cx.listener(|this, _, window, cx| this.start_title(window, cx))),
                    )
                }),
        };
        let parent_row = (!is_pull).then(|| self.model.parent_issue.as_ref()).flatten().map(|parent| {
            let repo = parent.repo_full_name().unwrap_or(&self.subject.repo).to_string();
            let number = parent.number;
            let account = self.subject.account;
            let state = if parent.is_open() { ItemState::Open } else { ItemState::Closed };
            let (glyph, tint) = super::state_icon(false, state, p);
            hstack(6.)
                .id("parent-issue-link")
                .role(Role::Link)
                .aria_label(format!("Parent issue #{number} {}", parent.title))
                .text_size(px(12.))
                .text_color(color(p.fg_muted))
                .cursor_pointer()
                .hover(|s| s.text_color(color(p.fg_link)))
                .on_click(move |e, _, cx| {
                    let route = Route::Issue { repo: repo.clone(), number };
                    hub(cx).clone().update(cx, |h, cx| h.open(account, route, e.modifiers().platform, cx));
                })
                .child(octicon(glyph, tint).size(px(14.)))
                .child(div().truncate().child(parent.title.clone()))
                .child(div().flex_none().child(format!("#{number}")))
        });
        // The changed files use the whole window, and the title goes along.
        let column = page_column(window).when(self.tab == Tab::Files, |d| d.max_w_full());
        let content = column
            .flex()
            .flex_col()
            .gap(px(8.))
            .pt(px(16.))
            .when(!is_pull, |d| d.pb(px(16.)))
            .children(parent_row)
            .child(title)
            .child(
                hstack(8.)
                    .min_h(px(28.))
                    .text_color(color(p.fg_muted))
                    .children(pill)
                    .child(meta.flex_1().min_w_0().overflow_hidden())
                    .when(is_pull, |d| {
                        d.child(
                            Button::new("pr-checkout")
                                .small()
                                .icon(Octicon::GitBranch)
                                .label("Check out")
                                .tooltip("Check out pull request locally (⇧O)")
                                .loading(self.checking_out)
                                .disabled(self.checking_out)
                                .on_click(cx.listener(|this, _, window, cx| this.checkout_pull(window, cx))),
                        )
                    }),
            )
            .children(self.checkout_error.as_ref().map(|err| {
                hstack(8.)
                    .mt(px(6.))
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(6.))
                    .bg(color(p.bg_danger_muted))
                    .border_1()
                    .border_color(color(p.border_danger_muted))
                    .child(octicon(Octicon::Alert, p.fg_danger))
                    .child(div().flex_1().text_size(px(12.)).text_color(color(p.fg_danger)).child(err.clone()))
                    .child(
                        Button::new("pr-checkout-err-close")
                            .xsmall()
                            .ghost()
                            .icon(Octicon::X)
                            .accessibility_label("Dismiss error")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.checkout_error = None;
                                cx.notify();
                            })),
                    )
            }))
            .when(is_pull, |d| d.child(self.tabs(cx).mt(px(8.))));
        div().flex_none().w_full().border_b_1().border_color(color(p.border_default)).child(content)
    }

    fn tabs(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = cx.palette();
        let pull = self.model.pull.as_ref();
        let failing = self.model.checks.iter().any(|c| c.outcome == Outcome::Failed);
        let tab = |id: &'static str, tab: Tab, icon: Octicon, name: &'static str, count: Option<u64>| {
            let active = self.tab == tab;
            div()
                .id(id)
                .role(Role::Tab)
                .aria_label(name)
                .aria_selected(active)
                .h(px(40.))
                .mb(px(-1.))
                .border_b_2()
                .border_color(if active { color(p.underline_nav_border_active) } else { transparent_black() })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| this.set_tab(tab, window, cx)))
                .child(
                    hstack(8.)
                        .h(px(32.))
                        .px(px(8.))
                        .mt(px(3.))
                        .rounded(px(6.))
                        .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                        .when(active, |d| d.font_weight(FontWeight::SEMIBOLD))
                        .child(octicon(icon, if active { p.fg_default } else { p.fg_muted }))
                        .child(name)
                        .children(count.map(|n| counter(n, p))),
                )
        };
        let comments = pull.map(|p| p.comments + p.review_comments);
        let checks = Some(self.model.checks.len() as u64).filter(|n| *n > 0);
        let check_icon = if failing { Octicon::X } else { Octicon::Checklist };
        hstack(8.)
            .id("tabs")
            .role(Role::TabList)
            .child(tab("conversation", Tab::Conversation, Octicon::CommentDiscussion, "Conversation", comments))
            .child(tab("commits", Tab::Commits, Octicon::GitCommit, "Commits", pull.map(|p| p.commits)))
            .child(tab("checks", Tab::Checks, check_icon, "Checks", checks))
            .child(tab("files", Tab::Files, Octicon::FileDiff, "Files changed", pull.map(|p| p.changed_files)))
            .child(div().flex_1())
            .children(pull.map(|pull| line_counts(pull.additions, pull.deletions, p)))
    }

    fn conversation(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        if self.rows.is_empty() {
            return self.nothing_yet(cx);
        }
        let sidebar = has_sidebar(window);
        let width = page_room(window) - if sidebar { SIDEBAR + SIDE_GAP } else { 0. };
        let view = cx.entity();
        let list = list(self.list.clone(), move |index, window, cx| {
            view.update(cx, |this, cx| this.row(index, width, window, cx))
        })
        .size_full();
        let view = cx.entity();
        let between: TextBetween = Rc::new(move |from, to, cx| {
            let this = view.read(cx);
            let place = |order: u64| ((order & !NEW_SIDE) >> PART) as usize;
            let rows = place(from)..=place(to);
            let text = |index: usize| match this.rows.get(index) {
                Some(Row::Block(at, block)) => this.block_text(index, *at, *block, from, to, cx),
                _ => vec![],
            };
            rows.flat_map(text).collect()
        });
        let list = keep_selection("conversation", between, list);
        // The list has the whole width, so that the wheel works everywhere.
        let beside = sidebar.then(|| {
            let column = page_column(window).h_full().flex().justify_end().child(self.sidebar(cx));
            div().absolute().inset_0().child(column)
        });
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(color(p.bg_default))
            .text_size(cx.look().text_size)
            .line_height(cx.look().text_size * 1.5)
            .child(list)
            .children(beside)
            .child(div().absolute().inset_0().child(Scrollbar::vertical(&self.list)))
            .into_any_element()
    }

    pub(super) fn nothing_yet(&self, cx: &App) -> AnyElement {
        let p = cx.palette();
        let hub = crate::hub(cx).read(cx);
        let state = |key: &String| hub.engine.page_state(self.subject.account, key).error;
        let errors: Vec<_> = self.keys.iter().filter_map(state).collect();
        // One of them may say more than "not found".
        let error = errors.iter().find(|e| crate::refused::explain(e).is_some()).or(errors.first());
        let content = match error {
            Some(error) => crate::refused::failed(error, Octicon::Alert, cx),
            None => vstack(8.).items_center().child(ui::Spinner::new()),
        };
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .text_color(color(p.fg_muted))
            .child(content)
            .into_any_element()
    }
}

impl Render for ThreadPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.seen = std::time::Instant::now();
        let p = cx.palette();
        let refused: Vec<_> = self
            .model
            .refused
            .iter()
            .map(|entry| page_row(window, self.refusal("That didn't work", entry, cx)).flex_none().pt(px(12.)))
            .collect();
        let body = match self.tab {
            Tab::Conversation => self.conversation(window, cx),
            Tab::Commits => self.commits(window, cx),
            Tab::Checks => self.checks(window, cx),
            Tab::Files => self.files_tab(window, cx),
        };
        div()
            .id("thread")
            .key_context("Thread")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.ask(0, cx)))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| this.cycle(true, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousTab, window, cx| this.cycle(false, window, cx)))
            .on_action(cx.listener(|this, _: &super::NextFile, _, cx| this.step_file(true, cx)))
            .on_action(cx.listener(|this, _: &super::PreviousFile, _, cx| this.step_file(false, cx)))
            .on_action(cx.listener(|this, _: &super::Leave, window, cx| this.focus.clone().focus(window, cx)))
            .on_action(cx.listener(|this, _: &super::ToggleViewed, _, cx| this.view_current(cx)))
            .on_action(cx.listener(|this, _: &super::Comment, window, cx| this.quote("", window, cx)))
            .on_action(cx.listener(|this, _: &PickLabels, window, cx| this.open_picker(PickerKind::Labels, window, cx)))
            .on_action(
                cx.listener(|this, _: &PickAssignees, window, cx| this.open_picker(PickerKind::Assignees, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &PickMilestone, window, cx| this.open_picker(PickerKind::Milestone, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &PickReviewers, window, cx| this.open_picker(PickerKind::Reviewers, window, cx)),
            )
            .on_action(cx.listener(|this, _: &CheckoutPull, window, cx| this.checkout_pull(window, cx)))
            .on_action(cx.listener(|this, _: &Send, window, cx| this.send(window, cx)))
            .child(self.header(window, cx))
            .children(refused)
            .child(body)
            .children(self.picker_overlay(window))
    }
}
