//! One discussion: the question or topic, its answer, a poll, and comments with their replies.

use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    rc::Rc,
    time::{Duration, Instant},
};

use github::{
    discussions::{Author, Comment, Comments, Discussion, Poll},
    models::User,
};
use gpui_kit::{prelude::*, *};
use render::html::Block;
use serde_json::Value;
use store::Change;
use sync::{
    Priority, Want,
    discussions::{self as wants, PENDING, Part},
};
use ui::{
    ActiveLook, Button, ButtonVariants, DropdownMenu, Octicon, PopupMenuItem, Scrollbar, Spinner, TextBetween, color,
    keep_selection, octicon, time,
};

use super::{
    FRESH, emoji_tile,
    talk::{Talking, Writing, draft_key},
};
use crate::{
    Page, Route, SettingsChanged,
    bits::{
        code_title_text, face, grouped, gutter, hstack, label_chip, leads_to, login, page_column, page_room, strong,
        tag, vstack,
    },
    cards::{self, Subject},
    code::SendComment,
    content::{Draw, FindMark, OnFold, scan_block, text_between},
    document::Fold,
    find::{self, Find, Findable, LeftOut},
    hub,
    route::Mark,
    search::Refresh,
    thread::role_name,
};

const SIDE: f32 = 256.;
const SIDE_GAP: f32 = 24.;
/// How far replies are from the left of their comment.
const INDENT: f32 = 24.;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Order {
    #[default]
    Oldest,
    Newest,
    Top,
}

const ORDERS: [(Order, &str); 3] = [(Order::Oldest, "Oldest"), (Order::Newest, "Newest"), (Order::Top, "Top")];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Question,
    /// The answer once more, right below the question.
    Answer,
    Comment,
    Reply,
}

pub(super) struct Post {
    pub kind: Kind,
    pub comment: Comment,
    blocks: Rc<Vec<Block>>,
}

/// What the list draws. The numbers are places in `posts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Line {
    Head(usize),
    Block(usize, usize),
    Foot(usize),
    /// Replies that GitHub has but didn't send.
    MoreReplies(usize, u64),
    /// The end of a comment with its replies.
    End,
    Order,
    /// How many comments are missing here.
    Gap(u64),
    /// The field that is open below a comment, or in its place.
    Field(usize),
    /// The button that opens a field for a reply.
    Reply(usize),
    Composer,
}

/// Both ends of a long discussion, without doubles, and how many are missing after the first part.
fn joined(first: Vec<Comment>, last: Vec<Comment>, total: u64) -> (Vec<Comment>, usize, u64) {
    let mut seen = HashSet::new();
    let mut all: Vec<_> = first.into_iter().filter(|c| seen.insert(c.id.clone())).collect();
    let front = all.len();
    all.extend(last.into_iter().filter(|c| seen.insert(c.id.clone())));
    let missing = total.saturating_sub(all.len() as u64);
    (all, front, missing)
}

/// The order to show comments in, and before which of them something is missing.
fn arranged(mut all: Vec<Comment>, front: usize, order: Order) -> (Vec<Comment>, usize) {
    let len = all.len();
    match order {
        Order::Oldest => (all, front),
        Order::Newest => {
            all.reverse();
            (all, len - front)
        }
        Order::Top => {
            all.sort_by_key(|c| Reverse(c.upvote_count));
            (all, len)
        }
    }
}

pub(super) fn user(author: Option<&Author>) -> User {
    let ghost = Author { login: "ghost".into(), ..Default::default() };
    let author = author.unwrap_or(&ghost);
    User { login: author.login.clone(), avatar_url: author.avatar_url.clone(), ..Default::default() }
}

pub(super) fn emoji(content: &str) -> &'static str {
    match content {
        "THUMBS_UP" => "👍",
        "THUMBS_DOWN" => "👎",
        "LAUGH" => "😄",
        "HOORAY" => "🎉",
        "CONFUSED" => "😕",
        "HEART" => "❤️",
        "ROCKET" => "🚀",
        _ => "👀",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum FindHit {
    Title(usize),
    Block { id: String, block: usize, index: usize },
}

#[derive(Default)]
struct FindLeft {
    gap: u64,
    hidden_comments: Vec<String>,
    closed_folds: Vec<Fold>,
}

pub struct DiscussionPage {
    pub(super) account: u64,
    pub(super) repo: String,
    pub(super) number: u64,
    pub(super) discussion: Option<Discussion>,
    /// Whether the user can push to the repository.
    pub(super) can_write: bool,
    pub(super) posts: Vec<Post>,
    pub(super) lines: Vec<Line>,
    /// The cursors that "Load more" went on from.
    after: Vec<String>,
    /// Where the next one goes on.
    next: Option<String>,
    order: Order,
    /// Parsed HTML by the id of its post.
    parsed: HashMap<String, (String, Rc<Vec<Block>>)>,
    folds: HashSet<Fold>,
    /// Hidden comments that are shown anyway.
    shown: HashSet<String>,
    pub(super) keys: HashSet<String>,
    pub(super) list: ListState,
    /// The comment that a link points to, while it is looked for, and its id once it was found.
    aim: crate::aim::Aim,
    marked: Option<String>,
    pub(super) talk: Talking,
    find: Find,
    find_hits: Vec<FindHit>,
    find_left: FindLeft,
    focus: FocusHandle,
    seen: Instant,
}

impl DiscussionPage {
    pub fn new(account: u64, repo: String, number: u64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = hub(cx).clone();
        cx.subscribe(&hub, |this, _, change: &Change, cx| match change {
            Change::Page(account, key) if *account == this.account && this.keys.contains(key) => {
                this.load(None, cx);
                this.labels_changed(cx);
            }
            Change::Outbox(account) if *account == this.account => this.look_at_outbox(cx),
            _ => {}
        })
        .detach();
        cx.subscribe(&hub, |this, _, _: &SettingsChanged, cx| {
            this.list.remeasure();
            cx.notify();
        })
        .detach();
        let draft = hub.read(cx).store.setting(&draft_key(account, &repo, number)).ok().flatten().unwrap_or_default();
        let talk = Talking::new(account, &repo, draft, window, cx);
        let mut this = Self {
            account,
            repo,
            number,
            discussion: None,
            can_write: false,
            posts: vec![],
            lines: vec![],
            after: vec![],
            next: None,
            order: Order::default(),
            parsed: HashMap::new(),
            folds: HashSet::new(),
            shown: HashSet::new(),
            keys: HashSet::new(),
            list: ListState::new(0, ListAlignment::Top, px(800.)),
            aim: Default::default(),
            marked: None,
            talk,
            find: Find::new("Find in discussion…", window, cx),
            find_hits: vec![],
            find_left: FindLeft::default(),
            focus: cx.focus_handle(),
            seen: Instant::now(),
        };
        this.connect_talk(cx);
        this.load(Some(FRESH), cx);
        this
    }

    fn read(&mut self, want: &Want, max_age: Option<u64>, cx: &App) -> Option<Rc<Value>> {
        let new = self.keys.insert(want.key());
        if let Some(max_age) = max_age.or(new.then_some(FRESH)) {
            hub(cx).read(cx).engine.want(self.account, want.clone(), Priority::Now, max_age);
        }
        hub(cx).read(cx).saved::<Value>(self.account, want)
    }

    pub(super) fn load(&mut self, max_age: Option<u64>, cx: &mut Context<Self>) {
        let want = wants::discussion(&self.repo, self.number);
        let answer = self.read(&want, max_age, cx);
        let permission = answer.as_ref().and_then(|a| a.pointer("/repository/viewerPermission")?.as_str());
        self.can_write = matches!(permission, Some("ADMIN" | "MAINTAIN" | "WRITE"));
        self.discussion = answer.and_then(|a| Discussion::read(&a));
        // Its categories, for the menu that changes it.
        self.read(&wants::about(&self.repo), max_age, cx);
        let Some(discussion) = self.discussion.clone() else { return self.arrange(cx) };
        let mut first: Vec<Comment> = discussion.comments.nodes.into_iter().flatten().collect();
        let mut info = discussion.comments.page_info;
        let mut last = vec![];
        if info.has_next_page {
            let want = wants::comments(&self.repo, self.number, &Part::Last);
            let answer = self.read(&want, max_age, cx).and_then(|a| Comments::read(&a));
            last = answer.map(|c| c.nodes.into_iter().flatten().collect()).unwrap_or_default();
        }
        for cursor in self.after.clone() {
            let want = wants::comments(&self.repo, self.number, &Part::After(cursor));
            let Some(more) = self.read(&want, max_age, cx).and_then(|a| Comments::read(&a)) else { break };
            first.extend(more.nodes.into_iter().flatten());
            info = more.page_info;
        }
        self.next = info.end_cursor.filter(|_| info.has_next_page);
        if let Some(discussion) = &mut self.discussion {
            let (all, front, missing) = joined(first, last, discussion.comments.total_count);
            discussion.comments.nodes = all.into_iter().map(Some).collect();
            self.arrange_with(front, missing, cx);
        }
    }

    fn post(&mut self, kind: Kind, comment: Comment) -> usize {
        // GitHub hasn't drawn it yet.
        let html = match comment.body_html.is_empty() && !comment.body.is_empty() {
            true => render::preview(&comment.body, true),
            false => comment.body_html.clone(),
        };
        let known = self.parsed.get(&comment.id).filter(|(old, _)| *old == html);
        let blocks = match known {
            Some((_, blocks)) => blocks.clone(),
            None => {
                let blocks = Rc::new(render::html::parse(&html));
                self.parsed.insert(comment.id.clone(), (html, blocks.clone()));
                blocks
            }
        };
        self.posts.push(Post { kind, comment, blocks });
        self.posts.len() - 1
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        self.arrange_with(0, 0, cx);
    }

    fn post_lines(&self, post: usize, lines: &mut Vec<Line>) {
        lines.push(Line::Head(post));
        let Post { kind, comment, blocks } = &self.posts[post];
        if *kind != Kind::Answer && self.writes(&Writing::Change(comment.id.clone())) {
            lines.push(Line::Field(post));
        } else if comment.deleted_at.is_none() && (!comment.is_minimized || self.shown.contains(&comment.id)) {
            lines.extend((0..blocks.len()).map(|b| Line::Block(post, b)));
            lines.push(Line::Foot(post));
        }
    }

    /// `front` comments come before a gap of `missing` ones.
    fn arrange_with(&mut self, front: usize, missing: u64, cx: &mut Context<Self>) {
        self.posts.clear();
        let mut lines = vec![];
        if let Some(d) = self.discussion.clone() {
            let question = Comment {
                id: d.id,
                url: d.url,
                body: d.body,
                body_html: d.body_html,
                created_at: d.created_at,
                last_edited_at: d.last_edited_at,
                author: d.author,
                author_association: d.author_association,
                upvote_count: d.upvote_count,
                viewer_has_upvoted: d.viewer_has_upvoted,
                viewer_can_upvote: d.viewer_can_upvote,
                viewer_can_update: d.viewer_can_update,
                viewer_can_react: d.viewer_can_react,
                reaction_groups: d.reaction_groups,
                ..Default::default()
            };
            let at = self.post(Kind::Question, question);
            self.post_lines(at, &mut lines);
            lines.push(Line::End);
            if let Some(answer) = d.answer {
                let at = self.post(Kind::Answer, answer);
                self.post_lines(at, &mut lines);
                lines.push(Line::End);
            }
            lines.push(Line::Order);
            let all = d.comments.nodes.into_iter().flatten().collect();
            let (all, gap) = arranged(all, front, self.order);
            let count = all.len();
            for (i, mut comment) in all.into_iter().enumerate() {
                if missing > 0 && i == gap {
                    lines.push(Line::Gap(missing));
                }
                let replies = std::mem::take(&mut comment.replies);
                let at = self.post(Kind::Comment, comment);
                self.post_lines(at, &mut lines);
                let left = replies.total_count.saturating_sub(replies.nodes.len() as u64);
                for reply in replies.nodes.into_iter().flatten() {
                    let reply = self.post(Kind::Reply, reply);
                    self.post_lines(reply, &mut lines);
                }
                if left > 0 {
                    lines.push(Line::MoreReplies(at, left));
                }
                let top = &self.posts[at].comment;
                if self.writes(&Writing::Reply(top.id.clone())) {
                    lines.push(Line::Field(at));
                } else if self.may_write() && top.deleted_at.is_none() && !top.id.starts_with(PENDING) {
                    lines.push(Line::Reply(at));
                }
                lines.push(Line::End);
            }
            if missing > 0 && gap >= count {
                lines.push(Line::Gap(missing));
            }
            lines.push(Line::Composer);
        }
        self.set_people(cx);
        let same = self.lines.iter().zip(&lines).take_while(|(a, b)| a == b).count();
        self.list.splice(same..self.lines.len(), lines.len() - same);
        self.list.remeasure();
        self.lines = lines;
        self.look_for_aimed(cx);
        find::refresh(self, cx);
        cx.notify();
    }

    fn aim(&mut self) -> &mut crate::aim::Aim {
        &mut self.aim
    }

    /// Goes to the comment that a link points to, and loads more of them until it is there.
    fn look_for_aimed(&mut self, cx: &mut Context<Self>) {
        let Some(Mark::Discussion(id)) = self.aim.mark else { return };
        let end = format!("#discussioncomment-{id}");
        let found = self.posts.iter().find(|p| p.kind != Kind::Answer && p.comment.url.ends_with(&end));
        let Some(id) = found.map(|p| p.comment.id.clone()) else {
            // After the page has settled, because loading arranges it again.
            if self.next.as_ref().is_some_and(|next| !self.after.contains(next)) {
                cx.spawn(async move |this, cx| drop(this.update(cx, |this, cx| this.load_more(cx)))).detach();
            }
            return;
        };
        let go = self.aim.found(&self.list);
        self.marked = Some(id.clone());
        if self.shown.insert(id.clone()) {
            self.load(None, cx);
        }
        if go {
            self.jump(&id, cx);
        }
    }

    fn set_order(&mut self, order: Order, cx: &mut Context<Self>) {
        self.order = order;
        self.load(None, cx);
    }

    fn load_more(&mut self, cx: &mut Context<Self>) {
        if let Some(next) = self.next.clone().filter(|next| !self.after.contains(next)) {
            self.after.push(next);
            self.load(None, cx);
        }
    }

    /// Goes to a comment, if it is loaded.
    fn jump(&mut self, id: &str, cx: &mut Context<Self>) {
        let here = |line: &Line| matches!(line, Line::Head(at) if self.posts[*at].kind != Kind::Answer && self.posts[*at].comment.id == id);
        if let Some(item_ix) = self.lines.iter().position(here) {
            self.list.scroll_to(ListOffset { item_ix, offset_in_item: px(0.) });
            cx.notify();
        }
    }

    fn text_between(&self, from: u64, to: u64, cx: &App) -> Vec<SharedString> {
        text_between(from, to, cx, |i| {
            let Line::Block(post, b) = *self.lines.get(i as usize)? else { return None };
            let draw = Draw::new(self.account, post as u64 + 1, &self.folds, Rc::new(|_, _, _| {}), 0.);
            Some((draw.at(b, i), self.posts[post].blocks.get(b)?))
        })
    }

    // Drawing

    fn head(&self, at: usize, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let Post { kind, comment, .. } = &self.posts[at];
        let muted = |text: String| div().flex_none().text_color(color(p.fg_muted)).child(text);
        if comment.deleted_at.is_some() {
            return hstack(8.)
                .px(px(16.))
                .py(px(12.))
                .child(octicon(Octicon::Trash, p.fg_muted))
                .child(muted("This comment was deleted.".into()));
        }
        let who = user(comment.author.as_ref());
        let sending = comment.id.starts_with(PENDING);
        let when = if sending { "Sending…".into() } else { time::ago(&comment.created_at, time::now()) };
        let when = match kind {
            Kind::Answer => "answered".to_string(),
            _ if comment.last_edited_at.is_some() => format!("{when} · edited"),
            _ => when,
        };
        let hidden = comment.is_minimized.then(|| {
            let (id, shown) = (comment.id.clone(), self.shown.contains(&comment.id));
            let reason = comment.minimized_reason.as_deref().unwrap_or("hidden").to_lowercase().replace('_', " ");
            let button = Button::new(("hidden", at)).small().ghost().label(if shown { "Hide" } else { "Show" });
            hstack(8.).child(muted(format!("Hidden as {reason}"))).child(button.on_click(cx.listener(
                move |this, _, _, cx| {
                    if !this.shown.remove(&id) {
                        this.shown.insert(id.clone());
                    }
                    this.load(None, cx);
                },
            )))
        });
        let answered = |text: &'static str| {
            hstack(4.)
                .flex_none()
                .text_color(color(p.fg_success))
                .child(octicon(Octicon::CheckCircleFill, p.fg_success))
                .child(text)
        };
        let size = if *kind == Kind::Reply { 20. } else { 24. };
        hstack(8.)
            .px(px(16.))
            .pt(px(if *kind == Kind::Reply { 8. } else { 14. }))
            .pb(px(8.))
            .children((*kind == Kind::Answer).then(|| octicon(Octicon::CheckCircleFill, p.fg_success)))
            .child(face(self.account, &who, size, cx))
            .child(login(self.account, &who.login))
            .child(muted(when))
            .child(div().flex_1())
            .children(hidden)
            .children((*kind != Kind::Answer && comment.is_answer).then(|| answered("Answer")))
            .children(role_name(&comment.author_association).map(|role| tag(role, p.fg_muted, p.border_default)))
            .children(self.more(at, cx))
    }

    fn poll(&self, poll: &Poll, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let total = poll.total_vote_count.max(1);
        let open = poll.viewer_can_vote && !poll.viewer_has_voted;
        let options = poll.options.iter().map(|option| {
            let share = option.total_vote_count as f32 / total as f32;
            let mine = option.viewer_has_voted;
            let bar = if mine { p.bg_accent_emphasis } else { p.fg_muted };
            let track = div()
                .h(px(8.))
                .w_full()
                .rounded_full()
                .bg(color(p.bg_neutral_muted))
                .child(div().h_full().w(relative(share)).rounded_full().bg(color(bar)));
            vstack(4.)
                .child(
                    hstack(6.)
                        .child(option.option.clone())
                        .children(mine.then(|| octicon(Octicon::CheckCircleFill, p.fg_accent)))
                        .child(div().flex_1())
                        .child(div().text_color(color(p.fg_muted)).child(format!("{:.0}%", share * 100.))),
                )
                .child(track)
        });
        let options: Vec<_> = options.collect();
        let votes = match poll.total_vote_count {
            1 => "1 vote".to_string(),
            n => format!("{} votes", grouped(n)),
        };
        vstack(12.)
            .p(px(16.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .child(strong(poll.question.clone()))
            .map(|d| if open { d.child(self.choices(poll, cx)) } else { d.children(options) })
            .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(votes))
    }

    fn foot(&self, at: usize, cx: &mut Context<Self>) -> Div {
        let Post { kind, comment, .. } = &self.posts[at];
        if *kind == Kind::Answer {
            let id = comment.id.clone();
            let go = Button::new("full-answer").small().label("See full answer");
            let go = go.on_click(cx.listener(move |this, _, _, cx| this.jump(&id, cx)));
            return hstack(0.).px(px(16.)).pb(px(14.)).child(go);
        }
        let poll = self.discussion.as_ref().filter(|_| *kind == Kind::Question).and_then(|d| d.poll.as_ref());
        vstack(12.)
            .px(px(16.))
            .pb(px(14.))
            .children(poll.map(|poll| self.poll(poll, cx)))
            .when(!comment.id.starts_with(PENDING), |d| d.child(self.pills(at, cx)))
    }

    fn order_bar(&self, cx: &mut Context<Self>) -> Div {
        let (now, view) = (self.order, cx.weak_entity());
        let total = self.discussion.as_ref().map_or(0, |d| d.comments.total_count);
        let words = if total == 1 { "1 comment".into() } else { format!("{} comments", grouped(total)) };
        let name = ORDERS.iter().find(|o| o.0 == now).map_or("", |o| o.1);
        let menu = Button::new("order-comments").small().label(format!("Sort: {name}")).dropdown_caret(true);
        let menu = menu.dropdown_menu(move |mut menu, _, _| {
            for (order, name) in ORDERS {
                let view = view.clone();
                menu = menu.item(PopupMenuItem::new(name).checked(order == now).on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.set_order(order, cx));
                }));
            }
            menu
        });
        hstack(8.)
            .pt(px(8.))
            .pb(px(16.))
            .child(strong(words).text_size(px(16.)))
            .child(div().flex_1())
            .when(total > 1, |d| d.child(menu))
    }

    fn line(&self, index: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let Some(line) = self.lines.get(index).copied() else { return div().into_any_element() };
        let beside = if beside(window) { SIDE + SIDE_GAP } else { 0. };
        let inner = match line {
            Line::Head(at) => self.head(at, cx),
            Line::Block(at, b) => {
                let view = cx.weak_entity();
                let on_fold: OnFold = Rc::new(move |fold, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        if !this.folds.remove(&fold) {
                            this.folds.insert(fold);
                        }
                        this.list.remeasure();
                        find::refresh(this, cx);
                        cx.notify();
                    });
                });
                let indent = if self.posts[at].kind == Kind::Reply { INDENT } else { 0. };
                let width = (page_room(window) - beside - 34. - indent).max(200.);
                let mark = self.find.active_needle().map(|needle| {
                    let id = &self.posts[at].comment.id;
                    let current = match self.find_hits.get(self.find.current) {
                        Some(FindHit::Block { id: cur_id, block, index }) if cur_id == id && *block == b => {
                            Some(*index)
                        }
                        _ => None,
                    };
                    FindMark { needle, current }
                });
                let mut draw = Draw::new(self.account, at as u64 + 1, &self.folds, on_fold, width)
                    .autolinks(crate::autolink::of(self.account, &self.repo, cx))
                    .find(mark)
                    .at(b, index as u64);
                div().px(px(16.)).pb(px(12.)).child(draw.block(&self.posts[at].blocks[b], Some(window), cx))
            }
            Line::Foot(at) => self.foot(at, cx),
            Line::MoreReplies(at, left) => {
                let url = self.posts[at].comment.url.clone();
                let label = format!("{left} more replies on GitHub");
                let more = crate::leave::outside(("more-replies", at), label, crate::Gap::Discussions, url);
                hstack(0.).px(px(16.)).pb(px(12.)).child(more.small())
            }
            Line::End => div().h(px(20.)).child(
                div().h(px(6.)).border_x_1().border_b_1().rounded_b(px(6.)).border_color(color(p.border_default)),
            ),
            Line::Order => self.order_bar(cx),
            Line::Field(_) => self.field(window, cx),
            Line::Reply(at) => self.reply_button(at, cx),
            Line::Composer => match &self.discussion {
                Some(d) => self.composer(d, cx),
                None => div(),
            },
            Line::Gap(missing) => {
                let asked =
                    self.after.last().map(|c| wants::comments(&self.repo, self.number, &Part::After(c.clone())));
                let engine = &hub(cx).read(cx).engine;
                let loading = asked.is_some_and(|w| engine.page_state(self.account, &w.key()).loading);
                let label = format!("Load more: {} not shown", grouped(missing));
                let more = Button::new("more-comments").label(label).loading(loading);
                let more = more.on_click(cx.listener(|this, _, _, cx| this.load_more(cx)));
                hstack(0.).justify_center().pb(px(20.)).child(more)
            }
        };
        let post = match line {
            Line::Head(at) | Line::Block(at, _) | Line::Foot(at) | Line::MoreReplies(at, _) => {
                Some(self.posts[at].kind)
            }
            Line::Field(at) | Line::Reply(at) => Some(self.posts[at].kind),
            _ => None,
        };
        let reply = post == Some(Kind::Reply);
        let first = matches!(line, Line::Head(_)) && !reply;
        let inner = inner
            .w_full()
            .when(reply, |d| d.pl(px(16. + INDENT)))
            .when(reply && matches!(line, Line::Head(_)), |d| d.border_t_1().border_color(color(p.border_muted)));
        let marked = match line {
            Line::Head(at) | Line::Block(at, _) | Line::Foot(at) => {
                self.posts[at].kind != Kind::Answer && self.marked.as_ref() == Some(&self.posts[at].comment.id)
            }
            _ => false,
        };
        let content = match post {
            Some(_) => vstack(0.)
                .w_full()
                .border_x_1()
                .border_color(color(if marked { p.border_accent_emphasis } else { p.border_default }))
                .when(marked, |d| d.bg(color(p.bg_accent_muted)))
                .when(first, |d| d.border_t_1().rounded_t(px(6.)))
                .child(inner.min_w_0()),
            None => inner,
        };
        self.column(index, content, beside, window)
    }

    fn column(&self, index: usize, content: Div, beside: f32, window: &Window) -> AnyElement {
        let column = page_column(window).pr(gutter(window) + px(beside)).flex().flex_col();
        div()
            .id(("line", index))
            .w_full()
            .when(index == 0, |d| d.pt(px(20.)))
            .child(column.child(content.w_full()))
            .into_any_element()
    }

    fn top(&self, d: &Discussion, window: &Window, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let who = d.author.as_ref().map_or("ghost", |a| &a.login);
        let verb = if d.category.is_answerable { "asked" } else { "started" };
        let list = Route::Discussions {
            repo: self.repo.clone(),
            category: d.category.slug.clone(),
            query: crate::route::OPEN_DISCUSSIONS.into(),
        };
        let category = div().id("its-category").aria_label(d.category.name.clone()).text_color(color(p.fg_link));
        let category = leads_to(category, self.account, list).hover(|s| s.underline()).child(d.category.name.clone());
        let state = if d.closed {
            let why = match d.state_reason.as_deref() {
                Some("RESOLVED") => "Closed as resolved",
                Some("OUTDATED") => "Closed as outdated",
                Some("DUPLICATE") => "Closed as duplicate",
                _ => "Closed",
            };
            Some((why, p.fg_done))
        } else {
            match d.is_answered {
                Some(true) => Some(("Answered", p.fg_success)),
                Some(false) if d.category.is_answerable => Some(("Unanswered", p.fg_muted)),
                _ => None,
            }
        };
        let title_needle = self.find.active_needle();
        let title_current = match self.find_hits.get(self.find.current) {
            Some(FindHit::Title(occ)) => Some(*occ),
            _ => None,
        };
        let title = div().text_size(px(26.)).line_height(px(34.)).child(crate::bits::code_title_rich(
            "discussion-title-text",
            1,
            &d.title,
            Some(d.number),
            title_needle,
            title_current,
            cx,
        ));
        let meta = hstack(6.)
            .flex_wrap()
            .text_color(color(p.fg_muted))
            .children(state.map(|(text, hex)| tag(text, hex, hex)))
            .children(d.locked.then(|| tag("Locked", p.fg_muted, p.border_default)))
            .child(login(self.account, who))
            .child(format!("{verb} {} in", time::ago(&d.created_at, time::now())))
            .child(category);
        let title = self.title_field(cx).unwrap_or(title);
        let words = vstack(6.).flex_1().min_w_0().child(title).child(meta);
        let row = div().flex().gap(px(12.)).child(emoji_tile(&d.category.emoji(), 40., p)).child(words);
        let line = row.py(px(20.)).border_b_1().border_color(color(p.border_muted));
        page_column(window).flex_none().child(line)
    }

    fn side(&self, d: &Discussion, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let part = |title: &'static str, button: Option<AnyElement>, inner: Div| {
            let title = strong(title).flex_1().text_size(px(12.)).text_color(color(p.fg_muted));
            vstack(8.)
                .pb(px(16.))
                .border_b_1()
                .border_color(color(p.border_muted))
                .child(hstack(4.).min_h(px(24.)).child(title).children(button))
                .child(inner)
        };
        let labels: Vec<_> = d
            .labels
            .iter()
            .map(|l| {
                cards::pointed(
                    label_chip(l, p),
                    self.account,
                    Subject::Label { repo: self.repo.clone(), name: l.name.clone() },
                )
            })
            .collect();
        let labels = match labels.is_empty() {
            true => div().text_size(px(12.)).child("None yet"),
            false => div().flex().flex_wrap().gap(px(4.)).children(labels),
        };
        let mut seen = HashSet::new();
        let authors = self.posts.iter().filter_map(|post| post.comment.author.as_ref());
        let people: Vec<_> = authors.filter(|a| seen.insert(a.login.clone())).collect();
        let faces: Vec<_> = people.iter().take(20).map(|a| face(self.account, &user(Some(a)), 26., cx)).collect();
        let words = match d.viewer_subscription.as_str() {
            "SUBSCRIBED" => "You're subscribed to this discussion.",
            "IGNORED" => "You ignore this discussion.",
            _ => "You're not subscribed to this discussion.",
        };
        let subscribe = hstack(0.).child(self.subscribe_button(d, cx));
        let notifications = vstack(8.).text_size(px(12.)).child(subscribe).child(words);
        let category = hstack(6.).child(d.category.emoji()).child(d.category.name.clone());
        vstack(16.)
            .w(px(SIDE))
            .pt(px(20.))
            .child(part("Category", self.category_menu(d, cx), category))
            .child(part("Labels", self.labels_button(d, cx).map(|b| b.into_any_element()), labels))
            .child(part("Participants", None, div().flex().flex_wrap().gap(px(4.)).children(faces)))
            .child(part("Notifications", None, notifications))
            .children(self.last_buttons(d, cx))
    }

    fn body(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(d) = &self.discussion else {
            let key = wants::discussion(&self.repo, self.number).key();
            let state = hub(cx).read(cx).engine.page_state(self.account, &key);
            let inner = match state.error {
                Some(error) => vstack(10.)
                    .items_center()
                    .child(crate::refused::failed(self.account, &error, Octicon::Alert, cx))
                    .child(
                        Button::new("try-again")
                            .small()
                            .label("Try again")
                            .on_click(cx.listener(|this, _, _, cx| this.load(Some(0), cx))),
                    )
                    .into_any_element(),
                None => Spinner::new().into_any_element(),
            };
            return div().flex_1().py(px(80.)).flex().justify_center().child(inner).into_any_element();
        };
        let view = cx.entity();
        let rows = list(self.list.clone(), move |i, window, cx| view.update(cx, |this, cx| this.line(i, window, cx)));
        let view = cx.entity();
        let between: TextBetween = Rc::new(move |from, to, cx| view.read(cx).text_between(from, to, cx));
        let name = format!("discussion {}", cx.entity_id());
        let side = beside(window).then(|| {
            let column = page_column(window).flex().justify_end().child(self.side(d, cx));
            div().absolute().top_0().left_0().right_0().child(column)
        });
        let rows = div()
            .relative()
            .flex_1()
            .min_h_0()
            .children(side)
            .child(keep_selection(name, between, rows.size_full()))
            .child(Scrollbar::vertical(&self.list));
        let trouble = crate::refused::banners(&self.talk.refused, cx)
            .map(|banners| page_column(window).flex_none().child(banners.pt(px(12.))));
        let top = self.top(d, window, cx);
        vstack(0.).flex_1().min_h_0().child(top).children(trouble).child(rows).into_any_element()
    }
}

/// Whether there's room for the column at the right.
fn beside(window: &Window) -> bool {
    window.viewport_size().width >= px(1012.)
}

impl Focusable for DiscussionPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for DiscussionPage {
    fn route(&self) -> Option<Route> {
        Some(Route::Discussion { repo: self.repo.clone(), number: self.number })
    }

    fn point(&mut self, mark: Mark, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        let list = self.list.clone();
        self.aim.start(mark, &list, Self::aim, cx);
        self.load(None, cx);
    }

    fn title(&self, _: &App) -> SharedString {
        match &self.discussion {
            Some(d) => d.title.clone().into(),
            None => Route::Discussion { repo: self.repo.clone(), number: self.number }.title().into(),
        }
    }

    fn heading(&self, _: &App) -> SharedString {
        format!("{} · Discussion #{}", self.repo.replace('/', " / "), self.number).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::CommentDiscussion, cx.palette().fg_muted)
    }
}

impl Findable for DiscussionPage {
    fn find(&mut self) -> &mut Find {
        &mut self.find
    }

    fn look(&mut self, needle: &str, _cx: &mut Context<Self>) -> usize {
        let prev = self.find_hits.get(self.find.current).cloned();
        self.find_hits.clear();
        self.find_left = FindLeft::default();
        if needle.is_empty() {
            return 0;
        }
        if let Some(d) = &self.discussion {
            let title = code_title_text(&d.title);
            for occ in 0..find::matches(&title, needle).len() {
                self.find_hits.push(FindHit::Title(occ));
            }
        }
        let mut seen_blocks: HashSet<(String, usize)> = HashSet::new();
        let mut seen_hidden: HashSet<String> = HashSet::new();
        for line in &self.lines {
            match *line {
                Line::Block(at, b) => {
                    let post = &self.posts[at];
                    if !seen_blocks.insert((post.comment.id.clone(), b)) {
                        continue;
                    }
                    if let Some(block) = post.blocks.get(b) {
                        let scan = scan_block(at as u64 + 1, b, block, &self.folds, needle);
                        for occ in 0..scan.matches {
                            self.find_hits.push(FindHit::Block { id: post.comment.id.clone(), block: b, index: occ });
                        }
                        self.find_left.closed_folds.extend(scan.closed_folds);
                    }
                }
                Line::Head(at) => {
                    let c = &self.posts[at].comment;
                    if c.deleted_at.is_none()
                        && c.is_minimized
                        && !self.shown.contains(&c.id)
                        && seen_hidden.insert(c.id.clone())
                    {
                        self.find_left.hidden_comments.push(c.id.clone());
                    }
                }
                Line::Gap(missing) => {
                    self.find_left.gap += missing;
                }
                _ => {}
            }
        }
        self.find.current = find::keep_current(prev.as_ref(), &self.find_hits);
        self.find_hits.len()
    }

    fn go(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(hit) = self.find_hits.get(index) else { return };
        match hit {
            FindHit::Title(_) => {
                self.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.) });
            }
            FindHit::Block { id, block, .. } => {
                let row = self.lines.iter().position(|line| match *line {
                    Line::Block(at, b) => b == *block && self.posts[at].comment.id == *id,
                    _ => false,
                });
                if let Some(item_ix) = row {
                    self.list.scroll_to(ListOffset { item_ix, offset_in_item: px(0.) });
                }
            }
        }
        cx.notify();
    }

    fn left_out(&self, cx: &Context<Self>) -> Option<LeftOut> {
        let gap = self.find_left.gap;
        let hidden = self.find_left.hidden_comments.len();
        let folds = self.find_left.closed_folds.len();
        if gap == 0 && hidden == 0 && folds == 0 {
            return None;
        }
        let folded = hidden + folds;
        let (text, action) = match (gap, folded) {
            (g, 0) => (format!("{g} {} not loaded", if g == 1 { "comment is" } else { "comments are" }), "Load more"),
            (0, f) => {
                (format!("{f} {} aren't searched", if f == 1 { "folded item" } else { "folded items" }), "Unfold")
            }
            (g, f) => (format!("{g} not loaded and {f} folded aren't searched"), "Show"),
        };
        let view = cx.weak_entity();
        Some(LeftOut {
            text: text.into(),
            action: action.into(),
            open: Rc::new(move |_, cx| {
                let _ = view.update(cx, |this, cx| {
                    let left = std::mem::take(&mut this.find_left);
                    for id in left.hidden_comments {
                        this.shown.insert(id);
                    }
                    for fold in left.closed_folds {
                        if !this.folds.remove(&fold) {
                            this.folds.insert(fold);
                        }
                    }
                    this.arrange(cx);
                    if left.gap > 0 {
                        this.load_more(cx);
                    }
                });
            }),
        })
    }

    fn give_back_focus(&self, window: &mut Window, cx: &mut App) {
        self.focus.clone().focus(window, cx);
    }
}

impl Render for DiscussionPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let away = self.seen.elapsed() > Duration::from_secs(FRESH);
        self.seen = Instant::now();
        if away {
            cx.defer_in(window, |this, _, cx| this.load(Some(FRESH), cx));
        }
        let page = Route::Discussion { repo: self.repo.clone(), number: self.number }.url();
        let body = self.body(window, cx);
        div()
            .id("discussion-page")
            .key_context("Search Discussion Findable")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(color(cx.palette().bg_default))
            .on_action(cx.listener(|this, _: &SendComment, window, cx| this.send_focused(window, cx)))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.load(Some(0), cx)))
            .on_action(cx.listener(|this, _: &find::Open, window, cx| find::open(this, window, cx)))
            .on_action(cx.listener(|this, _: &find::Next, _, cx| find::step(this, true, cx)))
            .on_action(cx.listener(|this, _: &find::Previous, _, cx| find::step(this, false, cx)))
            .on_action(cx.listener(|this, _: &find::Close, window, cx| {
                find::close(this, window, cx);
            }))
            .when(self.find.open, |d| d.child(find::bar(self, "Find in discussion", cx)))
            .child(body)
            .children(self.discussion.as_ref().and_then(|_| self.aim.notice(&page, Self::aim, cx)))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn comments(ids: std::ops::Range<u64>) -> Vec<Comment> {
        ids.map(|n| Comment { id: n.to_string(), upvote_count: n % 3, ..Default::default() }).collect()
    }

    fn ids(all: &[Comment]) -> Vec<&str> {
        all.iter().map(|c| c.id.as_str()).collect()
    }

    #[test]
    fn both_ends_meet_without_doubles() {
        let (all, front, missing) = joined(comments(0..3), comments(6..8), 8);
        assert_eq!((ids(&all), front, missing), (vec!["0", "1", "2", "6", "7"], 3, 3));
        let (all, _, missing) = joined(comments(0..6), comments(4..8), 8);
        assert_eq!((all.len(), missing), (8, 0));
    }

    #[test]
    fn the_gap_moves_with_the_order() {
        let (all, front, _) = joined(comments(0..3), comments(6..8), 8);
        let (newest, gap) = arranged(all.clone(), front, Order::Newest);
        assert_eq!((ids(&newest), gap), (vec!["7", "6", "2", "1", "0"], 2));
        let (top, gap) = arranged(all, front, Order::Top);
        assert_eq!((ids(&top), gap), (vec!["2", "1", "7", "0", "6"], 5));
    }
}
