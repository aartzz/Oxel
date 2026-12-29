//! Drawing the page: header, tabs, conversation and sidebar.

use std::rc::Rc;

use gpui_kit::{base::TextSelection, prelude::*, *};
use store::{ItemState, OutboxEntry, OutboxState};
use sync::{Edit, Remark};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, DropdownMenu, Input, Octicon, Palette, PopupMenuItem, Scrollbar,
    TextBetween, badge, color, keep_selection, octicon, time,
};

use super::{
    At, CheckoutPull, Entry, NEW_SIDE, NextTab, PickAssignees, PickLabels, PickMilestone, PickReviewers, PreviousTab,
    Refresh, Row, Send, SubIssueMode, Tab, Target, ThreadPage,
    model::{Note, Piece, Post, REACTIONS, Tone, short},
    side::{PickerKind, SIDE_GAP, SIDEBAR, has_sidebar},
    tools,
    top::SLIM,
};
use crate::{
    Route, avatar,
    bits::{
        PAGE, check_mark, diff_colors, face, gutter, hstack, icon_button, label_chip, leads_to, login, page_column,
        page_room, page_row, person, shown_text, strong, tag, vstack,
    },
    cards::{self, Subject},
    content::{Draw, OnFold, OnJump, OnTick, PART},
    hub, open_link,
};

/// A sub-issue on its way to another place in the list.
#[derive(Clone)]
struct DraggedSub {
    index: usize,
    node: String,
    label: SharedString,
}

impl Render for DraggedSub {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        div()
            .max_w(px(320.))
            .px(px(8.))
            .py(px(4.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .bg(color(p.bg_default))
            .text_color(color(p.fg_default))
            .truncate()
            .child(self.label.clone())
    }
}

/// Space left of the comments, for pictures.
pub(super) const GUTTER: f32 = 56.;
/// Lines of code shown above a comment on them.
const HUNK_LINES: usize = 6;

pub fn role_name(role: &str) -> Option<&'static str> {
    Some(match role {
        "OWNER" => "Owner",
        "MEMBER" => "Member",
        "COLLABORATOR" => "Collaborator",
        "CONTRIBUTOR" => "Contributor",
        "FIRST_TIME_CONTRIBUTOR" | "FIRST_TIMER" => "First-time contributor",
        _ => return None,
    })
}

/// The ring cuts the timeline's line off around the badge.
fn ringed(badge: impl IntoElement, p: &Palette) -> Div {
    div().rounded_full().border_2().m(px(-2.)).border_color(color(p.bg_default)).child(badge)
}

/// The small arrow from a comment toward the picture of who wrote it.
fn pointer(border: u32, background: u32, p: &Palette) -> impl IntoElement {
    let (border, page, background) = (color(border), color(p.bg_default), color(background));
    let draw = move |bounds: Bounds<Pixels>, (): (), window: &mut Window, _: &mut App| {
        // `inset` leaves the border visible.
        let mut triangle = |inset: f32, tint: Hsla| {
            let at = |x: f32, y: f32| bounds.origin + point(px(x), px(y));
            let mut path = PathBuilder::fill();
            path.move_to(at(inset * 1.4, 8.));
            path.line_to(at(8. + inset, inset * 0.4));
            path.line_to(at(8. + inset, 16. - inset * 0.4));
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, tint);
            }
        };
        triangle(0., page);
        triangle(0., border);
        // The accent color is see-through, and so is its border.
        triangle(1., page);
        triangle(1., background);
    };
    canvas(|_, _, _| (), draw).absolute().left(px(-8.)).top(px(11.)).w(px(9.)).h(px(16.))
}

/// The words of a line about something that happened.
pub(super) fn pieces(account: u64, repo: &str, pieces: &[Piece], cx: &App) -> Vec<AnyElement> {
    let p = cx.palette();
    pieces
        .iter()
        .enumerate()
        .map(|(i, piece)| match piece {
            Piece::Text(text) => div().text_color(color(p.fg_muted)).child(text.clone()).into_any_element(),
            Piece::Strong(text) => strong(text.clone()).flex_shrink(1.).min_w_0().into_any_element(),
            Piece::Struck(text) => {
                div().line_through().text_color(color(p.fg_muted)).child(text.clone()).into_any_element()
            }
            Piece::Label(label) => cards::pointed(
                label_chip(label, p),
                account,
                Subject::Label { repo: repo.into(), name: label.name.clone() },
            )
            .into_any_element(),
            Piece::Link { text, url } => {
                let subject = cards::of_link(url);
                let url = url.clone();
                let link = div()
                    .id(("link", i))
                    .role(Role::Link)
                    .min_w_0()
                    .cursor_pointer()
                    .text_color(color(p.fg_default))
                    .font_weight(FontWeight::MEDIUM)
                    .hover(|s| s.text_color(color(p.fg_link)))
                    .on_click(move |e, _, cx| open_link(account, &url, e.modifiers().secondary(cx), cx))
                    .child(text.clone());
                match subject {
                    Some(subject) => cards::pointed(link, account, subject),
                    None => link,
                }
                .into_any_element()
            }
        })
        .collect()
}

impl ThreadPage {
    pub(super) fn post(&self, at: At) -> &Post {
        match at {
            At::Entry(i) => match &self.model.entries[i] {
                Entry::Post(post) => post,
                _ => unreachable!("rows point at posts"),
            },
            At::Reply(t, n) => &self.model.threads[t].posts[n],
            At::Pending(i) => &self.model.pending[i].post,
        }
    }

    /// How far a post is from the left, and how much room its text has.
    fn place(&self, at: At, width: f32) -> (f32, f32) {
        match at {
            At::Entry(_) => (GUTTER, width - GUTTER - 34.),
            At::Reply(..) | At::Pending(_) => {
                (self.thread_left(), (width - self.thread_left() - 34.).min(self.thread_width()))
            }
        }
    }

    /// Threads are indented in the conversation, and almost at the edge in a diff.
    pub(super) fn thread_left(&self) -> f32 {
        if self.tab == Tab::Files { 16. } else { GUTTER + 40. }
    }

    pub(super) fn thread_width(&self) -> f32 {
        if self.tab == Tab::Files { 760. } else { PAGE }
    }

    fn row(&self, index: usize, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.rows.get(index).copied() else { return div().into_any_element() };
        let p = cx.palette();
        let content = match row {
            Row::Top => return div().w_full().h(self.room()).into_any_element(),
            Row::Stack => div().pl(px(GUTTER)).pt(px(24.)).child(self.stack_box(cx)).into_any_element(),
            Row::Head(at) => self.head(at, cx),
            Row::Pinned(entry) => self.pinned_head(entry, cx),
            Row::Block(at, block) => self.block(index, at, block, width, window, cx),
            Row::Editor(at) => self.editor(at, width, cx),
            Row::Foot(at) => self.foot(at, width, cx),
            Row::Note(i) => self.note(i, cx),
            Row::Commits(i, count) => self.commits_head(i, count, cx),
            Row::Commit(i) => self.commit(i, cx),
            Row::Gap(start, _, count) => self.gap(start, count, cx),
            Row::ThreadHead(t) => self.thread_head(t, cx),
            Row::Hunk(t) => self.hunk(t, cx),
            Row::ThreadFoot(t) => self.thread_foot(t, cx),
            Row::SubIssues => self.sub_issues_box(cx),
            Row::Review => self.review_box(cx),
            Row::Merge => {
                let deployed = self.model.deployed.as_ref();
                let deployed = deployed.and_then(|answer| {
                    crate::code::deployed_line(self.subject.account, &self.subject.repo, answer, cx)
                });
                let deployed = deployed.map(|line| div().pb(px(16.)).child(line));
                div().pl(px(GUTTER)).pt(px(24.)).children(deployed).child(self.merge_box(cx)).into_any_element()
            }
            Row::Suggestions => div().pl(px(GUTTER)).pt(px(24.)).child(self.suggestions(cx)).into_any_element(),
            Row::Composer => self.comment_box(cx),
        };
        // The line that ties the timeline together, behind everything.
        let first = if self.rows.get(1) == Some(&Row::Stack) { 2 } else { 1 };
        let line = !matches!(row, Row::Composer | Row::Stack) && index > first;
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
        if let At::Pending(i) = at {
            return self.pending_head(i, cx);
        }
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
            .child(match (post.when.as_str(), post.on) {
                ("", _) => String::new(),
                // The line above says what kind of review this was, and when.
                (_, None | Some(Remark::Review(_))) => "left a comment".into(),
                (when, _) if entry => format!("commented {}", time::ago(when, time::now())),
                (when, _) => time::ago(when, time::now()),
            });
        let name = hstack(6.)
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .child(login(self.subject.account, &post.user.login))
            .child(when)
            .children(self.edited(post, cx))
            .children(post.hidden.as_ref().map(|why| {
                div().text_color(color(p.fg_muted)).truncate().child(format!("· This comment was marked as {why}"))
            }))
            // A click beside the names folds the comment.
            .child(self.fold_area(post, cx));
        // A closed hidden comment needs the room to say why.
        let tags = post.hidden.is_none() || !self.is_closed(post);
        let is_author = author && entry && at != At::Entry(0);
        let kind = if post.on == Some(Remark::Description) { "Description" } else { "Comment" };
        let mut description = format!("{kind} by {}", post.user.login);
        if !post.when.is_empty() {
            description.push_str(&format!(", {}", time::ago(&post.when, time::now())));
        }
        let bar = hstack(8.)
            .id(("comment-header", post.key))
            .role(Role::Article)
            .aria_label(description)
            .w_full()
            .min_h(px(38.))
            .child(name)
            .when(tags && is_author, |d| d.child(tag("Author", p.fg_muted, p.border_default)))
            .children(role_name(&post.role).filter(|_| tags).map(|name| tag(name, p.fg_muted, p.border_default)))
            .children(post.on.is_some().then(|| self.post_menu(at, cx)))
            .children(self.fold_button(post, cx));
        let closed = self.is_closed(post);
        let border = match mine {
            _ if self.marked == Some(post.key) => p.border_accent_emphasis,
            true => p.border_accent_muted,
            false => p.border_default,
        };
        let background = if mine { p.bg_accent_muted } else { p.bg_muted };
        if !entry {
            return div()
                .pl(px(self.thread_left()))
                .child(
                    hstack(8.)
                        .w_full()
                        .max_w(px(self.thread_width()))
                        .px(px(16.))
                        .pt(px(8.))
                        .bg(color(if self.marked == Some(post.key) { p.bg_accent_muted } else { p.bg_default }))
                        .border_l_1()
                        .border_r_1()
                        .border_color(color(border))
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
                    .relative()
                    .rounded_t(px(6.))
                    .when(closed, |d| d.rounded_b(px(6.)))
                    // The accent color is see-through, and the timeline runs behind it.
                    .bg(color(p.bg_default))
                    .child(
                        div()
                            .pl(px(16.))
                            .pr(px(6.))
                            .rounded_t(px(6.))
                            .when(closed, |d| d.rounded_b(px(6.)))
                            .border_1()
                            .border_color(color(border))
                            .bg(color(background))
                            .child(bar),
                    )
                    .child(pointer(border, background, p)),
            )
            .into_any_element()
    }

    fn post_menu(&self, at: At, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let post = self.post(at);
        let Some(on) = post.on else { return div().into_any_element() };
        let react = {
            let (view, mine) = (cx.weak_entity(), post.mine.clone());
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
        let menu = self.tools_menu(at, on, cx);
        let more = Button::new(("more", post.key))
            .ghost()
            .small()
            .icon(Octicon::KebabHorizontal)
            .tooltip("More")
            .dropdown_menu(menu);
        // Reactions to a review aren't read yet.
        // A closed hidden comment needs the room to say why.
        let hides = post.hidden.is_some() && self.is_closed(post);
        let react = (!matches!(on, Remark::Review(_)) && !hides && !self.is_archived()).then_some(react);
        hstack(0.).flex_none().text_color(color(p.fg_muted)).children(react).child(more).into_any_element()
    }

    /// The sides of a comment's box.
    fn body_box(&self, at: At, cx: &App) -> Div {
        let p = cx.palette();
        let mine = self.post(at).user.id == self.subject.account && matches!(at, At::Entry(_));
        // A reply has no box of its own that could show the mark.
        let tinted = matches!(at, At::Reply(..)) && self.marked == Some(self.post(at).key);
        div()
            .w_full()
            .when(!matches!(at, At::Entry(_)), |d| d.max_w(px(self.thread_width())))
            .px(px(16.))
            .bg(color(if tinted { p.bg_accent_muted } else { p.bg_default }))
            .border_l_1()
            .border_r_1()
            .border_color(color(match at {
                _ if self.marked == Some(self.post(at).key) => p.border_accent_emphasis,
                _ if mine => p.border_accent_muted,
                At::Pending(i) if self.is_apart(i) => p.border_attention_muted,
                _ => p.border_default,
            }))
    }

    /// Whether a post has a box of its own, with nothing below it.
    fn ends_box(&self, at: At) -> bool {
        match at {
            At::Entry(_) => true,
            At::Reply(..) => false,
            At::Pending(i) => self.is_apart(i),
        }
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

    /// Footnotes and headings of a comment. The place ends up below the bar that stays.
    fn on_jump(&self, at: At, cx: &mut Context<Self>) -> OnJump {
        let view = cx.weak_entity();
        Rc::new(move |place, cx| {
            let _ = view.update(cx, |this, cx| {
                let Some(block) = render::html::place_of(&this.post(at).blocks, place) else { return };
                let Some(row) = this.rows.iter().position(|row| *row == Row::Block(at, block)) else { return };
                this.list.scroll_to(ListOffset { item_ix: row, offset_in_item: px(0.) });
                this.list.scroll_by(-(this.picker_top() + px(8.)));
                cx.notify();
            });
        })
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
                crate::find::refresh(this, cx);
                cx.notify();
            });
        });
        let mut draw = Draw::new(self.subject.account, post.key, &self.folds, on_fold, room)
            .autolinks(crate::autolink::of(self.subject.account, &self.subject.repo, cx))
            .find(self.block_find_mark(post.key, block))
            .at(block, index as u64 | NEW_SIDE >> PART)
            .jumps(self.on_jump(at, cx));
        if let Some(on) = post.on
            && (post.user.id == self.subject.account || self.can_write())
            && post.tickable()
        {
            let before = render::tasks::drawn(&post.blocks[..block]).len();
            let view = cx.weak_entity();
            let on_tick: OnTick = Rc::new(move |index, to, cx| {
                let _ = view.update(cx, |this, cx| this.tick(on, index, to, cx));
            });
            draw = draw.tickable(before, on_tick);
            if !self.subject.is_pull && self.can_edit_meta(cx) {
                let view = cx.weak_entity();
                draw = draw.convertible(Rc::new(move |index, cx| {
                    let _ = view.update(cx, |this, cx| this.convert_task(on, index, cx));
                }));
            }
        }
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
        let boxed = if self.ends_box(at) { boxed.border_b_1().rounded_b(px(6.)) } else { boxed };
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

    fn reply_buttons(&self, root: u64, cx: &mut Context<Self>) -> Div {
        if self.model.reviewing {
            return self.writing_buttons("Add to review", cx);
        }
        let known = self.model.threads.iter().any(|t| t.root == root && t.id.is_some());
        let start = Button::new("start-review")
            .label("Start a review")
            .on_click(cx.listener(move |this, _, window, cx| this.start_with_reply(root, window, cx)));
        // Before the button that is there anyway, so that it stays in its place.
        hstack(8.).justify_end().children(known.then_some(start)).child(self.writing_buttons("Reply", cx))
    }

    /// The button that commits a suggested change.
    fn suggestion_foot(&self, at: At, block: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let post = self.post(at);
        let suggestion = self.model.suggestion(post, block)?;
        let busy = self.model.committing.contains(&suggestion.comment);
        let suggestion_too = suggestion.clone();
        let button = Button::new(("commit-suggestion", block))
            .small()
            .label(if busy { "Committing…" } else { "Commit suggestion" })
            .disabled(busy)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.confirm_suggestion(suggestion.clone(), window, cx);
            }));
        let batch = (!busy).then(|| self.batch_buttons(suggestion_too, block, cx));
        Some(hstack(8.).pt(px(8.)).justify_end().flex_wrap().children(batch).child(button).into_any_element())
    }

    /// Reactions, and what became of a comment that isn't on GitHub yet.
    pub(super) fn foot(&self, at: At, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let post = self.post(at);
        let (left, _) = self.place(at, width);
        let entry = matches!(at, At::Entry(_));
        let mut reactions = vec![];
        let archived = self.is_archived();
        for (content, emoji, count) in REACTIONS {
            let (n, Some(on)) = (count(&post.reactions), post.on) else { continue };
            if n == 0 {
                continue;
            }
            let mine = post.mine.contains(&content);
            let pill = hstack(4.)
                .id(content)
                .h(px(26.))
                .px(px(8.))
                .rounded_full()
                .border_1()
                .border_color(color(if mine { p.border_accent_emphasis } else { p.border_default }))
                .when(mine, |d| d.bg(color(p.bg_accent_muted)).text_color(color(p.fg_accent)))
                .text_size(px(12.))
                .tooltip(self.who_reacted(post, content))
                .child(emoji)
                .child(n.to_string());
            reactions.push(if archived {
                pill
            } else {
                pill.role(Role::Button)
                    .aria_label(format!("{content}: {n}{}", if mine { ", including you" } else { "" }))
                    .cursor_pointer()
                    .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                    .on_click(cx.listener(move |this, _, _, cx| this.react(on, content, cx)))
            });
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
            .map(|d| match self.ends_box(at) {
                true => d.min_h(px(7.)).border_b_1().rounded_b(px(6.)),
                false => d,
            });
        div().id(("foot", post.key)).pl(px(left)).child(boxed).into_any_element()
    }

    fn waiting(&self, entry: &OutboxEntry, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        if entry.state != OutboxState::Failed {
            let held = entry.state == OutboxState::Held;
            let account = self.subject.account;
            return hstack(6.)
                .pb(px(12.))
                .text_size(px(12.))
                .text_color(color(p.fg_muted))
                .child(octicon(Octicon::Clock, p.fg_muted).size(px(12.)))
                .child(if held { "Written offline. Waits for your OK" } else { "Not on GitHub yet" })
                .when(held, |d| {
                    d.child(
                        div()
                            .id(("held", entry.id as u64))
                            .role(Role::Link)
                            .aria_label("Review and send")
                            .cursor_pointer()
                            .text_color(color(p.fg_accent))
                            .hover(|s| s.underline())
                            .child("Review and send")
                            .on_click(move |e, _, cx| {
                                let background = e.modifiers().secondary(cx);
                                hub(cx).clone().update(cx, |h, cx| h.open(account, Route::Waiting, background, cx));
                            }),
                    )
                })
                .into_any_element();
        }
        self.refusal("Not sent", entry, cx).mb(px(16.)).into_any_element()
    }

    /// An edit that didn't go through, with a way out.
    fn refusal(&self, what: &'static str, entry: &OutboxEntry, cx: &mut Context<Self>) -> Div {
        if let Some(fate) = self.fate_refused(entry, cx) {
            return fate;
        }
        if let Some(both) = self.both_texts(entry, cx) {
            return both;
        }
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
            .children(crate::refused::use_gh(
                entry.account,
                entry.error.as_deref().unwrap_or_default(),
                Some(entry),
                cx,
            ))
            .children(self.file_instead(entry, cx))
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

    fn note(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Entry::Note(Note { icon, tone, user, text, when, verdict, .. }) = &self.model.entries[index] else {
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
            .child(ringed(badge(*icon, tint, background), p))
            .child(
                hstack(5.)
                    .flex_1()
                    .min_w_0()
                    .min_h(px(32.))
                    .flex_wrap()
                    .children(user.as_ref().map(|user| person(self.subject.account, user, cx)))
                    .children(pieces(self.subject.account, &self.subject.repo, text, cx))
                    .child(div().text_color(color(p.fg_muted)).child(time::timestamp(when, time::now()))),
            )
            .children(verdict.filter(|_| self.can_dismiss()).map(|review| self.verdict_menu(review, cx)))
            .into_any_element()
    }

    /// Above several commits in a row: whose they are.
    fn commits_head(&self, index: usize, count: usize, cx: &mut Context<Self>) -> AnyElement {
        let commits: Vec<_> = self.model.entries[index..]
            .iter()
            .take(count)
            .filter_map(|entry| match entry {
                Entry::Commit { author, user, when, .. } => Some((user.as_ref(), author, when)),
                _ => None,
            })
            .collect();
        let Some((user, author, _)) = commits.first() else { return div().into_any_element() };
        let p = cx.palette();
        let who = match user {
            Some(user) => person(self.subject.account, user, cx).into_any_element(),
            None => strong(author.to_string()).into_any_element(),
        };
        let others = commits.iter().any(|(_, other, _)| other != author);
        let when = commits.last().map(|(.., when)| time::ago(when, time::now())).unwrap_or_default();
        let others = if others { "and others " } else { "" };
        div()
            .pl(px(GUTTER))
            .pt(px(16.))
            .flex()
            .gap(px(8.))
            .child(ringed(badge(Octicon::RepoPush, p.fg_muted, p.timeline_badge_bg), p))
            .child(
                hstack(5.)
                    .flex_1()
                    .min_w_0()
                    .min_h(px(32.))
                    .text_color(color(p.fg_muted))
                    .child(div().text_color(color(p.fg_default)).child(who))
                    .child(format!("{others}added {count} {} {when}", if count == 1 { "commit" } else { "commits" })),
            )
            .into_any_element()
    }

    fn commit(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Entry::Commit { sha, title, body, author, user, checks, when } = &self.model.entries[index] else {
            return div().into_any_element();
        };
        let p = cx.palette();
        let account = self.subject.account;
        let code = cx.look().code_font.clone();
        let route = Route::Commit { repo: self.subject.repo.clone(), sha: sha.clone() };
        let link = |el: Stateful<Div>, name: String| {
            let el = cards::pointed(el, account, Subject::Commit { repo: self.subject.repo.clone(), rev: sha.clone() });
            leads_to(el.aria_label(name), account, route.clone()).hover(|s| s.text_color(color(p.fg_link)))
        };
        let opened = self.opened_commits.contains(sha);
        let more = (!body.is_empty()).then(|| {
            let sha = sha.clone();
            div()
                .id("more")
                .role(Role::Button)
                .aria_label("Show the whole message")
                .flex_none()
                .flex()
                .items_center()
                .h(px(12.))
                .px(px(5.))
                .rounded(px(2.))
                .cursor_pointer()
                .bg(color(if opened { p.bg_accent_emphasis } else { p.bg_neutral_muted }))
                .hover(|s| s.opacity(0.8))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.opened_commits.remove(&sha) {
                        this.opened_commits.insert(sha.clone());
                    }
                    this.list.remeasure();
                    cx.notify();
                }))
                .child(octicon(Octicon::Ellipsis, if opened { p.fg_on_emphasis } else { p.fg_muted }).size(px(12.)))
        });
        let who = match user {
            Some(user) => face(account, user, 20., cx),
            None => octicon(Octicon::Person, p.fg_muted).into_any_element(),
        };
        let says = format!("{} committed {}", user.as_ref().map_or(author, |u| &u.login), time::ago(when, time::now()));
        let who = div()
            .id("who")
            .flex_none()
            .tooltip(move |window, cx| ui::Tooltip::new(says.clone()).build(window, cx))
            .child(who);
        let checks = checks.map(|state| {
            let (icon, tint, says) = check_mark(state, p);
            div()
                .id("checks")
                .role(Role::Button)
                .aria_label(says)
                .flex_none()
                .cursor_pointer()
                .on_click(cx.listener(|this, _, window, cx| this.set_tab(Tab::Checks, window, cx)))
                .tooltip(move |window, cx| ui::Tooltip::new(says).build(window, cx))
                .child(octicon(icon, tint))
        });
        let small = |id: &'static str| div().id(id).text_size(px(12.)).font_family(code.clone());
        let line = hstack(8.)
            .min_h(px(28.))
            .child(div().bg(color(p.bg_default)).py(px(2.)).child(octicon(Octicon::GitCommit, p.fg_muted)))
            .child(div().ml(px(8.)).child(who))
            .child(
                hstack(8.)
                    .flex_1()
                    .min_w_0()
                    .child(link(small("commit"), title.clone()).min_w_0().truncate().underline().child(title.clone()))
                    .children(more),
            )
            .children(checks)
            .child(
                link(small("sha"), format!("Commit {}", short(sha)))
                    .flex_none()
                    .text_color(color(p.fg_muted))
                    .underline()
                    .child(short(sha).to_string()),
            );
        let whole = opened.then(|| {
            div()
                .ml(px(60.))
                .pb(px(8.))
                .text_size(px(12.))
                .line_height(px(18.))
                .font_family(code.clone())
                .text_color(color(p.fg_muted))
                .child(body.clone())
        });
        div().pl(px(GUTTER + 8.)).pt(px(4.)).child(line).children(whole).into_any_element()
    }

    pub(super) fn thread_head(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let thread = &self.model.threads[index];
        let root = thread.root;
        let shown = self.shows_posts(index);
        let place = match thread.line {
            Some(line) => format!("{}:{line}", thread.path),
            None => thread.path.clone(),
        };
        let toggle = (thread.resolved && self.pending_replies(root).next().is_none()).then(|| {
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
                .child(div().flex_1().min_w_0().child(shown_text(hunk, i, crate::diff_look::current(cx).tab_width)))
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
                    .font_features(look.code_features())
                    .text_size(look.code_size)
                    .line_height(look.code_size * 1.6)
                    .children(lines),
            )
            .into_any_element()
    }

    pub(super) fn thread_foot(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        if self.is_archived() {
            return div()
                .pl(px(self.thread_left()))
                .child(
                    div()
                        .w_full()
                        .max_w(px(self.thread_width()))
                        .h(px(6.))
                        .border_l_1()
                        .border_r_1()
                        .border_b_1()
                        .border_color(color(p.border_default))
                        .rounded_b(px(6.)),
                )
                .into_any_element();
        }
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
                vstack(8.).child(writing.editor.clone()).child(self.reply_buttons(root, cx)).children(resolve)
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

        let accent = p.bg_accent_muted;
        let rows: Vec<AnyElement> = subs
            .iter()
            .enumerate()
            .map(|(i, sub)| {
                let state = if sub.is_open() {
                    ItemState::Open
                } else if matches!(sub.state_reason.as_deref(), Some("not_planned" | "duplicate")) {
                    ItemState::NotPlanned
                } else {
                    ItemState::Closed
                };
                let (glyph, tint) = super::state_icon(false, state, p);
                let repo = sub.repo_full_name().unwrap_or(&self.subject.repo).to_string();
                let number = sub.number;
                let sub_id = sub.id;
                let node = sub.node_id.clone();
                let label = if sub.title.is_empty() { format!("#{number}") } else { sub.title.clone() };
                hstack(8.)
                    .id(("sub-issue", i))
                    .group(SharedString::from(format!("sub-{i}")))
                    .relative()
                    .when(editable && subs.len() > 1 && !node.is_empty(), |d| {
                        let dragged = DraggedSub { index: i, node: node.clone(), label: label.clone().into() };
                        d.can_drop(move |d, _, _| d.downcast_ref::<DraggedSub>().is_some_and(|d| d.index != i))
                            .drag_over::<DraggedSub>(move |s, _, _, _| s.bg(color(accent)))
                            .on_drop(cx.listener(move |this, d: &DraggedSub, _, cx| {
                                let (child, next_to) = (d.node.clone(), node.clone());
                                // It takes the place of the one it is dropped on.
                                let change =
                                    sync::issue_links::LinkChange::Order { child, next_to, after: d.index < i };
                                this.act(Edit::Link(change), cx);
                            }))
                            .child(
                                div()
                                    .id(("sub-grip", i))
                                    .absolute()
                                    .left(px(0.))
                                    .top(px(10.))
                                    .cursor_grab()
                                    .invisible()
                                    .group_hover(SharedString::from(format!("sub-{i}")), |s| s.visible())
                                    .child(octicon(Octicon::Grabber, p.fg_muted).size(px(14.)))
                                    .on_drag(dragged, |d, _, _, cx| cx.new(|_| d.clone())),
                            )
                    })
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
                                hub(cx)
                                    .clone()
                                    .update(cx, |h, cx| h.open(account, route, e.modifiers().secondary(cx), cx));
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
        if self.is_archived() {
            return div()
                .pl(px(GUTTER))
                .pt(px(24.))
                .pb(px(48.))
                .child(
                    hstack(8.)
                        .px(px(12.))
                        .py(px(10.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(color(p.border_muted))
                        .bg(color(p.bg_muted))
                        .text_color(color(p.fg_muted))
                        .child(octicon(Octicon::Archive, p.fg_muted))
                        .child("This pull request is archived. Nobody can comment or react until it is unarchived."),
                )
                .into_any_element();
        }
        let me = self.me(cx);
        let empty = self.composer.read(cx).value(cx).trim().is_empty();
        let offers = self.offers(cx).into_iter();
        // The one that is used most stands last, next to Comment.
        let closing = offers.filter(|offer| matches!(offer.id, "close" | "not-planned" | "duplicate")).rev();
        let closing: Vec<_> = closing.map(|offer| offer.button(cx)).collect();
        let buttons = hstack(8.).flex_wrap().justify_end().children(closing).child(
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
            let mut out = Vec::new();
            if from <= 1 && !this.model.title().is_empty() {
                out.push(
                    format!("{} #{}", crate::bits::code_title_text(this.model.title()), this.subject.number).into(),
                );
            }
            let place = |order: u64| ((order & !NEW_SIDE) >> PART) as usize;
            let rows = place(from)..=place(to);
            let text = |index: usize| match this.rows.get(index) {
                Some(Row::Block(at, block)) => this.block_text(index, *at, *block, from, to, cx),
                _ => vec![],
            };
            out.extend(rows.flat_map(text));
            out
        });
        let list = keep_selection("conversation", between, list);
        // The list has the whole width, so that the wheel works everywhere.
        let beside = sidebar.then(|| {
            let column = page_column(window).h_full().flex().justify_end().child(self.sidebar(cx));
            div().absolute().top(self.covered()).bottom_0().left_0().right_0().child(column)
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
            Some(error) => crate::refused::failed(self.subject.account, error, Octicon::Alert, cx),
            None if hub.engine.status(self.subject.account).health == sync::Health::Offline => crate::refused::failed(
                self.subject.account,
                "You're offline. Nothing saved for this page yet.",
                Octicon::CloudOffline,
                cx,
            ),
            None => crate::bits::outline_rows(5, 72., p).max_w(px(860.)).w_full(),
        };
        div()
            .flex_1()
            .pt(self.covered())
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
        if let Some(gone) = self.gone(cx) {
            return gone;
        }
        self.house(window, cx);
        let news = self.news_below(cx);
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
            .key_context("Thread Findable")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.ask(0, cx)))
            .on_action(cx.listener(|this, _: &crate::find::Open, window, cx| {
                if this.tab == Tab::Conversation {
                    crate::find::open(this, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &crate::find::Next, _, cx| {
                if this.tab == Tab::Conversation {
                    crate::find::step(this, true, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &crate::find::Previous, _, cx| {
                if this.tab == Tab::Conversation {
                    crate::find::step(this, false, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &crate::find::Close, window, cx| {
                crate::find::close(this, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| this.cycle(true, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousTab, window, cx| this.cycle(false, window, cx)))
            .on_action(cx.listener(|this, _: &super::NextFile, _, cx| this.step_file(true, cx)))
            .on_action(cx.listener(|this, _: &super::PreviousFile, _, cx| this.step_file(false, cx)))
            .on_action(cx.listener(|this, _: &super::Leave, window, cx| {
                this.field_edit = None;
                this.focus.clone().focus(window, cx);
            }))
            .on_action(cx.listener(|this, _: &super::ToggleViewed, _, cx| this.view_current(cx)))
            .on_action(cx.listener(|this, _: &super::NextConversation, _, cx| this.step_conversation(true, cx)))
            .on_action(cx.listener(|this, _: &super::PreviousConversation, _, cx| this.step_conversation(false, cx)))
            .on_action(cx.listener(|this, _: &super::Comment, window, cx| {
                let selected = tools::quoted(&TextSelection::selected_text(window, cx));
                this.quote(&selected, window, cx);
            }))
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
            .when(self.tab == Tab::Conversation && self.find.open, |d| {
                d.child(crate::find::bar(self, "Find in conversation", cx))
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    // The top of the page moves out at its upper edge.
                    .overflow_hidden()
                    .child(div().absolute().top(SLIM).bottom_0().left_0().right_0().flex().flex_col().child(body))
                    .children(
                        crate::Page::route(self)
                            .filter(|_| !self.model.entries.is_empty())
                            .and_then(|here| self.aim.notice(&here.url(), Self::aim, cx)),
                    )
                    .children(news.map(|(first, count)| self.news_button(first, count, cx)))
                    .child(self.whole_top(refused, window, cx))
                    .child(self.slim_top(window, cx))
                    .children(self.picker_overlay(window)),
            )
            .into_any_element()
    }
}
