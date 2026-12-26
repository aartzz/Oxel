//! The menu of a comment, and what it opens: hiding, pinning, folding, earlier versions, who reacted, and the choice
//! between two texts when someone else changed a comment too.

use std::ops::Range;

use gpui_kit::{base::TextSelection, prelude::*, *};
use similar::{ChangeTag, TextDiff};
use store::{Change, OutboxEntry};
use sync::{
    Action, Edit, Priority, Remark,
    comment_tools::{self, CHANGED_MEANWHILE, REASONS, ReactorsAnswer, Version, VersionsAnswer},
};
use ui::{
    ActiveLook, Button, ButtonVariants, Octicon, Palette, PopupMenu, PopupMenuItem, WindowExt, color, octicon, time,
};

use super::{At, Entry, Post, Row, Target, ThreadPage, draw::GUTTER};
use crate::{
    Route,
    bits::{hstack, vstack},
    create, hub,
    route::encode_name,
};

/// The key of the pinned comment's second place, above the timeline.
const PINNED: u64 = u64::MAX;

/// Someone's text as a quote, with room for the answer.
fn reply_quote(source: &str, selected: &str) -> String {
    // The selection belongs to the window, so it might be in another post.
    let selected = selected.trim();
    quoted(if !selected.is_empty() && source.contains(selected) { selected } else { source })
}

pub(super) fn quoted(text: &str) -> String {
    let text = text.trim();
    if text.is_empty() {
        return String::new();
    }
    let lines: String = text.lines().map(|line| format!("{}\n", format!("> {line}").trim_end())).collect();
    lines + "\n"
}

/// Two texts as one: every piece with what became of it.
fn changes(old: &str, new: &str) -> Vec<(ChangeTag, String)> {
    let mut set_up = TextDiff::configure();
    let diff = set_up.timeout(std::time::Duration::from_millis(200)).diff_words(old, new);
    let mut pieces: Vec<(ChangeTag, String)> = vec![];
    for change in diff.iter_all_changes() {
        match pieces.last_mut() {
            Some((tag, text)) if *tag == change.tag() => text.push_str(change.value()),
            _ => pieces.push((change.tag(), change.value().into())),
        }
    }
    pieces
}

/// The text of `new`, with what it has more in green and what it lacks in red.
fn changed_text(old: &str, new: &str, p: &Palette) -> StyledText {
    let mut text = String::new();
    let mut styles: Vec<(Range<usize>, HighlightStyle)> = vec![];
    for (tag, piece) in changes(old, new) {
        let from = text.len();
        text.push_str(&piece);
        let (background, gone) = match tag {
            ChangeTag::Equal => continue,
            ChangeTag::Insert => (p.diff_blob_addition_num_bg, false),
            ChangeTag::Delete => (p.diff_blob_deletion_num_bg, true),
        };
        let line = StrikethroughStyle { thickness: px(1.), color: Some(color(p.fg_muted)) };
        styles.push((
            from..text.len(),
            HighlightStyle {
                background_color: Some(color(background)),
                strikethrough: gone.then_some(line),
                ..Default::default()
            },
        ));
    }
    StyledText::new(text).with_highlights(styles)
}

impl ThreadPage {
    /// Comments on code and reviews say only in GraphQL whether they are hidden.
    pub(super) fn ask_hidden(&mut self, again: Option<u64>, cx: &App) {
        let now = &self.model.maybe_hidden;
        if now.is_empty() || (again.is_none() && self.maybe_hidden == *now) {
            return;
        }
        let max_age = again.unwrap_or(if self.maybe_hidden.is_empty() { super::FRESH } else { 0 });
        let now = now.clone();
        self.want(comment_tools::hidden(&self.subject.repo, self.subject.number, &now), max_age, cx);
        self.maybe_hidden = now;
    }

    // Folding

    /// Hidden comments load closed, all others open.
    pub(super) fn is_closed(&self, post: &Post) -> bool {
        match post.hidden {
            Some(_) => !self.shown.contains(&post.key),
            None => self.folded.contains(&post.key),
        }
    }

    pub(super) fn fold(&mut self, key: u64, hidden: bool, cx: &mut Context<Self>) {
        let keys = if hidden { &mut self.shown } else { &mut self.folded };
        if !keys.remove(&key) {
            keys.insert(key);
        }
        self.arrange(cx);
    }

    pub(super) fn fold_area(&self, post: &Post, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (key, hidden, can) = (post.key, post.hidden.is_some(), post.on.is_some());
        let area = div().id(("fold-area", key)).flex_1().h(px(30.)).min_w(px(8.));
        area.when(can, |d| d.on_click(cx.listener(move |this, _, _, cx| this.fold(key, hidden, cx))))
    }

    pub(super) fn fold_button(&self, post: &Post, cx: &mut Context<Self>) -> Option<Button> {
        post.on?;
        let (key, hidden, closed) = (post.key, post.hidden.is_some(), self.is_closed(post));
        let (icon, tip) = match (closed, hidden) {
            (true, true) => (Octicon::Unfold, "Show comment"),
            (true, false) => (Octicon::Unfold, "Unfold"),
            (false, _) => (Octicon::Fold, "Fold"),
        };
        let button = Button::new(("fold", key)).ghost().small().icon(icon).tooltip(tip).accessibility_label(tip);
        let button = if closed && hidden { button.label("Show comment") } else { button };
        Some(button.on_click(cx.listener(move |this, _, _, cx| this.fold(key, hidden, cx))))
    }

    // The pinned comment

    pub(super) fn pinned_rows(&self) -> Vec<Row> {
        let pinned = |entry: &Entry| matches!(entry, Entry::Post(p) if p.pinned.is_some() && p.hidden.is_none());
        let Some(index) = self.model.entries.iter().position(pinned) else { return vec![] };
        let at = At::Entry(index);
        let blocks = if self.folded.contains(&PINNED) { 0 } else { self.post(at).blocks.len() };
        let foot = (blocks > 0).then_some(Row::Foot(at));
        std::iter::once(Row::Pinned(index)).chain((0..blocks).map(|b| Row::Block(at, b))).chain(foot).collect()
    }

    pub(super) fn pinned_head(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let post = self.post(At::Entry(index));
        let closed = self.folded.contains(&PINNED);
        let by = post.pinned.clone().unwrap_or_default();
        let author = post.user.login.clone();
        let line = hstack(8.)
            .min_h(px(38.))
            .pl(px(16.))
            .pr(px(6.))
            .rounded_t(px(6.))
            .when(closed, |d| d.rounded_b(px(6.)))
            .border_1()
            .border_color(color(p.border_default))
            .bg(color(p.bg_muted))
            .child(octicon(Octicon::Pin, p.fg_muted))
            .child(div().flex_1().min_w_0().truncate().child(format!("{author}'s comment, pinned by {by}")))
            .child(Button::new("to-pinned").ghost().small().label("Go to comment").on_click(cx.listener(
                move |this, _, _, cx| {
                    let at = this.rows.iter().position(|row| *row == Row::Head(At::Entry(index)));
                    if let Some(item_ix) = at {
                        // The large title is out of the way by then.
                        this.list.scroll_to(ListOffset { item_ix, offset_in_item: px(0.) });
                        cx.notify();
                    }
                },
            )))
            .child(
                Button::new("fold-pinned")
                    .ghost()
                    .small()
                    .icon(if closed { Octicon::Unfold } else { Octicon::Fold })
                    .tooltip(if closed { "Unfold" } else { "Fold" })
                    .accessibility_label(if closed { "Unfold" } else { "Fold" })
                    .on_click(cx.listener(|this, _, _, cx| this.fold(PINNED, false, cx))),
            );
        div()
            .pl(px(GUTTER))
            .pt(px(16.))
            .child(div().rounded(px(6.)).bg(color(p.bg_default)).child(line))
            .into_any_element()
    }

    // The menu

    pub(super) fn tools_menu(
        &self,
        at: At,
        on: Remark,
        cx: &mut Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static + use<> {
        let post = self.post(at).clone();
        let view = cx.weak_entity();
        let (account, repo) = (self.subject.account, self.subject.repo.clone());
        let mine = post.user.id == account;
        let writer = self.can_write();
        let can_hide = writer && on != Remark::Description && !post.node.is_empty();
        let can_pin = writer && !self.subject.is_pull && matches!(on, Remark::Comment(_));
        let login = post.user.login.clone();
        // Bots and deleted accounts can't be blocked.
        let person = !mine && !login.is_empty() && login != "ghost" && !login.ends_with("[bot]");
        let can_block = person && hub(cx).read(cx).engine.has_scope(account, "user") == Some(true);
        move |menu, window, cx| {
            let item = |label: &'static str, run: Run| {
                let view = view.clone();
                PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    let _ = view.update(cx, |this, cx| run(this, window, cx));
                })
            };
            let copy = |label: &'static str, text: String| {
                PopupMenuItem::new(label)
                    .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())))
            };
            let selected = TextSelection::selected_text(window, cx);
            let quote = reply_quote(&post.source, &selected);
            let (text, repo) = (origin(&post), repo.clone());
            let mut menu = menu
                .item(copy("Copy link", post.url.clone()))
                .item(copy("Copy Markdown", post.source.clone()))
                .item(item("Quote reply", Box::new(move |this, window, cx| this.quote(&quote, window, cx))))
                .item(PopupMenuItem::new("Reference in new issue").on_click(move |_, _, cx| {
                    create::add_to_issue_draft(account, &repo, &text, cx);
                    let route = Route::NewIssue(repo.clone());
                    hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, false, cx));
                }));
            if mine || writer {
                let source = post.source.clone();
                let edit: Run = Box::new(move |this, window, cx| this.write(Target::Edit(on), &source, window, cx));
                menu = menu.separator().item(item("Edit", edit));
            }
            if can_pin && let Remark::Comment(comment) = on {
                let pinned = post.pinned.is_none();
                let label = if pinned { "Pin" } else { "Unpin" };
                let pin: Run = Box::new(move |this, _, cx| this.act(Edit::PinComment { comment, pinned }, cx));
                menu = menu.item(item(label, pin));
            }
            if can_hide && post.hidden.is_some() {
                let node = post.node.clone();
                let show: Run =
                    Box::new(move |this, _, cx| this.act(Edit::Hide { on, node: node.clone(), reason: None }, cx));
                menu = menu.item(item("Unhide", show));
            } else if can_hide {
                let (view, node, key) = (view.clone(), post.node.clone(), post.key);
                menu = menu.submenu("Hide as", window, cx, move |mut menu, _, _| {
                    for (reason, label) in REASONS {
                        let (view, node) = (view.clone(), node.clone());
                        menu = menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
                            let edit = Edit::Hide { on, node: node.clone(), reason: Some(reason.into()) };
                            let _ = view.update(cx, |this, cx| {
                                this.shown.remove(&key);
                                this.act(edit, cx);
                            });
                        }));
                    }
                    menu
                });
            }
            if (mine || writer) && !matches!(on, Remark::Description | Remark::Review(_)) {
                let delete = Box::new(move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                    this.confirm_delete(on, window, cx);
                });
                menu = menu.item(item("Delete", delete).danger());
            }
            if person && !post.url.is_empty() {
                let report = report_link(&login, &post.url);
                menu = menu.separator().item(
                    PopupMenuItem::new("Report on github.com")
                        .on_click(move |_, _, cx| crate::leave::leave(&report, crate::Gap::Report, cx)),
                );
            }
            if can_block {
                let who = login.clone();
                let block: Run = Box::new(move |this, window, cx| this.confirm_block(who.clone(), window, cx));
                menu = menu.item(item("Block user…", block).danger());
            }
            menu
        }
    }

    fn confirm_block(&mut self, login: String, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (view, login) = (view.clone(), login.clone());
            dialog
                .title(format!("Block {login}?"))
                .description(format!(
                    "{login} can no longer comment on or react to your repositories, issues and pull requests, or \
                     mention you, and stops following you. Their earlier comments stay. You can unblock them in \
                     your settings on github.com."
                ))
                .show_cancel(true)
                .ok_text("Block")
                .ok_variant(ui::ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.act(Edit::Block { login: login.clone() }, cx));
                    true
                })
        });
    }

    // Earlier versions

    pub(super) fn edited(&self, post: &Post, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !post.edited {
            return None;
        }
        let (account, node, p) = (self.subject.account, post.node.clone(), cx.palette());
        let label = div()
            .id(("edited", post.key))
            .flex_none()
            .role(Role::Button)
            .aria_label("Show earlier versions")
            .text_color(color(p.fg_muted))
            .child("· edited");
        if node.is_empty() {
            return Some(label.into_any_element());
        }
        let open = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            let view = cx.new(|cx| History::new(account, &node, cx));
            window.open_dialog(cx, move |dialog, _, _| dialog.title("Edits").w(px(720.)).child(view.clone()));
        };
        Some(label.cursor_pointer().hover(|s| s.text_color(color(p.fg_link))).on_click(open).into_any_element())
    }

    // Who reacted

    pub(super) fn who_reacted(
        &self,
        post: &Post,
        content: &'static str,
    ) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static + use<> {
        let (account, node) = (self.subject.account, post.node.clone());
        move |_, cx| cx.new(|cx| WhoReacted::new(account, &node, content, cx)).into()
    }

    // Two people changed the same text

    /// Both texts, when a change was held back because GitHub has another text by now.
    pub(super) fn both_texts(&self, entry: &OutboxEntry, cx: &mut Context<Self>) -> Option<Div> {
        if !entry.error.as_deref()?.contains(CHANGED_MEANWHILE) {
            return None;
        }
        let Ok(Action::Edit { edit: Edit::ChangeComment { on, body, .. }, .. }) = serde_json::from_str(&entry.action)
        else {
            return None;
        };
        let theirs = self.model.post(on)?.source.clone();
        let p = cx.palette();
        let id = entry.id as u64;
        let text = |name: &'static str, what: &'static str, text: &str| {
            vstack(4.).flex_1().min_w(px(240.)).child(div().font_weight(FontWeight::SEMIBOLD).child(what)).child(
                div()
                    .id((name, id))
                    .max_h(px(180.))
                    .overflow_y_scroll()
                    .p(px(8.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(color(p.border_default))
                    .bg(color(p.bg_default))
                    .child(text.to_string()),
            )
        };
        let (send, edit, drop) = (entry.clone(), entry.clone(), entry.clone());
        let (seen, mine) = (theirs.clone(), body.clone());
        let (seen_too, mine_too) = (theirs.clone(), body.clone());
        Some(
            vstack(8.)
                .p(px(12.))
                .rounded(px(6.))
                .border_1()
                .border_color(color(p.border_attention_muted))
                .bg(color(p.bg_attention_muted))
                .child(
                    hstack(8.)
                        .child(octicon(Octicon::Alert, p.fg_attention))
                        .child("Someone changed this text while you were changing it too. Yours wasn't sent."),
                )
                .child(
                    hstack(12.)
                        .items_start()
                        .flex_wrap()
                        .child(text("theirs", "On GitHub now", &theirs))
                        .child(text("yours", "Yours", &body)),
                )
                .child(
                    hstack(8.)
                        .justify_end()
                        .flex_wrap()
                        .child(
                            Button::new(("keep-theirs", id))
                                .small()
                                .label("Discard mine")
                                .on_click(cx.listener(move |this, _, _, cx| this.discard(&drop, cx))),
                        )
                        .child(Button::new(("edit-mine", id)).small().label("Edit mine").on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.write(Target::Edit(on), &seen_too, window, cx);
                                if let Some(writing) = &this.writing {
                                    writing.editor.update(cx, |ed, cx| ed.set_value(&mine_too, window, cx));
                                }
                                this.keep_writing(cx);
                                this.discard(&edit, cx);
                            },
                        )))
                        .child(Button::new(("send-mine", id)).small().label("Replace with mine").on_click(
                            cx.listener(move |this, _, _, cx| {
                                // Compared once more, with the text shown here.
                                let before = Some(seen.clone());
                                this.act(Edit::ChangeComment { on, body: mine.clone(), before }, cx);
                                this.discard(&send, cx);
                            }),
                        )),
                ),
        )
    }
}

type Run = Box<dyn Fn(&mut ThreadPage, &mut Window, &mut Context<ThreadPage>)>;

/// A comment as the start of a new issue, as github.com writes it.
fn origin(post: &Post) -> String {
    format!("{}_Originally posted by @{} in {}_", quoted(&post.source), post.user.login, post.url)
}

fn report_link(login: &str, url: &str) -> String {
    let (login, url) = (encode_name(login), encode_name(url));
    format!("https://github.com/contact/report-content?report={login}&content_url={url}")
}

/// The versions of a text: who changed it when, and what.
struct History {
    account: u64,
    node: String,
    versions: Option<Vec<Version>>,
    at: usize,
}

impl History {
    fn new(account: u64, node: &str, cx: &mut Context<Self>) -> Self {
        let want = comment_tools::versions(node);
        let key = want.key();
        cx.subscribe(&hub(cx).clone(), move |this: &mut Self, _, change: &Change, cx| {
            if matches!(change, Change::Page(account, at) if *account == this.account && *at == key) {
                this.load(cx);
            }
        })
        .detach();
        hub(cx).read(cx).engine.want(account, want, Priority::Now, 0);
        let mut this = Self { account, node: node.into(), versions: None, at: 0 };
        this.load(cx);
        this
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let key = comment_tools::versions(&self.node).key();
        let saved = hub(cx).read(cx).store.page_as::<VersionsAnswer>(self.account, &key).ok().flatten();
        self.versions = saved.map(VersionsAnswer::read);
        cx.notify();
    }
}

impl Render for History {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let muted = |text: &'static str| div().py(px(16.)).text_color(color(p.fg_muted)).child(text);
        let Some(versions) = &self.versions else { return muted("Loading…").into_any_element() };
        let Some(chosen) = versions.get(self.at) else {
            return muted("GitHub has no earlier versions.").into_any_element();
        };
        let list = versions.iter().enumerate().map(|(i, version)| {
            let who = version.editor.as_ref().map_or("ghost", |who| who.login.as_str());
            let what = if i + 1 == versions.len() { "wrote" } else { "edited" };
            hstack(6.)
                .id(("version", i))
                .role(Role::Button)
                .px(px(8.))
                .py(px(4.))
                .rounded(px(6.))
                .cursor_pointer()
                .when(i == self.at, |d| d.bg(color(p.control_transparent_bg_selected)))
                .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.at = i;
                    cx.notify();
                }))
                .child(format!("{who} {what} this {}", time::ago(&version.edited_at, time::now())))
        });
        let before = versions.get(self.at + 1).and_then(|version| version.diff.as_deref());
        let body = match (&chosen.diff, chosen.deleted_at.is_some()) {
            (Some(now), false) => div().child(changed_text(before.unwrap_or(now), now, p)).into_any_element(),
            _ => muted("This version was deleted.").into_any_element(),
        };
        vstack(12.)
            .child(div().id("versions").max_h(px(180.)).overflow_y_scroll().child(vstack(2.).children(list)))
            .child(
                div()
                    .id("version-text")
                    .max_h(px(360.))
                    .overflow_y_scroll()
                    .p(px(12.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(color(p.border_default))
                    .child(body),
            )
            .into_any_element()
    }
}

/// The names behind a reaction, asked for when the pointer rests on it.
struct WhoReacted {
    account: u64,
    key: String,
    content: &'static str,
}

impl WhoReacted {
    fn new(account: u64, node: &str, content: &'static str, cx: &mut Context<Self>) -> Self {
        let want = comment_tools::reactors(node);
        let key = want.key();
        cx.subscribe(&hub(cx).clone(), |this: &mut Self, _, change: &Change, cx| {
            if matches!(change, Change::Page(account, key) if *account == this.account && *key == this.key) {
                cx.notify();
            }
        })
        .detach();
        if !node.is_empty() {
            hub(cx).read(cx).engine.want(account, want, Priority::Now, super::FRESH);
        }
        Self { account, key, content }
    }
}

fn names(people: &[&str], total: u64) -> String {
    let more = total.saturating_sub(people.len() as u64);
    match (people, more) {
        ([], 0) => "Nobody anymore".into(),
        ([], n) => format!("{n} people"),
        ([one], 0) => (*one).into(),
        ([first @ .., last], 0) => format!("{} and {last}", first.join(", ")),
        (all, n) => format!("{} and {n} more", all.join(", ")),
    }
}

impl Render for WhoReacted {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let saved = hub(cx).read(cx).store.page_as::<ReactorsAnswer>(self.account, &self.key).ok().flatten();
        let text = saved.as_ref().and_then(|answer| answer.of(self.content)).map(|(people, n)| names(&people, n));
        div()
            .max_w(px(320.))
            .mt(px(8.))
            .px(px(8.))
            .py(px(4.))
            .rounded(px(6.))
            .bg(color(p.bg_emphasis))
            .text_color(color(p.fg_on_emphasis))
            .text_size(px(12.))
            .child(text.unwrap_or_else(|| "Loading…".into()))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn quotes_and_links() {
        assert_eq!(reply_quote("Hello world", "world"), "> world\n\n");
        assert_eq!(reply_quote("Hello world", "elsewhere"), "> Hello world\n\n");
        assert_eq!(quoted(" one\n\ntwo "), "> one\n>\n> two\n\n");
        assert_eq!(quoted("  "), "");
        assert_eq!(
            report_link("ada", "https://github.com/a/b/issues/1#issuecomment-2"),
            "https://github.com/contact/report-content?report=ada&content_url=\
             https%3A%2F%2Fgithub.com%2Fa%2Fb%2Fissues%2F1%23issuecomment-2"
        );
    }

    #[test]
    fn a_version_shows_what_changed_word_by_word() {
        let pieces = changes("one two three", "one 2 three");
        let read = |tag| pieces.iter().filter(|(t, _)| *t == tag).map(|(_, s)| s.as_str()).collect::<String>();
        assert_eq!((read(ChangeTag::Delete), read(ChangeTag::Insert)), ("two".into(), "2".into()));
        assert_eq!(read(ChangeTag::Equal), "one  three");
    }

    #[test]
    fn names_of_a_reaction() {
        assert_eq!(names(&["ada"], 1), "ada");
        assert_eq!(names(&["ada", "sam", "mona"], 3), "ada, sam and mona");
        assert_eq!(names(&["ada", "sam"], 40), "ada, sam and 38 more");
    }
}
