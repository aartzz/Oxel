//! Drafts: everything the user wrote and hasn't sent yet.

use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use github::{discussions::Discussion, gists::Gist, models::Issue};
use gpui_kit::{prelude::*, *};
use serde_json::Value;
use store::{Account, Change, Store};
use sync::{discussions as discussion_wants, gists as gist_wants, wants};
use ui::{ActiveLook, Button, ButtonVariants, Octicon, Scrollbar, color, octicon};

use crate::{
    Page, Route,
    bits::{EMPTY_LIST, counter, heading, hstack, list_box, one_line, page_column, row_height, strong, tag, vstack},
    hub,
};

gpui_kit::actions!(drafts, [Next, Previous, OpenDraft, Leave, Refresh]);

pub(crate) fn keys() -> Vec<crate::keys::Key> {
    use crate::keys::key;
    let nav = Some("Drafts && !Input");
    let page = Some("Drafts");
    vec![
        key("j", Next, nav, "Next draft", "Drafts"),
        key("down", Next, nav, "Next draft", "Drafts"),
        key("k", Previous, nav, "Previous draft", "Drafts"),
        key("up", Previous, nav, "Previous draft", "Drafts"),
        key("enter", OpenDraft, nav, "Open draft", "Drafts"),
        key("cmd-r", Refresh, page, "Refresh", "Drafts"),
        key("escape", Leave, page, "Go back", "Drafts"),
    ]
}

const PREFIXES: [&str; 9] = [
    "draft:",
    "new-issue:",
    "new-pull:",
    "gist-draft:",
    "gist-comment:",
    "discussion-comment:",
    "new-discussion:",
    "commit-comment:",
    "wiki-draft:",
];
const ROW_HEIGHT: f32 = 64.;
const COMPACT_ROW: f32 = 54.;
/// Cut very long drafts before shaping them as a single line.
const MAX_PREVIEW: usize = 400;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Kind {
    Comment,
    Reply,
    Edit,
    CodeComment,
    NewIssue,
    NewPull { head: String },
    Gist { id: String },
    GistComment { id: String },
    DiscussionComment,
    NewDiscussion { category: String },
    CommitComment { sha: String },
    Wiki { page: String },
}

impl Kind {
    pub(crate) fn label(&self) -> &'static str {
        match self {
            Self::Comment => "Comment",
            Self::Reply => "Reply",
            Self::Edit => "Edit",
            Self::CodeComment => "Comment on code",
            Self::NewIssue => "New issue",
            Self::NewPull { .. } => "New pull request",
            Self::Gist { .. } => "Gist",
            Self::GistComment { .. } => "Comment on a gist",
            Self::DiscussionComment => "Comment on a discussion",
            Self::NewDiscussion { .. } => "New discussion",
            Self::CommitComment { .. } => "Comment on a commit",
            Self::Wiki { .. } => "Wiki page",
        }
    }

    fn icon(&self) -> Octicon {
        match self {
            Self::Comment | Self::GistComment { .. } => Octicon::Comment,
            Self::Reply | Self::DiscussionComment | Self::NewDiscussion { .. } => Octicon::CommentDiscussion,
            Self::Edit => Octicon::Pencil,
            Self::CodeComment => Octicon::Code,
            Self::NewIssue => Octicon::IssueOpened,
            Self::NewPull { .. } => Octicon::GitPullRequest,
            Self::Gist { .. } => Octicon::CodeSquare,
            Self::CommitComment { .. } => Octicon::GitCommit,
            Self::Wiki { .. } => Octicon::Book,
        }
    }
}

/// One unsent text kept in the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Written {
    pub key: String,
    pub account: u64,
    pub kind: Kind,
    pub repo: String,
    pub number: Option<u64>,
    pub text: String,
}

impl Written {
    fn place(&self) -> String {
        if let Kind::CommitComment { sha } = &self.kind {
            let short: String = sha.chars().take(7).collect();
            format!("{}@{short}", self.repo)
        } else if let Some(number) = self.number {
            format!("{}#{number}", self.repo)
        } else if !self.repo.is_empty() {
            self.repo.clone()
        } else {
            "Gist".into()
        }
    }
}

fn is_repo(repo: &str) -> bool {
    let Some((owner, name)) = repo.split_once('/') else { return false };
    !owner.is_empty() && !name.is_empty() && !name.contains('/') && !repo.contains(':')
}

fn non_blank(text: &str) -> Option<String> {
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn title_and_body(value: &Value) -> Option<String> {
    let title = value.get("title").and_then(Value::as_str).unwrap_or_default().trim();
    let body = value.get("body").and_then(Value::as_str).unwrap_or_default().trim();
    match (title.is_empty(), body.is_empty()) {
        (true, true) => None,
        (false, true) => Some(title.into()),
        (true, false) => Some(body.into()),
        (false, false) => Some(format!("{title}\n{body}")),
    }
}

fn gist_text(value: &Value) -> Option<String> {
    let desc = value.get("description").and_then(Value::as_str).unwrap_or_default().trim();
    let file = value
        .get("files")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find_map(|file| {
            let text = file.get("text").and_then(Value::as_str).unwrap_or_default().trim();
            if !text.is_empty() {
                return Some(text);
            }
            let name = file.get("name").and_then(Value::as_str).unwrap_or_default().trim();
            (!name.is_empty()).then_some(name)
        })
        .unwrap_or_default();
    match (desc.is_empty(), file.is_empty()) {
        (true, true) => None,
        (false, true) => Some(desc.into()),
        (true, false) => Some(file.into()),
        (false, false) => Some(format!("{desc}\n{file}")),
    }
}

fn wiki_text(value: &Value, page: &str) -> Option<String> {
    let title = value.get("title").and_then(Value::as_str).unwrap_or_default().trim();
    let text = value.get("text").and_then(Value::as_str).unwrap_or_default().trim();
    let message = value.get("message").and_then(Value::as_str).unwrap_or_default().trim();
    let has_pictures = value.get("pictures").and_then(Value::as_array).is_some_and(|p| !p.is_empty());
    if title.is_empty() && text.is_empty() && message.is_empty() && !has_pictures {
        return None;
    }
    let heading = if !title.is_empty() {
        title
    } else if !page.is_empty() {
        page
    } else {
        "New wiki page"
    };
    let body = if !text.is_empty() { text } else { message };
    if body.is_empty() { Some(heading.into()) } else { Some(format!("{heading}\n{body}")) }
}

/// Parses one store setting into a draft, or `None` if it is empty, null, or unrecognized.
fn read(key: &str, json: &str) -> Option<Written> {
    let value: Value = serde_json::from_str(json).ok()?;
    if value.is_null() {
        return None;
    }
    if let Some(rest) = key.strip_prefix("draft:") {
        let (account, rest) = rest.split_once(':')?;
        let account: u64 = account.parse().ok()?;
        let (repo, tail) = rest.split_once('#')?;
        if !is_repo(repo) {
            return None;
        }
        let (number, kind, text) = if let Some((num, place)) = tail.split_once(':') {
            let number: u64 = num.parse().ok()?;
            let kind = if place.strip_prefix("reply:").is_some_and(|s| !s.is_empty()) {
                Kind::Reply
            } else if place == "edit"
                || place.strip_prefix("edit:").is_some_and(|s| !s.is_empty())
                || place.strip_prefix("edit-review:").is_some_and(|s| !s.is_empty())
            {
                Kind::Edit
            } else if ["lines:", "file:"].iter().any(|p| place.strip_prefix(p).is_some_and(|s| !s.is_empty())) {
                Kind::CodeComment
            } else {
                return None;
            };
            let text = non_blank(value.get("text")?.as_str()?)?;
            (number, kind, text)
        } else {
            let number: u64 = tail.parse().ok()?;
            let text = non_blank(value.as_str()?)?;
            (number, Kind::Comment, text)
        };
        return Some(Written { key: key.into(), account, kind, repo: repo.into(), number: Some(number), text });
    }
    if let Some(rest) = key.strip_prefix("new-issue:") {
        let (account, repo) = rest.split_once(':')?;
        let account: u64 = account.parse().ok()?;
        if !is_repo(repo) {
            return None;
        }
        let text = title_and_body(&value)?;
        return Some(Written { key: key.into(), account, kind: Kind::NewIssue, repo: repo.into(), number: None, text });
    }
    if let Some(rest) = key.strip_prefix("new-pull:") {
        let (account, rest) = rest.split_once(':')?;
        let account: u64 = account.parse().ok()?;
        let (repo, head) = rest.split_once(':')?;
        if !is_repo(repo) {
            return None;
        }
        let text = title_and_body(&value)?;
        return Some(Written {
            key: key.into(),
            account,
            kind: Kind::NewPull { head: head.into() },
            repo: repo.into(),
            number: None,
            text,
        });
    }
    if let Some(rest) = key.strip_prefix("gist-draft:") {
        let (account, id) = rest.split_once(':')?;
        let account: u64 = account.parse().ok()?;
        let text = gist_text(&value)?;
        return Some(Written {
            key: key.into(),
            account,
            kind: Kind::Gist { id: id.into() },
            repo: String::new(),
            number: None,
            text,
        });
    }
    if let Some(rest) = key.strip_prefix("gist-comment:") {
        let (account, id) = rest.split_once(':')?;
        let account: u64 = account.parse().ok()?;
        if id.is_empty() {
            return None;
        }
        let text = non_blank(value.as_str()?)?;
        return Some(Written {
            key: key.into(),
            account,
            kind: Kind::GistComment { id: id.into() },
            repo: String::new(),
            number: None,
            text,
        });
    }
    if let Some(rest) = key.strip_prefix("discussion-comment:") {
        let (account, rest) = rest.split_once(':')?;
        let account: u64 = account.parse().ok()?;
        let (repo, tail) = rest.split_once('#')?;
        if !is_repo(repo) {
            return None;
        }
        let number: u64 = tail.parse().ok()?;
        let text = non_blank(value.as_str()?)?;
        return Some(Written {
            key: key.into(),
            account,
            kind: Kind::DiscussionComment,
            repo: repo.into(),
            number: Some(number),
            text,
        });
    }
    if let Some(rest) = key.strip_prefix("new-discussion:") {
        let (account, rest) = rest.split_once(':')?;
        let account: u64 = account.parse().ok()?;
        let (repo, category) = rest.split_once(':')?;
        if !is_repo(repo) || category.is_empty() {
            return None;
        }
        let text = title_and_body(&value)?;
        return Some(Written {
            key: key.into(),
            account,
            kind: Kind::NewDiscussion { category: category.into() },
            repo: repo.into(),
            number: None,
            text,
        });
    }
    if let Some(rest) = key.strip_prefix("commit-comment:") {
        let (account, rest) = rest.split_once(':')?;
        let account: u64 = account.parse().ok()?;
        let (repo, sha) = rest.split_once('@')?;
        if !is_repo(repo) || sha.is_empty() {
            return None;
        }
        let text = non_blank(value.as_str()?)?;
        return Some(Written {
            key: key.into(),
            account,
            kind: Kind::CommitComment { sha: sha.into() },
            repo: repo.into(),
            number: None,
            text,
        });
    }
    if let Some(rest) = key.strip_prefix("wiki-draft:") {
        let (account, rest) = rest.split_once(':')?;
        let account: u64 = account.parse().ok()?;
        let (repo, page) = rest.split_once(':')?;
        if !is_repo(repo) {
            return None;
        }
        let text = wiki_text(&value, page)?;
        return Some(Written {
            key: key.into(),
            account,
            kind: Kind::Wiki { page: page.into() },
            repo: repo.into(),
            number: None,
            text,
        });
    }
    None
}

/// Every non-empty draft in `store` belonging to one of the signed-in `accounts`.
fn all(store: &Store, accounts: &[Account]) -> Vec<Written> {
    let signed_in: HashSet<u64> = accounts.iter().map(|a| a.id).collect();
    let mut out = vec![];
    for prefix in PREFIXES {
        for (key, json) in store.settings_starting_with(prefix).unwrap_or_default() {
            if let Some(written) = read(&key, &json)
                && signed_in.contains(&written.account)
            {
                out.push(written);
            }
        }
    }
    out
}

/// The issues and pull requests of `repo` where something is written and not sent.
pub(crate) fn numbers(store: &Store, account: u64, repo: &str) -> HashSet<u64> {
    let saved = store.settings_starting_with(&format!("draft:{account}:{repo}#")).unwrap_or_default();
    saved.iter().filter_map(|(key, json)| read(key, json)?.number).collect()
}

fn preview(text: &str) -> String {
    let slice = &text[..text.floor_char_boundary(MAX_PREVIEW)];
    one_line(slice)
}

pub struct DraftsPage {
    items: Vec<Written>,
    /// Saved `(title, is_pull)` for thread drafts, keyed by `Written::key`.
    threads: HashMap<String, (String, bool)>,
    /// Saved gist owner login for gist drafts, keyed by `Written::key`.
    gist_owners: HashMap<String, String>,
    selected: Option<String>,
    /// The draft key currently asking "Delete this draft?".
    confirming: Option<String>,
    list: ListState,
    has_list_head: bool,
    last_seen: Instant,
    focus: FocusHandle,
}

impl DraftsPage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| {
            if matches!(change, Change::Accounts) {
                this.reload(cx);
                cx.notify();
            }
        })
        .detach();
        let mut this = Self {
            items: vec![],
            threads: HashMap::new(),
            gist_owners: HashMap::new(),
            selected: None,
            confirming: None,
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            has_list_head: false,
            last_seen: Instant::now(),
            focus: cx.focus_handle(),
        };
        this.reload(cx);
        this
    }

    fn reload(&mut self, cx: &App) {
        let hub = hub(cx).read(cx);
        let items = all(&hub.store, &hub.accounts);
        let mut threads = HashMap::new();
        let mut gist_owners = HashMap::new();
        for item in &items {
            match &item.kind {
                Kind::Comment | Kind::Reply | Kind::Edit | Kind::CodeComment => {
                    if let Some(number) = item.number {
                        let key = wants::issue(&item.repo, number).key();
                        if let Ok(Some(issue)) = hub.store.page_as::<Issue>(item.account, &key) {
                            threads.insert(item.key.clone(), (issue.title.clone(), issue.is_pull_request()));
                        }
                    }
                }
                Kind::DiscussionComment => {
                    if let Some(number) = item.number {
                        let key = discussion_wants::discussion(&item.repo, number).key();
                        if let Ok(Some(answer)) = hub.store.page_as::<Value>(item.account, &key)
                            && let Some(discussion) = Discussion::read(&answer)
                        {
                            threads.insert(item.key.clone(), (discussion.title, false));
                        }
                    }
                }
                Kind::Gist { id } | Kind::GistComment { id } if !id.is_empty() => {
                    let key = gist_wants::gist(id, None).key();
                    if let Ok(Some(gist)) = hub.store.page_as::<Gist>(item.account, &key)
                        && let Some(owner) = gist.owner
                    {
                        gist_owners.insert(item.key.clone(), owner.login);
                    }
                }
                Kind::NewIssue
                | Kind::NewPull { .. }
                | Kind::NewDiscussion { .. }
                | Kind::CommitComment { .. }
                | Kind::Gist { .. }
                | Kind::GistComment { .. }
                | Kind::Wiki { .. } => {}
            }
        }
        let changed = items != self.items;
        let same_len = items.len() == self.items.len();
        self.items = items;
        self.threads = threads;
        self.gist_owners = gist_owners;
        if let Some(key) = &self.selected
            && !self.items.iter().any(|w| &w.key == key)
        {
            self.selected = None;
        }
        if let Some(key) = &self.confirming
            && !self.items.iter().any(|w| &w.key == key)
        {
            self.confirming = None;
        }
        if changed {
            if same_len {
                self.list.remeasure();
            } else {
                self.list.reset(self.items.len() + usize::from(self.has_list_head));
            }
        }
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(last) = self.items.len().checked_sub(1) else { return };
        let now = self.items.iter().position(|w| Some(&w.key) == self.selected.as_ref());
        let next = now.map_or(0, |i| i.saturating_add_signed(by).min(last));
        self.selected = Some(self.items[next].key.clone());
        self.list.scroll_to_reveal_item(next + usize::from(self.has_list_head));
        cx.notify();
    }

    fn route_for(&self, item: &Written) -> Route {
        match &item.kind {
            Kind::Comment | Kind::Reply | Kind::Edit | Kind::CodeComment => {
                let number = item.number.unwrap_or_default();
                if self.threads.get(&item.key).is_some_and(|(_, is_pull)| *is_pull) {
                    Route::pull(item.repo.clone(), number)
                } else {
                    Route::Issue { repo: item.repo.clone(), number }
                }
            }
            Kind::NewIssue => Route::NewIssue(item.repo.clone()),
            Kind::NewPull { head } => Route::NewPull { repo: item.repo.clone(), range: head.clone() },
            Kind::Gist { id } if id.is_empty() => Route::NewGist,
            Kind::Gist { id } => {
                let owner = self.gist_owners.get(&item.key).cloned().unwrap_or_default();
                Route::EditGist { owner, id: id.clone() }
            }
            Kind::GistComment { id } => {
                let owner = self.gist_owners.get(&item.key).cloned().unwrap_or_default();
                Route::Gist { owner, id: id.clone(), sha: None }
            }
            Kind::DiscussionComment => {
                Route::Discussion { repo: item.repo.clone(), number: item.number.unwrap_or_default() }
            }
            Kind::NewDiscussion { category } => {
                Route::NewDiscussion { repo: item.repo.clone(), category: category.clone() }
            }
            Kind::CommitComment { sha } => Route::Commit { repo: item.repo.clone(), sha: sha.clone() },
            Kind::Wiki { page } => Route::WikiEdit { repo: item.repo.clone(), page: page.clone() },
        }
    }

    fn open(&self, key: &str, background: bool, cx: &mut App) {
        let Some(item) = self.items.iter().find(|w| w.key == key) else { return };
        let (account, route) = (item.account, self.route_for(item));
        hub(cx).clone().update(cx, |h, cx| h.open(account, route, background, cx));
    }

    fn delete(&mut self, key: &str, cx: &mut Context<Self>) {
        let _ = hub(cx).read(cx).store.forget_setting(key);
        self.confirming = None;
        self.reload(cx);
        cx.notify();
    }

    fn row(&self, index: usize, count: usize, multi_account: bool, cx: &mut Context<Self>) -> AnyElement {
        let Some(item) = self.items.get(index) else { return div().into_any_element() };
        let p = cx.palette();
        let key = item.key.clone();
        let selected = self.selected.as_ref() == Some(&key);
        let confirming = self.confirming.as_ref() == Some(&key);
        let place = item.place();
        let title = self.threads.get(&key).map(|(t, _)| t.clone()).filter(|t| !t.is_empty());
        let login = multi_account
            .then(|| hub(cx).read(cx).accounts.iter().find(|a| a.id == item.account).map(|a| a.login.clone()))
            .flatten();
        let line = preview(&item.text);

        let controls = if confirming {
            let del_key = key.clone();
            hstack(6.)
                .flex_none()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(div().text_size(px(12.)).text_color(color(p.fg_danger)).child("Delete this draft?"))
                .child(Button::new(("draft-confirm-delete", index)).small().danger().label("Delete").on_click(
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.delete(&del_key, cx);
                    }),
                ))
                .child(Button::new(("draft-cancel-delete", index)).small().label("Cancel").on_click(cx.listener(
                    |this, _, _, cx| {
                        cx.stop_propagation();
                        this.confirming = None;
                        cx.notify();
                    },
                )))
        } else {
            let open_key = key.clone();
            let ask_key = key.clone();
            hstack(6.)
                .flex_none()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(Button::new(("draft-open", index)).small().label("Open").on_click(cx.listener(
                    move |this, e: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        this.selected = Some(open_key.clone());
                        this.open(&open_key, e.modifiers().secondary(cx), cx);
                    },
                )))
                .child(Button::new(("draft-delete", index)).small().ghost().label("Delete").on_click(cx.listener(
                    move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.confirming = Some(ask_key.clone());
                        cx.notify();
                    },
                )))
        };

        let row_key = key.clone();
        hstack(12.)
            .id(("draft-row", index))
            .role(Role::ListItem)
            .aria_label(format!("{} draft in {}", item.kind.label(), place))
            .aria_selected(selected)
            .w_full()
            .h(row_height(ROW_HEIGHT, COMPACT_ROW, cx))
            .px(px(16.))
            .when(index + 1 < count, |d| d.border_b_1().border_color(color(p.border_muted)))
            .when(selected, |d| d.bg(color(p.bg_accent_muted)))
            .cursor_pointer()
            .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
            .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                this.selected = Some(row_key.clone());
                this.open(&row_key, e.modifiers().secondary(cx), cx);
            }))
            .child(octicon(item.kind.icon(), p.fg_muted).size(px(16.)))
            .child(
                vstack(2.)
                    .flex_1()
                    .min_w_0()
                    .child(
                        hstack(8.)
                            .min_w_0()
                            .child(strong(place))
                            .child(tag(item.kind.label(), p.fg_muted, p.border_default))
                            .children(login.map(|l| tag(l, p.fg_muted, p.border_muted)))
                            .children(
                                title.map(|t| {
                                    div().flex_1().min_w_0().truncate().text_color(color(p.fg_muted)).child(t)
                                }),
                            ),
                    )
                    .child(div().truncate().text_size(px(12.)).text_color(color(p.fg_muted)).child(line)),
            )
            .child(controls)
            .into_any_element()
    }
}

impl Focusable for DraftsPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for DraftsPage {
    fn scroll_top(&self, _: &App) -> Option<Pixels> {
        Some(crate::bits::list_scroll_top(&self.list))
    }

    fn title(&self, _: &App) -> SharedString {
        "Drafts".into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Pencil, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(Route::Drafts)
    }
}

impl Render for DraftsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        if now.duration_since(self.last_seen) > Duration::from_secs(1) {
            self.reload(cx);
        }
        self.last_seen = now;

        let p = cx.palette();
        let count = self.items.len();
        let multi_account = hub(cx).read(cx).accounts.len() > 1;
        let rows_height = f32::from(row_height(ROW_HEIGHT, COMPACT_ROW, cx)) * count as f32;

        let page_mode = crate::bits::lists_as_page(cx) && count > 0;
        crate::bits::sync_list_head(&self.list, &mut self.has_list_head, page_mode);
        let head_row = move |p: &ui::Palette| {
            hstack(12.)
                .flex_none()
                .child(octicon(Octicon::Pencil, p.fg_muted).size(px(20.)))
                .child(heading("Drafts"))
                .when(count > 0, |d| d.child(counter(count, p)))
        };

        let body: AnyElement = if count == 0 {
            vstack(10.)
                .flex_1()
                .items_center()
                .justify_center()
                .p(px(32.))
                .child(
                    div().text_color(color(p.fg_muted)).child("No drafts. What you write and don't send is kept here."),
                )
                .into_any_element()
        } else {
            let view = cx.entity();
            let head_flag = self.has_list_head;
            let rows = list(self.list.clone(), move |i, window, cx| {
                view.update(cx, |this, cx| {
                    if head_flag {
                        if i == 0 {
                            let p = cx.palette();
                            return div()
                                .w_full()
                                .flex()
                                .flex_col()
                                .child(page_column(window).py(px(16.)).flex().flex_col().child(head_row(p)))
                                .into_any_element();
                        }
                        let idx = i - 1;
                        let first = idx == 0;
                        let last = idx + 1 == count;
                        let p = cx.palette();
                        let row = this.row(idx, count, multi_account, cx);
                        return div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .when(last, |d| d.pb(px(16.)))
                            .child(
                                page_column(window)
                                    .flex()
                                    .flex_col()
                                    .child(crate::bits::list_frame_row(first, last, p).overflow_hidden().child(row)),
                            )
                            .into_any_element();
                    }
                    this.row(i, count, multi_account, cx)
                })
            });
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(rows.size_full())
                .child(Scrollbar::vertical(&self.list))
                .into_any_element()
        };

        div()
            .id("drafts-page")
            .key_context("Drafts")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Next, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &Previous, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &OpenDraft, _, cx| {
                if let Some(key) = this.selected.clone() {
                    this.open(&key, false, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.reload(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Leave, _, cx| {
                if this.confirming.take().is_some() {
                    cx.notify();
                }
            }))
            .child(if page_mode {
                body
            } else {
                page_column(window)
                    .flex_1()
                    .min_h_0()
                    .py(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(head_row(p))
                    .child(list_box(if count == 0 { EMPTY_LIST } else { rows_height }, p).child(body))
                    .into_any_element()
            })
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use github::models::User;

    use super::*;

    #[test]
    fn reads_every_kind_of_draft() {
        let comment = read("draft:1:acme/oxel#12", "\"hello world\"").unwrap();
        assert_eq!(
            comment,
            Written {
                key: "draft:1:acme/oxel#12".into(),
                account: 1,
                kind: Kind::Comment,
                repo: "acme/oxel".into(),
                number: Some(12),
                text: "hello world".into(),
            }
        );
        assert_eq!(comment.kind.label(), "Comment");

        let reply = read("draft:1:acme/oxel#12:reply:99", r#"{"text":"sure","from":""}"#).unwrap();
        assert_eq!(reply.kind, Kind::Reply);
        assert_eq!(reply.kind.label(), "Reply");
        assert_eq!(reply.text, "sure");

        for suffix in ["edit", "edit:55", "edit-review:77"] {
            let edit = read(&format!("draft:1:acme/oxel#12:{suffix}"), r#"{"text":"fixed","from":"old"}"#).unwrap();
            assert_eq!(edit.kind, Kind::Edit);
            assert_eq!(edit.kind.label(), "Edit");
        }

        let code = read("draft:1:acme/oxel#12:lines:abc123:Right(5..=8)", r#"{"text":"nit","from":""}"#).unwrap();
        assert_eq!(code.kind, Kind::CodeComment);
        assert_eq!(code.kind.label(), "Comment on code");

        let issue =
            read("new-issue:2:acme/oxel", r#"{"title":"Crash on start","body":"Steps to reproduce","labels":["bug"]}"#)
                .unwrap();
        assert_eq!(issue.kind, Kind::NewIssue);
        assert_eq!(issue.kind.label(), "New issue");
        assert_eq!(issue.text, "Crash on start\nSteps to reproduce");
        assert_eq!(issue.number, None);

        let pull = read("new-pull:2:acme/oxel:fork:feat/my-branch", r#"{"title":"Add drafts","body":""}"#).unwrap();
        assert_eq!(pull.kind, Kind::NewPull { head: "fork:feat/my-branch".into() });
        assert_eq!(pull.kind.label(), "New pull request");
        assert_eq!(pull.text, "Add drafts");

        let new_gist =
            read("gist-draft:1:", r#"{"description":"Notes","files":[{"name":"a.txt","text":"line 1"}]}"#).unwrap();
        assert_eq!(new_gist.kind, Kind::Gist { id: String::new() });
        assert_eq!(new_gist.kind.label(), "Gist");
        assert_eq!(new_gist.text, "Notes\nline 1");

        let edit_gist =
            read("gist-draft:1:abc123", r#"{"description":"","files":[{"name":"a.txt","text":"updated"}]}"#).unwrap();
        assert_eq!(edit_gist.kind, Kind::Gist { id: "abc123".into() });
        assert_eq!(edit_gist.text, "updated");

        let gist_comment = read("gist-comment:1:abc123", "\"nice snippet\"").unwrap();
        assert_eq!(gist_comment.kind, Kind::GistComment { id: "abc123".into() });
        assert_eq!(gist_comment.kind.label(), "Comment on a gist");
        assert_eq!(gist_comment.text, "nice snippet");

        let discussion = read("discussion-comment:1:acme/oxel#42", "\"good point\"").unwrap();
        assert_eq!(discussion.kind, Kind::DiscussionComment);
        assert_eq!(discussion.kind.label(), "Comment on a discussion");
        assert_eq!(discussion.number, Some(42));
        assert_eq!(discussion.place(), "acme/oxel#42");
        assert_eq!(discussion.text, "good point");

        let new_discussion =
            read("new-discussion:2:acme/oxel:q-a", r#"{"title":"How does sync work?","body":"Curious"}"#).unwrap();
        assert_eq!(new_discussion.kind, Kind::NewDiscussion { category: "q-a".into() });
        assert_eq!(new_discussion.kind.label(), "New discussion");
        assert_eq!(new_discussion.number, None);
        assert_eq!(new_discussion.place(), "acme/oxel");
        assert_eq!(new_discussion.text, "How does sync work?\nCurious");

        let commit = read("commit-comment:1:acme/oxel@abcdef1234567890", "\"check this line\"").unwrap();
        assert_eq!(commit.kind, Kind::CommitComment { sha: "abcdef1234567890".into() });
        assert_eq!(commit.kind.label(), "Comment on a commit");
        assert_eq!(commit.number, None);
        assert_eq!(commit.place(), "acme/oxel@abcdef1");
        assert_eq!(commit.text, "check this line");

        let new_wiki = read(
            "wiki-draft:1:acme/oxel:",
            r#"{"title":"Setup","text":"Run cargo test","message":"","pictures":[],"base":""}"#,
        )
        .unwrap();
        assert_eq!(new_wiki.kind, Kind::Wiki { page: String::new() });
        assert_eq!(new_wiki.kind.label(), "Wiki page");
        assert_eq!(new_wiki.number, None);
        assert_eq!(new_wiki.place(), "acme/oxel");
        assert_eq!(new_wiki.text, "Setup\nRun cargo test");

        let untitled_new_wiki = read(
            "wiki-draft:1:acme/oxel:",
            r#"{"title":"","text":"Draft notes","message":"","pictures":[],"base":""}"#,
        )
        .unwrap();
        assert_eq!(untitled_new_wiki.kind, Kind::Wiki { page: String::new() });
        assert_eq!(untitled_new_wiki.text, "New wiki page\nDraft notes");

        let edit_wiki = read(
            "wiki-draft:1:acme/oxel:Home",
            r#"{"title":"","text":"Updated intro","message":"","pictures":[],"base":"abc123"}"#,
        )
        .unwrap();
        assert_eq!(edit_wiki.kind, Kind::Wiki { page: "Home".into() });
        assert_eq!(edit_wiki.kind.label(), "Wiki page");
        assert_eq!(edit_wiki.place(), "acme/oxel");
        assert_eq!(edit_wiki.text, "Home\nUpdated intro");

        let colon_wiki = read(
            "wiki-draft:1:acme/oxel:Guide:Auth:OAuth",
            r#"{"title":"","text":"Use tokens","message":"","pictures":[],"base":"def456"}"#,
        )
        .unwrap();
        assert_eq!(colon_wiki.kind, Kind::Wiki { page: "Guide:Auth:OAuth".into() });
        assert_eq!(colon_wiki.repo, "acme/oxel");
        assert_eq!(colon_wiki.text, "Guide:Auth:OAuth\nUse tokens");
    }

    #[test]
    fn ignores_blank_null_and_malformed_drafts() {
        for (key, json) in [
            ("draft:1:acme/oxel#12", "\"\""),
            ("draft:1:acme/oxel#12", "\"   \\n\\t \""),
            ("draft:1:acme/oxel#12", "null"),
            ("draft:1:acme/oxel#12:reply:5", r#"{"text":"  ","from":""}"#),
            ("draft:1:acme/oxel#12:unknown:5", r#"{"text":"hi"}"#),
            ("draft:notnum:acme/oxel#12", "\"hi\""),
            ("draft:1:norepo#12", "\"hi\""),
            ("new-issue:1:acme/oxel", r#"{"title":"","body":"  "}"#),
            ("new-pull:1:acme/oxel:feat", r#"{"title":"","body":""}"#),
            ("gist-draft:1:", "null"),
            ("gist-draft:1:", r#"{"description":"","files":[{"name":"","text":""}]}"#),
            ("gist-comment:1:", "\"hi\""),
            ("gist-comment:1:abc", "\"  \""),
            ("discussion-comment:1:acme/oxel#42", "\"  \""),
            ("discussion-comment:1:acme/oxel#42", "null"),
            ("discussion-comment:1:acme/oxel#42:extra", "\"hi\""),
            ("discussion-comment:1:norepo#42", "\"hi\""),
            ("new-discussion:1:acme/oxel:q-a", r#"{"title":"","body":"  "}"#),
            ("new-discussion:1:acme/oxel:", r#"{"title":"Hi","body":""}"#),
            ("new-discussion:1:norepo:q-a", r#"{"title":"Hi","body":""}"#),
            ("commit-comment:1:acme/oxel@abcdef1234", "\"  \""),
            ("commit-comment:1:acme/oxel@", "\"hi\""),
            ("commit-comment:1:norepo@abcdef1234", "\"hi\""),
            ("wiki-draft:1:acme/oxel:", "null"),
            ("wiki-draft:1:acme/oxel:", r#"{"title":"","text":"  ","message":"","pictures":[],"base":""}"#),
            ("wiki-draft:1:acme/oxel:Home", r#"{"title":"","text":"","message":"","pictures":[],"base":"abc"}"#),
            ("wiki-draft:1:norepo:Home", r#"{"title":"Hi","text":"Body"}"#),
            ("wiki-draft:1:acme/oxel", r#"{"title":"Hi","text":"Body"}"#),
            ("tabs", r#"{"places":[]}"#),
            ("draft:1:acme/oxel#12", "not valid json"),
        ] {
            assert_eq!(read(key, json), None, "{key} -> {json}");
        }
    }

    #[test]
    fn lists_drafts_only_for_signed_in_accounts() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("oxel.db")).unwrap();
        store.save_account(&User { id: 1, login: "ana".into(), ..Default::default() }).unwrap();
        store.set_setting("draft:1:acme/oxel#5", &"keep this").unwrap();
        store.set_setting("draft:2:acme/oxel#6", &"signed out").unwrap();
        store.set_setting("new-issue:1:acme/oxel", &serde_json::json!({"title": "Bug", "body": ""})).unwrap();
        store.set_setting("gist-draft:1:", &None::<serde_json::Value>).unwrap();
        store.set_setting("discussion-comment:1:acme/oxel#7", &"note").unwrap();
        store.set_setting("new-discussion:1:acme/oxel:q-a", &serde_json::json!({"title": "Ask", "body": ""})).unwrap();
        store.set_setting("commit-comment:1:acme/oxel@abcdef1234", &"nit").unwrap();
        store
            .set_setting("wiki-draft:1:acme/oxel:Home", &serde_json::json!({"title": "Home", "text": "Edited"}))
            .unwrap();
        store.set_setting("other-setting", &"ignored").unwrap();

        let accounts = store.accounts().unwrap();
        let found = all(&store, &accounts);
        let keys: Vec<&str> = found.iter().map(|w| w.key.as_str()).collect();
        assert_eq!(
            keys,
            vec![
                "draft:1:acme/oxel#5",
                "new-issue:1:acme/oxel",
                "discussion-comment:1:acme/oxel#7",
                "new-discussion:1:acme/oxel:q-a",
                "commit-comment:1:acme/oxel@abcdef1234",
                "wiki-draft:1:acme/oxel:Home",
            ]
        );
    }

    #[test]
    fn a_list_knows_which_threads_have_drafts() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("oxel.db")).unwrap();
        for (key, text) in
            [("draft:1:a/b#1", "x"), ("draft:1:a/b#2", " "), ("draft:1:a/bc#3", "x"), ("draft:2:a/b#4", "x")]
        {
            store.set_setting(key, &text).unwrap();
        }
        store.set_setting("draft:1:a/b#5:reply:9", &serde_json::json!({ "text": "y", "from": "" })).unwrap();
        assert_eq!(numbers(&store, 1, "a/b"), HashSet::from([1, 5]));
    }
}
