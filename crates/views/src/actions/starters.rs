//! Starter workflows from `actions/starter-workflows`, plus an empty workflow to start from scratch.

use std::collections::{HashMap, HashSet};

use github::{code::ContentEntry, models::Repository};
use gpui_kit::{prelude::*, *};
use serde::Deserialize;
use store::Change;
use sync::{Priority, Want, code};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, Input, InputEvent, InputState, Octicon, Scrollbar, Selectable,
    color, octicon,
};

use super::{Leave, Refresh};
use crate::{
    Page, Route,
    bits::{EMPTY_LIST, heading, hstack, leads_to, list_box, row_height, side_column, vstack},
    code::state_box,
    files::new_file_with,
    hub,
};

const STARTERS_REPO: &str = "actions/starter-workflows";
const HEAD: f32 = 41.;
const MAX_AGE: u64 = 3600;
const DAILY_CRON: &str = "0 2 * * *";
const WEEKLY_CRON: &str = "0 2 * * 1";

const EMPTY_WORKFLOW: &str = "\
name: CI

on:
  push:
    branches: [ \"$default-branch\" ]
  pull_request:
    branches: [ \"$default-branch\" ]
  workflow_dispatch:

jobs:
  build:
    runs-on: ubuntu-latest

    steps:
      - uses: actions/checkout@v4

      - name: Run a script
        run: echo Hello, world!
";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Folder {
    Ci,
    Deployments,
    Automation,
    CodeScanning,
    Pages,
}

impl Folder {
    const ALL: [Self; 5] = [Self::Ci, Self::Deployments, Self::Automation, Self::CodeScanning, Self::Pages];

    fn dir(self) -> &'static str {
        match self {
            Self::Ci => "ci",
            Self::Deployments => "deployments",
            Self::Automation => "automation",
            Self::CodeScanning => "code-scanning",
            Self::Pages => "pages",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Ci => "CI",
            Self::Deployments => "Deployments",
            Self::Automation => "Automation",
            Self::CodeScanning => "Code scanning",
            Self::Pages => "Pages",
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Properties {
    name: Option<String>,
    description: Option<String>,
}

#[derive(Debug, Clone)]
enum Entry {
    Empty,
    Starter { stem: String, path: String, props_path: String },
}

/// Replaces starter workflow placeholders with the repository's default branch and cron schedules.
pub(crate) fn fill_template(text: &str, default_branch: &str) -> String {
    let branch = if default_branch.trim().is_empty() { "main" } else { default_branch.trim() };
    text.replace("$default-branch", branch)
        .replace("$protected-branches", branch)
        .replace("$cron-daily", DAILY_CRON)
        .replace("$cron-weekly", WEEKLY_CRON)
}

/// Turns a file stem like `docker-publish` into `"Docker publish"`.
fn readable_name(stem: &str) -> String {
    let clean: String = stem.split(['-', '_']).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ");
    let mut chars = clean.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => stem.to_string(),
    }
}

fn matches_query(name: &str, description: &str, words: &str) -> bool {
    let name = name.to_lowercase();
    let description = description.to_lowercase();
    words.to_lowercase().split_whitespace().all(|w| name.contains(w) || description.contains(w))
}

pub struct StartersPage {
    account: u64,
    repo: String,
    keys: HashSet<String>,
    repo_info: Option<Repository>,
    folder: Folder,
    entries: Vec<Entry>,
    props: HashMap<String, Properties>,
    asked_props: HashSet<String>,
    shown: Vec<usize>,
    /// Starter workflow waiting for its raw YAML to load: `(path, stem)`.
    opening: Option<(String, String)>,
    error: Option<SharedString>,
    input: Entity<InputState>,
    list: ListState,
    focus: FocusHandle,
}

impl StartersPage {
    pub fn new(account: u64, repo: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| match change {
            Change::Page(account, key) if *account == this.account && this.keys.contains(key) => this.reload(cx),
            _ => {}
        })
        .detach();
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Filter workflows"));
        cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.filter(cx);
            }
        })
        .detach();
        let mut this = Self {
            account,
            repo,
            keys: HashSet::new(),
            repo_info: None,
            folder: Folder::Ci,
            entries: vec![Entry::Empty],
            props: HashMap::new(),
            asked_props: HashSet::new(),
            shown: vec![0],
            opening: None,
            error: None,
            input,
            list: ListState::new(1, ListAlignment::Top, px(600.)),
            focus: cx.focus_handle(),
        };
        this.reload(cx);
        this.ask(MAX_AGE, cx);
        this
    }

    fn want(&mut self, want: Want, max_age: u64, cx: &App) {
        self.keys.insert(want.key());
        hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
    }

    fn ask(&mut self, max_age: u64, cx: &App) {
        self.want(code::repository(&self.repo), max_age.min(300), cx);
        self.want(code::contents(STARTERS_REPO, "", self.folder.dir()), max_age, cx);
    }

    fn select_folder(&mut self, folder: Folder, cx: &mut Context<Self>) {
        if self.folder == folder {
            return;
        }
        self.folder = folder;
        self.error = None;
        self.want(code::contents(STARTERS_REPO, "", folder.dir()), MAX_AGE, cx);
        self.reload(cx);
    }

    fn default_branch(&self) -> String {
        self.repo_info.as_ref().map(|r| r.default_branch.clone()).filter(|b| !b.is_empty()).unwrap_or_default()
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let store = hub(cx).read(cx).store.clone();
        self.repo_info = store.page_as(self.account, &code::repository(&self.repo).key()).ok().flatten();

        let dir = self.folder.dir();
        let key = code::contents(STARTERS_REPO, "", dir).key();
        let mut entries = vec![Entry::Empty];
        if let Ok(Some(list)) = store.page_as::<Vec<ContentEntry>>(self.account, &key) {
            let mut starters: Vec<Entry> = list
                .into_iter()
                .filter(|e| e.kind == "file")
                .filter_map(|e| {
                    let stem = e.name.strip_suffix(".yml")?.to_string();
                    let props_path = format!("{dir}/properties/{stem}.properties.json");
                    Some(Entry::Starter { stem, path: e.path, props_path })
                })
                .collect();
            starters.sort_by(|a, b| match (a, b) {
                (Entry::Starter { stem: a, .. }, Entry::Starter { stem: b, .. }) => a.cmp(b),
                _ => std::cmp::Ordering::Equal,
            });
            entries.extend(starters);
        }
        self.entries = entries;

        for entry in &self.entries {
            if let Entry::Starter { props_path, .. } = entry
                && !self.props.contains_key(props_path)
            {
                let pkey = code::blob_raw(STARTERS_REPO, "", props_path).key();
                if let Ok(Some(page)) = store.page(self.account, &pkey)
                    && let Ok(parsed) = serde_json::from_str::<Properties>(&page.body)
                {
                    self.props.insert(props_path.clone(), parsed);
                }
            }
        }

        if let Some((path, stem)) = self.opening.clone() {
            let raw_key = code::blob_raw(STARTERS_REPO, "", &path).key();
            if let Ok(Some(page)) = store.page(self.account, &raw_key) {
                self.opening = None;
                self.error = None;
                self.open_editor(&stem, &page.body, cx);
                return;
            }
            let state = hub(cx).read(cx).engine.page_state(self.account, &raw_key);
            if !state.loading
                && let Some(err) = state.error
            {
                self.opening = None;
                self.error = Some(format!("Could not load workflow: {err}").into());
            }
        }

        self.filter(cx);
    }

    fn title_and_desc(&self, entry: &Entry) -> (String, String) {
        match entry {
            Entry::Empty => ("Empty workflow".into(), "Start with a minimal workflow file.".into()),
            Entry::Starter { stem, props_path, .. } => {
                let props = self.props.get(props_path);
                let name = props
                    .and_then(|p| p.name.as_deref())
                    .filter(|n| !n.trim().is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| readable_name(stem));
                let desc = props.and_then(|p| p.description.clone()).unwrap_or_default();
                (name, desc)
            }
        }
    }

    fn filter(&mut self, cx: &mut Context<Self>) {
        let words = self.input.read(cx).value().to_string();
        self.shown = (0..self.entries.len())
            .filter(|&i| {
                let (name, desc) = self.title_and_desc(&self.entries[i]);
                matches_query(&name, &desc, &words)
            })
            .collect();
        if self.list.item_count() != self.shown.len() {
            self.list.splice(0..self.list.item_count(), self.shown.len());
        }
        cx.notify();
    }

    fn choose(&mut self, entry: Entry, cx: &mut Context<Self>) {
        self.error = None;
        match entry {
            Entry::Empty => self.open_editor("blank", EMPTY_WORKFLOW, cx),
            Entry::Starter { stem, path, .. } => {
                let raw_want = code::blob_raw(STARTERS_REPO, "", &path);
                let store = hub(cx).read(cx).store.clone();
                if let Ok(Some(page)) = store.page(self.account, &raw_want.key()) {
                    self.open_editor(&stem, &page.body, cx);
                    return;
                }
                self.opening = Some((path, stem));
                self.want(raw_want, MAX_AGE, cx);
                cx.notify();
            }
        }
    }

    fn open_editor(&self, stem: &str, raw: &str, cx: &mut App) {
        let branch = self.default_branch();
        let text = fill_template(raw, &branch);
        let path = format!(".github/workflows/{stem}.yml");
        new_file_with(self.account, self.repo.clone(), branch, path, text, cx);
    }

    fn row(&mut self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let Some(entry) = self.shown.get(index).and_then(|&i| self.entries.get(i)).cloned() else {
            return div().into_any_element();
        };
        if let Entry::Starter { props_path, .. } = &entry
            && !self.asked_props.contains(props_path)
        {
            self.asked_props.insert(props_path.clone());
            let props_path = props_path.clone();
            let view = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = view.update(cx, |this, cx| {
                    this.want(code::blob_raw(STARTERS_REPO, "", &props_path), MAX_AGE, cx);
                });
            });
        }
        let (title, desc) = self.title_and_desc(&entry);
        let is_opening = match (&self.opening, &entry) {
            (Some((opening_path, _)), Entry::Starter { path, .. }) => opening_path == path,
            _ => false,
        };
        let icon = match entry {
            Entry::Empty => Octicon::FileAdded,
            Entry::Starter { .. } => Octicon::FileCode,
        };
        let label = if is_opening { "Opening…" } else { "Configure" };
        let pick = entry.clone();
        hstack(12.)
            .id(("starter", index))
            .w_full()
            .h(row_height(60., 48., cx))
            .px(px(16.))
            .when(index + 1 < self.shown.len(), |d| d.border_b_1().border_color(color(p.border_muted)))
            .child(octicon(icon, p.fg_muted))
            .child(
                vstack(2.)
                    .flex_1()
                    .min_w_0()
                    .child(div().font_weight(FontWeight::MEDIUM).truncate().child(title))
                    .when(!desc.is_empty(), |d| {
                        d.child(div().text_size(px(12.)).text_color(color(p.fg_muted)).truncate().child(desc))
                    }),
            )
            .child(
                Button::new(("configure-starter", index))
                    .small()
                    .label(label)
                    .disabled(is_opening)
                    .on_click(cx.listener(move |this, _, _, cx| this.choose(pick.clone(), cx))),
            )
            .into_any_element()
    }

    fn tabs(&self, cx: &mut Context<Self>) -> Div {
        hstack(4.).children(Folder::ALL.into_iter().enumerate().map(|(i, folder)| {
            let on = self.folder == folder;
            Button::new(("starter-tab", i))
                .label(folder.label())
                .when(!on, ButtonVariants::ghost)
                .selected(on)
                .on_click(cx.listener(move |this, _, _, cx| this.select_folder(folder, cx)))
        }))
    }

    fn head(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let back = Route::Actions { repo: self.repo.clone(), workflow: String::new(), query: String::new() };
        let back = leads_to(div().id("starters-back").aria_label("All workflows"), self.account, back);
        let search = div().w(px(320.)).flex_shrink(1.).child(
            Input::new(&self.input)
                .prefix(octicon(Octicon::Search, p.fg_muted))
                .aria_label("Filter workflows")
                .cleanable(true),
        );
        let error = self.error.clone().map(|msg| {
            hstack(8.)
                .px(px(12.))
                .py(px(8.))
                .rounded(px(6.))
                .border_1()
                .border_color(color(p.border_danger_muted))
                .bg(color(p.bg_danger_muted))
                .child(octicon(Octicon::Alert, p.fg_danger))
                .child(div().flex_1().min_w_0().child(msg))
        });
        vstack(12.)
            .flex_none()
            .child(
                vstack(4.)
                    .child(
                        hstack(4.)
                            .text_size(px(12.))
                            .child(octicon(Octicon::ArrowLeft, p.fg_muted).size(px(12.)))
                            .child(back.text_color(color(p.fg_link)).child("All workflows")),
                    )
                    .child(hstack(8.).child(heading("New workflow")).child(div().flex_1()).child(search)),
            )
            .child(self.tabs(cx))
            .children(error)
    }

    fn list_head(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let key = code::contents(STARTERS_REPO, "", self.folder.dir()).key();
        let state = hub(cx).read(cx).engine.page_state(self.account, &key);
        let count = match self.shown.len() {
            1 => "1 workflow".to_string(),
            n => format!("{n} workflows"),
        };
        let status = if state.loading {
            Some("Loading starter workflows…".to_string())
        } else {
            state.error.map(|e| format!("Could not load folder: {e}"))
        };
        hstack(8.)
            .flex_none()
            .h(px(HEAD))
            .pl(px(16.))
            .pr(px(8.))
            .bg(color(p.bg_muted))
            .border_b_1()
            .border_color(color(p.border_default))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(count))
            .child(div().flex_1())
            .children(status.map(|s| div().text_size(px(12.)).text_color(color(p.fg_muted)).child(s)))
    }
}

impl Focusable for StartersPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for StartersPage {
    fn title(&self, _: &App) -> SharedString {
        format!("New workflow · {}", self.repo.split('/').next_back().unwrap_or(&self.repo)).into()
    }

    fn heading(&self, _: &App) -> SharedString {
        format!("{} · Actions", self.repo.replace('/', " / ")).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Play, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(Route::NewWorkflow(self.repo.clone()))
    }
}

impl Render for StartersPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let (height, body) = if self.shown.is_empty() {
            let key = code::contents(STARTERS_REPO, "", self.folder.dir()).key();
            let state = hub(cx).read(cx).engine.page_state(self.account, &key);
            let view = cx.weak_entity();
            let retry = std::rc::Rc::new(move |cx: &mut App| {
                let _ = view.update(cx, |this, cx| {
                    this.ask(0, cx);
                    cx.notify();
                });
            });
            (EMPTY_LIST, state_box(self.account, &state, "No starter workflows match.", retry, cx))
        } else {
            let view = cx.entity();
            let rows = list(self.list.clone(), move |i, _, cx| view.update(cx, |this, cx| this.row(i, cx))).size_full();
            let body = div().relative().flex_1().min_h_0().child(rows).child(Scrollbar::vertical(&self.list));
            (f32::from(row_height(60., 48., cx)) * self.shown.len() as f32, body.into_any_element())
        };
        div()
            .id("starters-page")
            .key_context("Actions Findable")
            .track_focus(&self.focus)
            .size_full()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &crate::find::Open, window, cx| {
                this.input.read(cx).focus_handle(cx).focus(window, cx);
            }))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.ask(0, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Leave, window, cx| this.focus.clone().focus(window, cx)))
            .child(
                side_column(window)
                    .h_full()
                    .py(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(self.head(cx))
                    .child(list_box(HEAD + height, p).child(self.list_head(cx)).child(body)),
            )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn fills_template_placeholders() {
        let raw = "\
on:
  push:
    branches: [ \"$default-branch\" ]
  pull_request:
    branches: [ $protected-branches ]
  schedule:
    - cron: '$cron-daily'
    - cron: '$cron-weekly'
";
        let out = fill_template(raw, "develop");
        assert!(out.contains("branches: [ \"develop\" ]"));
        assert!(out.contains("branches: [ develop ]"));
        assert!(out.contains("cron: '0 2 * * *'"));
        assert!(out.contains("cron: '0 2 * * 1'"));
        assert!(!out.contains("$default-branch"));
        assert!(!out.contains("$protected-branches"));
        assert!(!out.contains("$cron-daily"));
        assert!(!out.contains("$cron-weekly"));
    }

    #[test]
    fn falls_back_to_main_when_branch_empty() {
        assert_eq!(fill_template("branches: [$default-branch, $protected-branches]", ""), "branches: [main, main]");
        assert_eq!(fill_template("branches: [$default-branch]", "   "), "branches: [main]");
    }

    #[test]
    fn readable_name_formats_stems() {
        assert_eq!(readable_name("rust"), "Rust");
        assert_eq!(readable_name("docker-publish"), "Docker publish");
        assert_eq!(readable_name("node_js"), "Node js");
    }

    #[test]
    fn filters_by_name_and_description() {
        assert!(matches_query("Rust", "Build and test a Rust project.", ""));
        assert!(matches_query("Rust", "Build and test a Rust project.", "rust test"));
        assert!(!matches_query("Rust", "Build and test a Rust project.", "python"));
    }
}
