//! One gist: its files with the comments below, its revisions, and its forks.

use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use github::{
    gists::{Gist, GistFile, GistStars},
    models::{Comment, PullFile},
};
use gpui_kit::{prelude::*, *};
use render::html::Block;
use store::{Change, OutboxEntry};
use sync::{
    Action, Priority, Want,
    gists::{self as wants, GistChange},
};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, DropdownMenu, Octicon, RichText, Scrollbar, Selectable,
    TextBetween, WindowExt, color, keep_selection, menu_item, octicon, time,
};

use super::{Colors, Leave, MAX_COLORED, Refresh, Send, code_line, lines_of, refused_changes, secret_tag};
use crate::{
    Page, Route,
    bits::{counter, face, hstack, icon_button, leads_to, line_counts, login, page_column, page_row, strong, vstack},
    code::state_box,
    content::{Draw, Fold, OnFold, PART},
    editor::{EditorEvent, MarkdownEditor},
    files::text::change,
    hub,
    patch::PatchList,
    refused,
    repos::outcome,
};

/// Revisions never change.
const FOREVER: u64 = 30 * 24 * 3600;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Files,
    Revisions,
    Forks,
}

struct Shown {
    name: String,
    file: GistFile,
    lines: Arc<Vec<String>>,
    colors: Option<Arc<Colors>>,
    /// Markdown as GitHub draws it, and whether to show that.
    blocks: Vec<Block>,
    html_key: Option<String>,
    rendered: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Row {
    Head(usize),
    Line(usize, usize),
    Block(usize, usize),
    /// Why there are no lines, or not all of them.
    Note(usize),
    End(usize),
    Discussion,
    Comment(usize),
    Composer,
}

pub struct GistPage {
    account: u64,
    owner: String,
    id: String,
    sha: Option<String>,
    tab: Tab,
    keys: HashSet<String>,
    gist: Option<Gist>,
    stars: Option<GistStars>,
    files: Vec<Shown>,
    comments: Vec<Comment>,
    /// The comments as GitHub draws them, by the page they came from.
    drawn: HashMap<String, Vec<Block>>,
    forks: Option<Vec<Gist>>,
    rows: Vec<Row>,
    list: ListState,
    folds: HashSet<Fold>,
    theme: &'static str,
    composer: Entity<MarkdownEditor>,
    save: Option<Task<()>>,
    /// The revision whose changes are shown.
    revision: Option<String>,
    patches: Entity<PatchList>,
    /// What `patches` shows, to not work it out again.
    compared: Option<String>,
    /// The fork that GitHub hasn't answered yet.
    forking: Option<u64>,
    fork_refused: Option<String>,
    refused: Vec<(OutboxEntry, String)>,
    focus: FocusHandle,
}

impl GistPage {
    pub fn new(
        account: u64,
        owner: String,
        id: String,
        sha: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| match change {
            Change::Page(account, key) if *account == this.account && this.keys.contains(key) => this.reload(cx),
            Change::Outbox(account) if *account == this.account => this.look_at_outbox(cx),
            Change::Image(_) => cx.notify(),
            _ => {}
        })
        .detach();
        let draft = hub(cx).read(cx).store.setting::<String>(&draft_key(account, &id)).ok().flatten();
        let composer = cx.new(|cx| {
            let text = draft.unwrap_or_default();
            MarkdownEditor::new(account, String::new(), "Add a comment", text, (4, 16), window, cx)
        });
        cx.subscribe(&composer, |this, _, event: &EditorEvent, cx| {
            let EditorEvent::Change = event;
            this.save = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(350)).await;
                let _ = this.update(cx, |this, cx| this.keep_draft(cx));
            }));
            cx.notify();
        })
        .detach();
        let mut this = Self {
            account,
            owner,
            refused: refused_changes(account, Some(&id), cx),
            id,
            sha,
            tab: Tab::Files,
            keys: HashSet::new(),
            gist: None,
            stars: None,
            files: vec![],
            comments: vec![],
            drawn: HashMap::new(),
            forks: None,
            rows: vec![],
            list: ListState::new(0, ListAlignment::Top, px(800.)),
            folds: HashSet::new(),
            theme: cx.palette().id,
            composer,
            save: None,
            revision: None,
            patches: cx.new(|_| PatchList::new(None)),
            compared: None,
            forking: None,
            fork_refused: None,
            focus: cx.focus_handle(),
        };
        this.reload(cx);
        this.ask(15, cx);
        this
    }

    fn want(&mut self, want: Want, max_age: u64, cx: &App) {
        self.keys.insert(want.key());
        hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
    }

    fn page(&self) -> Want {
        wants::gist(&self.id, self.sha.as_deref())
    }

    fn ask(&mut self, max_age: u64, cx: &App) {
        self.want(self.page(), max_age, cx);
        self.want(wants::comments(&self.id), max_age, cx);
        self.want(wants::forks(&self.id), max_age, cx);
        if !self.owner.is_empty() {
            self.want(wants::stars(&self.owner, &self.id), max_age, cx);
        }
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let store = hub(cx).read(cx).store.clone();
        let account = self.account;
        let gist = store.page_as::<Gist>(account, &self.page().key()).ok().flatten();
        if let Some(owner) = gist.as_ref().and_then(|g| g.owner.as_ref()).filter(|_| self.owner.is_empty()) {
            self.owner = owner.login.clone();
            self.want(wants::stars(&self.owner, &self.id), 15, cx);
        }
        let stars = store.page_as::<serde_json::Value>(account, &wants::stars(&self.owner, &self.id).key());
        self.stars = stars.ok().flatten().and_then(|answer| GistStars::read(&answer));
        self.forks = store.list(account, &wants::forks(&self.id).key()).ok().flatten();
        self.comments = store.list(account, &wants::comments(&self.id).key()).ok().flatten().unwrap_or_default();
        let bodies: HashSet<String> = self.comments.iter().filter_map(|c| c.body.clone()).collect();
        for body in bodies {
            let want = wants::markdown(&body);
            let key = want.key();
            if self.drawn.contains_key(&key) {
                continue;
            }
            match store.page(account, &key).ok().flatten() {
                Some(page) => drop(self.drawn.insert(key, render::html::parse(&page.body))),
                None if !self.keys.contains(&key) => self.want(want, FOREVER, cx),
                None => {}
            }
        }
        let people = self.comments.iter().filter_map(|c| c.user.clone());
        let mut people: Vec<_> = people.chain(gist.as_ref().and_then(|g| g.owner.clone())).collect();
        people.sort_by(|a, b| a.login.cmp(&b.login));
        people.dedup_by(|a, b| a.login == b.login);
        self.composer.update(cx, |editor, _| editor.set_people(people));
        if gist.as_ref().map(|g| &g.files) != self.gist.as_ref().map(|g| &g.files) {
            self.set_files(gist.as_ref(), cx);
        }
        self.gist = gist;
        self.draw_markdown(cx);
        self.compare(cx);
        self.arrange();
        cx.notify();
    }

    fn set_files(&mut self, gist: Option<&Gist>, cx: &mut Context<Self>) {
        let mut old = std::mem::take(&mut self.files);
        for (name, file) in gist.into_iter().flat_map(|gist| &gist.files) {
            if let Some(at) = old.iter().position(|f| f.name == *name && f.file == *file) {
                self.files.push(old.swap_remove(at));
                continue;
            }
            let text = file.content.as_deref().filter(|_| !file.is_binary()).unwrap_or_default();
            let markdown = crate::code::file::is_markdown(name) && !text.is_empty() && !file.truncated;
            let html_key = markdown.then(|| {
                let want = wants::markdown(text);
                let key = want.key();
                self.keys.insert(key.clone());
                hub(cx).read(cx).engine.want(self.account, want, Priority::Now, FOREVER);
                key
            });
            self.files.push(Shown {
                name: name.clone(),
                lines: Arc::new(lines_of(text)),
                file: file.clone(),
                colors: None,
                blocks: vec![],
                html_key,
                rendered: markdown,
            });
        }
        self.highlight(cx);
    }

    fn draw_markdown(&mut self, cx: &App) {
        let store = &hub(cx).read(cx).store;
        for file in self.files.iter_mut().filter(|f| f.blocks.is_empty()) {
            let page = file.html_key.as_ref().and_then(|key| store.page(self.account, key).ok().flatten());
            file.blocks = page.map(|page| render::html::parse(&page.body)).unwrap_or_default();
        }
    }

    /// Works out the colors of the files one after another, away from the main thread.
    fn highlight(&mut self, cx: &mut Context<Self>) {
        let palette = cx.palette();
        let todo: Vec<_> = self
            .files
            .iter()
            .filter(|f| f.colors.is_none() && f.lines.len() <= MAX_COLORED)
            .filter_map(|f| Some((ui::language(&f.name)?, f.lines.clone())))
            .collect();
        cx.spawn(async move |this, cx| {
            for (language, lines) in todo {
                let work = cx.background_spawn({
                    let lines = lines.clone();
                    async move { ui::highlight(language, &lines, palette) }
                });
                let colors = Arc::new(work.await);
                let done = this.update(cx, |this, cx| {
                    let file = this.files.iter_mut().find(|f| Arc::ptr_eq(&f.lines, &lines));
                    if let Some(file) = file.filter(|_| this.theme == palette.id) {
                        file.colors = Some(colors);
                        cx.notify();
                    }
                });
                if done.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    fn arrange(&mut self) {
        let mut rows = vec![];
        for (f, file) in self.files.iter().enumerate() {
            rows.push(Row::Head(f));
            if file.rendered && !file.blocks.is_empty() {
                rows.extend((0..file.blocks.len()).map(|b| Row::Block(f, b)));
            } else {
                rows.extend((0..file.lines.len()).map(|l| Row::Line(f, l)));
            }
            if file.lines.is_empty() || file.file.truncated {
                rows.push(Row::Note(f));
            }
            rows.push(Row::End(f));
        }
        if self.gist.is_some() {
            rows.push(Row::Discussion);
            rows.extend((0..self.comments.len()).map(Row::Comment));
            rows.push(Row::Composer);
        }
        let same = self.rows.iter().zip(&rows).take_while(|(a, b)| a == b).count();
        let most = self.rows.len().min(rows.len()) - same;
        let tail = self.rows.iter().rev().zip(rows.iter().rev()).take(most).take_while(|(a, b)| a == b).count();
        if same + tail != self.rows.len() || same + tail != rows.len() {
            self.list.splice(same..self.rows.len() - tail, rows.len() - tail - same);
        }
        self.list.remeasure();
        self.rows = rows;
    }

    fn look_at_outbox(&mut self, cx: &mut Context<Self>) {
        self.refused = refused_changes(self.account, Some(&self.id), cx);
        match self.forking.and_then(|entry| outcome(self.account, entry, cx)) {
            Some(Ok(created)) => {
                self.forking = None;
                if let Some((owner, id)) = created.repo.split_once('/') {
                    self.open(Route::Gist { owner: owner.into(), id: id.into(), sha: None }, cx);
                }
            }
            Some(Err(why)) => {
                self.forking = None;
                self.fork_refused = Some(why);
                // `outcome` took it back, so there is nothing to try again.
                self.refused = refused_changes(self.account, Some(&self.id), cx);
            }
            None => {}
        }
        cx.notify();
    }

    fn keep_draft(&self, cx: &App) {
        let (store, key) = (&hub(cx).read(cx).store, draft_key(self.account, &self.id));
        let text = self.composer.read(cx).value(cx);
        let _ = if text.trim().is_empty() {
            store.forget_setting(&key)
        } else {
            store.set_setting(&key, &text.to_string())
        };
    }

    fn act(&self, change: GistChange, cx: &App) -> Option<u64> {
        hub(cx).read(cx).engine.create(self.account, Action::Gist { change }).ok()
    }

    fn open(&self, route: Route, cx: &mut App) {
        let account = self.account;
        hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, false, cx));
    }

    fn is_mine(&self, cx: &App) -> bool {
        hub(cx).read(cx).account(self.account).is_some_and(|a| a.login.eq_ignore_ascii_case(&self.owner))
    }

    fn comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let body = self.composer.read(cx).value(cx).trim().to_string();
        if body.is_empty() || self.act(GistChange::Comment { id: self.id.clone(), body }, cx).is_none() {
            return;
        }
        self.composer.update(cx, |editor, cx| editor.set_value("", window, cx));
        self.keep_draft(cx);
        self.focus.clone().focus(window, cx);
        cx.notify();
    }

    fn star(&mut self, cx: &mut Context<Self>) {
        let Some(on) = self.stars.as_ref().map(|s| !s.viewer_has_starred) else { return };
        let _ = self.act(GistChange::Star { owner: self.owner.clone(), id: self.id.clone(), on }, cx);
    }

    fn ask_to_delete(&self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .title("Delete this gist?")
                .description("Its files, revisions and comments are gone for good. Forks of it stay.")
                .show_cancel(true)
                .ok_text("Delete gist")
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        if this.act(GistChange::Delete { id: this.id.clone() }, cx).is_some() {
                            this.open(Route::Gists { login: String::new(), tab: Default::default() }, cx);
                        }
                    });
                    true
                })
        });
    }

    fn ask_to_delete_comment(&self, comment: u64, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .title("Delete this comment?")
                .description("This can't be undone.")
                .show_cancel(true)
                .ok_text("Delete comment")
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        let _ = this.act(GistChange::DeleteComment { id: this.id.clone(), comment }, cx);
                    });
                    true
                })
        });
    }

    fn show_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.compare(cx);
        cx.notify();
    }

    /// Works out what the chosen revision changed, from the files before and after it.
    fn compare(&mut self, cx: &mut Context<Self>) {
        if self.tab != Tab::Revisions {
            return;
        }
        let Some(history) = self.gist.as_ref().map(|g| g.history.clone()) else { return };
        let chosen = self.revision.as_ref().or(self.sha.as_ref());
        let at = history.iter().position(|r| Some(&r.version) == chosen).unwrap_or(0);
        let Some(version) = history.get(at).map(|r| r.version.clone()) else { return };
        self.revision = Some(version.clone());
        if self.compared.as_ref() == Some(&version) {
            return;
        }
        let before = history.get(at + 1).map(|r| r.version.clone());
        let store = hub(cx).read(cx).store.clone();
        let mut read = |sha: &str| {
            let want = wants::gist(&self.id, Some(sha));
            let gist = store.page_as::<Gist>(self.account, &want.key()).ok().flatten();
            if gist.is_none() && !self.keys.contains(&want.key()) {
                self.want(want, FOREVER, cx);
            }
            gist
        };
        let after = read(&version);
        let before = match before {
            Some(sha) => read(&sha),
            None => Some(Gist::default()),
        };
        let (Some(before), Some(after)) = (before, after) else { return };
        self.compared = Some(version);
        let patches = self.patches.clone();
        let work = cx.background_spawn(async move { changes(&before, &after) });
        let version = self.revision.clone();
        cx.spawn(async move |this, cx| {
            let files = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.compared == version {
                    patches.update(cx, |patches, cx| patches.set_files(files, cx));
                }
            });
        })
        .detach();
    }

    // Drawing

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let gist = self.gist.as_ref();
        let name = gist.map_or(&*self.id, Gist::name).to_string();
        let owner = gist.and_then(|g| g.owner.clone()).unwrap_or_default();
        let mine = self.is_mine(cx);
        let stars = self.stars.clone();
        let starred = stars.as_ref().is_some_and(|s| s.viewer_has_starred);
        let star = Button::new("star-gist")
            .small()
            .icon(if starred { Octicon::StarFill } else { Octicon::Star })
            .label(match &stars {
                Some(s) => format!("{} {}", if starred { "Starred" } else { "Star" }, s.stargazer_count),
                None => "Star".into(),
            })
            .disabled(stars.is_none())
            .on_click(cx.listener(|this, _, _, cx| this.star(cx)));
        let fork = Button::new("fork-gist")
            .small()
            .icon(Octicon::RepoForked)
            .label("Fork")
            .loading(self.forking.is_some())
            .disabled(self.forking.is_some())
            .on_click(cx.listener(|this, _, _, cx| {
                this.fork_refused = None;
                this.forking = this.act(GistChange::Fork { id: this.id.clone() }, cx);
                cx.notify();
            }));
        let edit = Button::new("edit-gist").small().icon(Octicon::Pencil).label("Edit").on_click(cx.listener(
            |this, _, _, cx| this.open(Route::EditGist { owner: this.owner.clone(), id: this.id.clone() }, cx),
        ));
        let url = self.route().map(|r| r.url()).unwrap_or_default();
        let (link, web) = (url.clone(), url);
        let embed = format!("<script src=\"https://gist.github.com/{}/{}.js\"></script>", self.owner, self.id);
        let git = format!("https://gist.github.com/{}.git", self.id);
        let view = cx.weak_entity();
        let more = Button::new("more-gist")
            .small()
            .icon(Octicon::KebabHorizontal)
            .accessibility_label("More for this gist")
            .dropdown_menu(move |menu, _, _| {
                let copy = |label: &'static str, icon, text: &str| {
                    let text = text.to_string();
                    menu_item(label, icon).on_click(move |_, _, cx: &mut App| {
                        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                    })
                };
                let (clone, web, view) = (git.clone(), web.clone(), view.clone());
                let menu = menu
                    .item(copy("Copy link", Octicon::Link, &link))
                    .item(copy("Copy embed code", Octicon::Code, &embed))
                    .item(copy("Copy clone address", Octicon::Copy, &git))
                    .item(menu_item("Clone…", Octicon::Download).on_click(move |_, _, cx| {
                        let url = clone.clone();
                        hub(cx).clone().update(cx, |hub, cx| {
                            hub.clone_prefill = Some(url);
                            hub.open(0, Route::Clones, false, cx);
                        });
                    }))
                    .item(
                        menu_item("Open in browser", Octicon::LinkExternal)
                            .on_click(move |_, _, cx| crate::leave(&web, crate::Gap::SamePage, cx)),
                    );
                if !mine {
                    return menu;
                }
                menu.separator().item(menu_item("Delete gist…", Octicon::Trash).on_click(move |_, window, cx| {
                    let _ = view.update(cx, |this, cx| this.ask_to_delete(window, cx));
                }))
            });
        let about = gist.map(|g| g.description.trim().to_string()).filter(|text| !text.is_empty());
        let from = gist.and_then(|g| g.fork_of.as_deref()).map(|from| {
            let route = Route::Gist { owner: from.owner_login().into(), id: from.id.clone(), sha: None };
            hstack(4.).child("Forked from").child(
                leads_to(div().id("forked-from"), self.account, route).text_color(color(p.fg_link)).child(format!(
                    "{} / {}",
                    from.owner_login(),
                    from.name()
                )),
            )
        });
        let now = time::now();
        let facts = gist.map(|g| {
            hstack(8.)
                .flex_wrap()
                .text_size(px(12.))
                .text_color(color(p.fg_muted))
                .child(format!("Created {}", time::ago(&g.created_at, now)))
                .when(g.updated_at != g.created_at, |d| d.child(format!("Changed {}", time::ago(&g.updated_at, now))))
                .children(from)
        });
        vstack(8.)
            .child(
                hstack(10.)
                    .child(face(self.account, &owner, 32., cx))
                    .child(
                        hstack(6.)
                            .flex_1()
                            .min_w_0()
                            .text_size(px(16.))
                            .child(login(self.account, &self.owner))
                            .child(div().text_color(color(p.fg_muted)).child("/"))
                            .child(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(name))
                            .children(gist.and_then(|g| secret_tag(g.public, p))),
                    )
                    .child(star)
                    // GitHub doesn't fork one's own.
                    .when(!mine && gist.is_some(), |d| d.child(fork))
                    .when(mine && self.sha.is_none(), |d| d.child(edit))
                    .child(more),
            )
            .children(about.map(|text| div().line_clamp(3).child(text)))
            .children(facts)
    }

    fn tabs(&self, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let revisions = self.gist.as_ref().map(|g| g.history.len());
        let all = [
            ("tab-files", "Code", Octicon::Code, Tab::Files, None),
            ("tab-revisions", "Revisions", Octicon::GitCommit, Tab::Revisions, revisions),
            ("tab-forks", "Forks", Octicon::RepoForked, Tab::Forks, self.forks.as_ref().map(Vec::len)),
        ];
        hstack(4.).children(all.map(|(id, label, icon, tab, count)| {
            let on = self.tab == tab;
            let button = Button::new(id).small().icon(icon).label(label).when(!on, ButtonVariants::ghost).selected(on);
            hstack(2.)
                .child(button.on_click(cx.listener(move |this, _, _, cx| this.show_tab(tab, cx))))
                .children(count.map(|n| counter(n, p)))
        }))
    }

    fn row(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(&row) = self.rows.get(index) else { return div().into_any_element() };
        let p = cx.palette();
        let border = color(p.border_default);
        let side = || div().w_full().flex().flex_col().border_l_1().border_r_1().border_color(border);
        let order = index as u64;
        let inner = match row {
            Row::Head(f) => self.file_head(f, cx).into_any_element(),
            Row::Line(f, l) => {
                side().when(l == 0, |d| d.pt(px(8.))).child(self.line(f, l, order, cx)).into_any_element()
            }
            Row::Block(f, b) => {
                let on_fold = self.on_fold(cx);
                let width = (crate::bits::page_room(window) - 66.).max(200.);
                let mut draw =
                    Draw::new(self.account, f as u64 + 1, &self.folds, on_fold, width).document().at(b, order);
                let block = draw.block(&self.files[f].blocks[b], Some(window), cx);
                let top = if b == 0 { 24. } else { 0. };
                side().px(px(32.)).pt(px(top)).pb(px(16.)).child(block).into_any_element()
            }
            Row::Note(f) => side().child(self.note(f, cx)).into_any_element(),
            Row::End(_) => div()
                .w_full()
                .h(px(8.))
                .mb(px(16.))
                .rounded_b(px(6.))
                .border_1()
                .border_t_0()
                .border_color(border)
                .into_any_element(),
            Row::Discussion => {
                let words = match self.comments.len() {
                    0 => "No comments yet".to_string(),
                    1 => "1 comment".into(),
                    n => format!("{n} comments"),
                };
                strong(words).pb(px(12.)).into_any_element()
            }
            Row::Comment(c) => self.comment_card(c, order, window, cx),
            Row::Composer => self.composer_card(cx).into_any_element(),
        };
        page_row(window, inner).id(("gist-row", index)).into_any_element()
    }

    fn on_fold(&self, cx: &Context<Self>) -> OnFold {
        let view = cx.weak_entity();
        Rc::new(move |fold, _, cx| {
            let _ = view.update(cx, |this, cx| {
                if !this.folds.remove(&fold) {
                    this.folds.insert(fold);
                }
                this.list.remeasure();
                cx.notify();
            });
        })
    }

    fn file_head(&self, f: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let shown = &self.files[f];
        let lines = shown.lines.len();
        let mut facts = vec![];
        if lines > 0 && !shown.file.truncated {
            facts.push(if lines == 1 { "1 line".to_string() } else { format!("{lines} lines") });
        }
        facts.push(crate::code::format_bytes(shown.file.size));
        facts.extend(shown.file.language.clone().filter(|l| l != "Text"));
        let raw = shown.file.raw_url.clone();
        let copy = shown.file.content.clone().filter(|_| lines > 0 && !shown.file.truncated);
        let toggle = (!shown.blocks.is_empty()).then(|| {
            let label = if shown.rendered { "Show code" } else { "Show preview" };
            Button::new(("render", f)).small().ghost().label(label).on_click(cx.listener(move |this, _, _, cx| {
                this.files[f].rendered ^= true;
                this.arrange();
                cx.notify();
            }))
        });
        hstack(8.)
            .w_full()
            .h(px(44.))
            .px(px(12.))
            .rounded_t(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .bg(color(p.bg_muted))
            .child(octicon(Octicon::FileCode, p.fg_muted))
            .child(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(shown.name.clone()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.))
                    .text_color(color(p.fg_muted))
                    .child(facts.join(" · ")),
            )
            .children(toggle)
            .children(copy.map(|text| {
                icon_button(("copy-file", f), Octicon::Copy, "Copy this file", p).on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                })
            }))
            .when(raw.starts_with("https://"), |d| {
                d.child(
                    Button::new(("raw", f))
                        .small()
                        .ghost()
                        .label("Raw")
                        .on_click(move |_, _, cx| crate::leave(&raw, crate::Gap::Download, cx)),
                )
            })
    }

    fn line(&self, f: usize, l: usize, order: u64, cx: &App) -> Div {
        let shown = &self.files[f];
        let text = SharedString::from(shown.lines[l].clone());
        let colors = shown.colors.as_ref().and_then(|c| c.get(l)).into_iter().flatten();
        let marks = colors.map(|(range, c)| (range.clone(), HighlightStyle { color: Some(*c), ..Default::default() }));
        let code = RichText {
            id: ("gist-line", order).into(),
            order: order << PART,
            styled: StyledText::new(text.clone()).with_highlights(marks.collect::<Vec<_>>()),
            text,
            code: vec![],
            links: [].into(),
            on_link: Rc::new(|_, _, _, _| {}),
        };
        code_line(l + 1, code, cx)
    }

    fn note(&self, f: usize, cx: &App) -> Div {
        let p = cx.palette();
        let file = &self.files[f].file;
        let (words, button) = match () {
            () if file.truncated => {
                ("This is only the beginning. GitHub doesn't send all of a large file.", "Open all")
            }
            () if file.is_binary() => ("This file isn't text.", "Download"),
            () => ("Nothing in here.", ""),
        };
        let raw = file.raw_url.clone();
        hstack(12.).px(px(16.)).pt(px(12.)).pb(px(4.)).text_color(color(p.fg_muted)).child(words).when(
            !button.is_empty() && raw.starts_with("https://"),
            |d| {
                d.child(
                    Button::new(("raw-all", f))
                        .small()
                        .label(button)
                        .on_click(move |_, _, cx| crate::leave(&raw, crate::Gap::FileType, cx)),
                )
            },
        )
    }

    fn comment_card(&self, c: usize, order: u64, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let comment = &self.comments[c];
        let user = comment.user.clone().unwrap_or_default();
        let me = hub(cx).read(cx).account(self.account).is_some_and(|a| a.login == user.login);
        let id = comment.id;
        let when = if id == 0 { "Sending…".to_string() } else { time::ago(&comment.created_at, time::now()) };
        let body = comment.body.clone().unwrap_or_default();
        let blocks = self.drawn.get(&wants::markdown(&body).key());
        let text: Vec<AnyElement> = match blocks {
            Some(blocks) => {
                let width = (crate::bits::page_room(window) - 34.).max(200.);
                // Behind the files, so that both remember their own folds.
                let doc = 1_000 + c as u64;
                let mut draw = Draw::new(self.account, doc, &self.folds, self.on_fold(cx), width).at(0, order);
                draw.blocks(blocks, false, Some(window), cx)
            }
            None => body.lines().map(|line| div().child(line.to_string()).into_any_element()).collect(),
        };
        let delete = (id != 0 && (me || self.is_mine(cx))).then(|| {
            icon_button(("delete-comment", id), Octicon::Trash, "Delete this comment", p)
                .on_click(cx.listener(move |this, _, window, cx| this.ask_to_delete_comment(id, window, cx)))
        });
        vstack(0.)
            .mb(px(16.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .child(
                hstack(8.)
                    .h(px(40.))
                    .px(px(12.))
                    .rounded_t(px(6.))
                    .bg(color(p.bg_muted))
                    .border_b_1()
                    .border_color(color(p.border_muted))
                    .child(face(self.account, &user, 20., cx))
                    .child(login(self.account, &user.login))
                    .child(div().flex_1().text_color(color(p.fg_muted)).child(when))
                    .children(delete),
            )
            .child(div().p(px(16.)).children(text))
            .into_any_element()
    }

    fn composer_card(&self, cx: &mut Context<Self>) -> Div {
        let empty = self.composer.read(cx).value(cx).trim().is_empty();
        vstack(8.).pb(px(48.)).child(self.composer.clone()).child(
            hstack(8.).justify_end().child(
                Button::new("send-comment")
                    .primary()
                    .label("Comment")
                    .disabled(empty)
                    .on_click(cx.listener(|this, _, window, cx| this.comment(window, cx))),
            ),
        )
    }

    fn files_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity();
        let rows = list(self.list.clone(), move |i, window, cx| view.update(cx, |this, cx| this.row(i, window, cx)));
        let view = cx.entity();
        let between: TextBetween = Rc::new(move |from, to, cx| view.read(cx).text_between(from, to, cx));
        let name = format!("gist {} {}", self.id, cx.entity_id());
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(keep_selection(name, between, rows.size_full()))
            .child(Scrollbar::vertical(&self.list))
            .into_any_element()
    }

    /// What is selected but not drawn.
    fn text_between(&self, from: u64, to: u64, cx: &App) -> Vec<SharedString> {
        let draw = |doc: u64| Draw::new(self.account, doc, &self.folds, Rc::new(|_, _, _| {}), 0.);
        let mut out = vec![];
        for index in from >> PART..=to >> PART {
            let texts = match self.rows.get(index as usize) {
                Some(Row::Line(f, l)) => vec![(index << PART, self.files[*f].lines[*l].clone().into())],
                Some(Row::Block(f, b)) => {
                    draw(*f as u64 + 1).document().at(*b, index).texts(&self.files[*f].blocks[*b], cx)
                }
                _ => vec![],
            };
            out.extend(texts.into_iter().filter(|(at, _)| (from + 1..to).contains(at)).map(|(_, text)| text));
        }
        out
    }

    fn revisions_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let now = time::now();
        let history = self.gist.as_ref().map(|g| g.history.as_slice()).unwrap_or_default();
        let rows = history.iter().enumerate().map(|(i, revision)| {
            let version = revision.version.clone();
            let on = self.revision.as_ref() == Some(&version);
            let words = if i + 1 == history.len() { "Created" } else { "Changed" };
            let changed = &revision.change_status;
            vstack(4.)
                .id(("revision", i))
                .role(Role::Button)
                .aria_label(format!("Revision {}", &version[..version.len().min(7)]))
                .aria_selected(on)
                .px(px(12.))
                .py(px(8.))
                .rounded(px(6.))
                .cursor_pointer()
                .when(on, |d| d.bg(color(p.control_transparent_bg_selected)))
                .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.revision = Some(version.clone());
                    this.compare(cx);
                    cx.notify();
                }))
                .child(format!("{words} {}", time::ago(&revision.committed_at, now)))
                .child(
                    hstack(8.)
                        .text_size(px(12.))
                        .text_color(color(p.fg_muted))
                        .child(revision.version[..revision.version.len().min(7)].to_string())
                        .child(line_counts(changed.additions, changed.deletions, p)),
                )
        });
        let whole = self.revision.clone().map(|sha| {
            let route = Route::Gist { owner: self.owner.clone(), id: self.id.clone(), sha: Some(sha) };
            Button::new("open-revision")
                .small()
                .label("Show the files of this revision")
                .on_click(cx.listener(move |this, _, _, cx| this.open(route.clone(), cx)))
        });
        let patch: AnyElement = if self.compared.is_some() && self.compared == self.revision {
            self.patches.clone().into_any_element()
        } else {
            let sha = self.revision.clone().unwrap_or_default();
            self.missing(&wants::gist(&self.id, Some(&sha)), "Nothing changed.", cx)
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .border_t_1()
            .border_color(color(p.border_muted))
            .child(
                vstack(8.)
                    .id("revisions")
                    .flex_none()
                    .w(px(260.))
                    .h_full()
                    .p(px(12.))
                    .overflow_y_scroll()
                    .border_r_1()
                    .border_color(color(p.border_muted))
                    .children(whole)
                    .children(rows),
            )
            .child(div().flex_1().min_w_0().h_full().flex().flex_col().child(patch))
            .into_any_element()
    }

    fn forks_tab(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let now = time::now();
        let Some(forks) = self.forks.as_ref().filter(|forks| !forks.is_empty()) else {
            return self.missing(&wants::forks(&self.id), "Nobody forked this gist yet.", cx);
        };
        let rows = forks.iter().enumerate().map(|(i, fork)| {
            let owner = fork.owner.clone().unwrap_or_default();
            let route = Route::Gist { owner: owner.login.clone(), id: fork.id.clone(), sha: None };
            leads_to(div().id(("fork", i)).aria_label(format!("Fork by {}", owner.login)), self.account, route)
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(16.))
                .py(px(10.))
                .when(i + 1 < forks.len(), |d| d.border_b_1().border_color(color(p.border_muted)))
                .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                .child(face(self.account, &owner, 20., cx))
                .child(strong(owner.login.clone()))
                .child(div().flex_1())
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(color(p.fg_muted))
                        .child(format!("Created {}", time::ago(&fork.created_at, now))),
                )
        });
        div()
            .id("forks")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(
                page_column(window).pb(px(32.)).child(
                    vstack(0.)
                        .rounded(px(6.))
                        .border_1()
                        .border_color(color(p.border_default))
                        .overflow_hidden()
                        .children(rows),
                ),
            )
            .into_any_element()
    }

    /// Loading, failed, or nothing there.
    fn missing(&self, want: &Want, empty: &'static str, cx: &Context<Self>) -> AnyElement {
        let state = hub(cx).read(cx).engine.page_state(self.account, &want.key());
        let (view, want) = (cx.weak_entity(), want.clone());
        let retry = Rc::new(move |cx: &mut App| {
            let _ = view.update(cx, |this, cx| {
                this.want(want.clone(), 0, cx);
                cx.notify();
            });
        });
        state_box(self.account, &state, empty, retry, cx)
    }
}

/// What a revision changed. A file that only got another name is one, not two.
fn changes(before: &Gist, after: &Gist) -> Vec<PullFile> {
    let text = |file: &GistFile| file.content.clone().filter(|_| !file.is_binary()).unwrap_or_default();
    let mut gone: Vec<_> = before.files.iter().filter(|(name, _)| !after.files.contains_key(*name)).collect();
    let mut out = vec![];
    for (name, file) in &after.files {
        let was = before.files.get_key_value(name).or_else(|| {
            let same = gone.iter().position(|(_, old)| old.content.is_some() && old.content == file.content)?;
            Some(gone.remove(same))
        });
        if was.is_some_and(|(old, was)| old == name && was.content == file.content) {
            continue;
        }
        let was = was.map(|(name, file)| (name.as_str(), text(file)));
        out.push(change(name, was.as_ref().map(|(name, text)| (*name, text.as_str())), Some(&text(file))));
    }
    out.extend(gone.into_iter().map(|(name, file)| change(name, Some((name, &text(file))), None)));
    out
}

fn draft_key(account: u64, id: &str) -> String {
    format!("gist-comment:{account}:{id}")
}

impl Focusable for GistPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for GistPage {
    fn title(&self, _: &App) -> SharedString {
        match &self.gist {
            Some(gist) => gist.name().to_string().into(),
            None => self.route().map(|r| r.title()).unwrap_or_default().into(),
        }
    }

    fn heading(&self, cx: &App) -> SharedString {
        if self.owner.is_empty() { self.title(cx) } else { format!("{} / {}", self.owner, self.title(cx)).into() }
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::CodeSquare, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(Route::Gist { owner: self.owner.clone(), id: self.id.clone(), sha: self.sha.clone() })
    }
}

impl Render for GistPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        if self.theme != p.id {
            self.theme = p.id;
            self.files.iter_mut().for_each(|file| file.colors = None);
            self.highlight(cx);
        }
        let body = match self.tab {
            _ if self.gist.is_none() => self.missing(&self.page(), "This gist is empty.", cx),
            Tab::Files => self.files_tab(cx),
            Tab::Revisions => self.revisions_tab(cx),
            Tab::Forks => self.forks_tab(window, cx),
        };
        let old = self.sha.as_ref().map(|sha| {
            let route = Route::Gist { owner: self.owner.clone(), id: self.id.clone(), sha: None };
            hstack(12.)
                .px(px(12.))
                .py(px(8.))
                .rounded(px(6.))
                .bg(color(p.bg_attention_muted))
                .child(div().flex_1().child(format!("This is revision {} of this gist.", &sha[..sha.len().min(7)])))
                .child(
                    Button::new("newest-revision")
                        .small()
                        .label("Show the newest")
                        .on_click(cx.listener(move |this, _, _, cx| this.open(route.clone(), cx))),
                )
        });
        let fork_refused = self.fork_refused.as_ref().map(|why| {
            hstack(8.)
                .px(px(12.))
                .py(px(8.))
                .rounded(px(6.))
                .bg(color(p.bg_danger_muted))
                .child(octicon(Octicon::Alert, p.fg_danger))
                .child(format!("Gist not forked: {why}"))
        });
        div()
            .id("gist-page")
            .key_context("Gists")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.ask(0, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Send, window, cx| this.comment(window, cx)))
            .on_action(cx.listener(|this, _: &Leave, window, cx| this.focus.clone().focus(window, cx)))
            .child(
                page_column(window).flex_none().pt(px(16.)).pb(px(12.)).child(
                    vstack(12.)
                        .child(self.header(cx))
                        .children(refused::banners(&self.refused, cx))
                        .children(fork_refused)
                        .children(old)
                        .child(self.tabs(cx)),
                ),
            )
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn a_revision_names_what_it_changed() {
        let gist = |files: &[(&str, &str)]| Gist {
            files: files
                .iter()
                .map(|(name, text)| {
                    ((*name).to_string(), GistFile { content: Some((*text).into()), ..Default::default() })
                })
                .collect(),
            ..Default::default()
        };
        let before = gist(&[("a", "one\n"), ("b", "two\n"), ("same", "x"), ("gone", "bye\n")]);
        let after = gist(&[("a", "one\nmore\n"), ("c", "two\n"), ("same", "x"), ("new", "hi\n")]);
        let all = changes(&before, &after);
        let seen: Vec<_> = all.iter().map(|f| (&*f.filename, &*f.status, f.additions, f.deletions)).collect();
        let want = [("a", "modified", 1, 0), ("c", "renamed", 0, 0), ("new", "added", 1, 0), ("gone", "removed", 0, 1)];
        assert_eq!(seen, want);
        assert_eq!(all[1].previous_filename.as_deref(), Some("b"));
    }
}
