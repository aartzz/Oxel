//! Where a repository was deployed: its environments and the history.

use std::{ops::Range, rc::Rc};

use github::activity::{Deployment, DeploymentsAnswer, Environment};
use gpui_kit::{prelude::*, *};
use serde_json::Value;
use store::Change;
use sync::{Priority, Want, activity as wants};
use ui::{ActiveLook, Button, Octicon, Palette, Scrollbar, color, octicon, time};

use super::{Refresh, page_heading, short_sha, state_box};
use crate::{
    Page, Route,
    bits::{EMPTY_LIST, counter, hstack, leads_to, list_box, page_column, strong, subheading, tag, vstack},
    cards::{self, Subject},
    hub, open_link,
};

const ROW: f32 = 64.;
const FRESH: u64 = 5 * 60;
const SIDEBAR_WIDTH: f32 = 220.;
const NARROW_AT: f32 = 900.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tone {
    Success,
    Danger,
    Attention,
    Muted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StateInfo {
    label: &'static str,
    icon: Octicon,
    tone: Tone,
}

fn state_meta(state: &str) -> StateInfo {
    match state.to_ascii_uppercase().as_str() {
        "ACTIVE" => StateInfo { label: "Active", icon: Octicon::CheckCircleFill, tone: Tone::Success },
        "SUCCESS" => StateInfo { label: "Success", icon: Octicon::CheckCircleFill, tone: Tone::Success },
        "FAILURE" => StateInfo { label: "Failure", icon: Octicon::XCircleFill, tone: Tone::Danger },
        "ERROR" => StateInfo { label: "Error", icon: Octicon::XCircleFill, tone: Tone::Danger },
        "IN_PROGRESS" => StateInfo { label: "In progress", icon: Octicon::DotFill, tone: Tone::Attention },
        "QUEUED" => StateInfo { label: "Queued", icon: Octicon::Clock, tone: Tone::Attention },
        "PENDING" => StateInfo { label: "Pending", icon: Octicon::DotFill, tone: Tone::Attention },
        "WAITING" => StateInfo { label: "Waiting", icon: Octicon::Clock, tone: Tone::Attention },
        "INACTIVE" => StateInfo { label: "Inactive", icon: Octicon::CircleSlash, tone: Tone::Muted },
        "DESTROYED" => StateInfo { label: "Destroyed", icon: Octicon::CircleSlash, tone: Tone::Muted },
        "ABANDONED" => StateInfo { label: "Abandoned", icon: Octicon::CircleSlash, tone: Tone::Muted },
        _ => StateInfo { label: "Unknown", icon: Octicon::Dot, tone: Tone::Muted },
    }
}

fn state_colors(tone: Tone, p: &Palette) -> (u32, u32) {
    match tone {
        Tone::Success => (p.fg_success, p.border_success_muted),
        Tone::Danger => (p.fg_danger, p.border_danger_muted),
        Tone::Attention => (p.fg_attention, p.border_attention_muted),
        Tone::Muted => (p.fg_muted, p.border_default),
    }
}

fn dep_state(dep: &Deployment) -> &str {
    if !dep.state.is_empty() { &dep.state } else { dep.latest_status.as_ref().map(|s| s.state.as_str()).unwrap_or("") }
}

fn dep_time(dep: &Deployment) -> &str {
    dep.latest_status.as_ref().map(|s| s.created_at.as_str()).filter(|s| !s.is_empty()).unwrap_or(&dep.created_at)
}

fn is_http_url(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

fn env_url(dep: &Deployment) -> Option<&str> {
    dep.latest_status.as_ref()?.environment_url.as_deref().filter(|u| is_http_url(u))
}

fn log_url(dep: &Deployment) -> Option<&str> {
    dep.latest_status.as_ref()?.log_url.as_deref().filter(|u| is_http_url(u))
}

/// The newest deployment for each environment in a pull request's `PullDeployments` answer.
fn latest(answer: &Value) -> Vec<Deployment> {
    // Saved GraphQL answers may already have "data" stripped.
    let root = answer.get("data").unwrap_or(answer);
    let Some(commits) = root
        .get("repository")
        .and_then(|v| v.get("pullRequest"))
        .and_then(|v| v.get("commits"))
        .and_then(|v| v.get("nodes"))
        .and_then(Value::as_array)
    else {
        return vec![];
    };
    let mut best: Vec<Deployment> = vec![];
    for commit in commits {
        let Some(nodes) = commit
            .get("commit")
            .and_then(|v| v.get("deployments"))
            .and_then(|v| v.get("nodes"))
            .and_then(Value::as_array)
        else {
            continue;
        };
        for node in nodes {
            let Ok(dep) = serde_json::from_value::<Deployment>(node.clone()) else {
                continue;
            };
            if dep.environment.is_empty() {
                continue;
            }
            if let Some(existing) = best.iter_mut().find(|d| d.environment == dep.environment) {
                if dep.created_at >= existing.created_at {
                    *existing = dep;
                }
            } else {
                best.push(dep);
            }
        }
    }
    best
}

/// The "Deployments" part of a repository page's right column.
pub fn section(account: u64, repo: &str, saved: Option<&DeploymentsAnswer>, cx: &App) -> Option<AnyElement> {
    let repo_data = saved?.repository.as_ref()?;
    let shown: Vec<(&Environment, &Deployment)> = repo_data
        .environments
        .nodes
        .iter()
        .filter_map(|e| e.latest_completed_deployment.as_ref().map(|d| (e, d)))
        .collect();
    if shown.is_empty() {
        return None;
    }
    let p = cx.palette();
    let now = time::now();
    let all_route = Route::Deployments { repo: repo.into(), environment: None };
    let title = hstack(8.).child(subheading("Deployments")).child(counter(shown.len(), p));
    let heading = leads_to(div().id("deployments-heading").aria_label("Deployments"), account, all_route.clone())
        .hover(|s| s.text_color(color(p.fg_link)))
        .child(title);
    let lines = vstack(8.).children(shown.iter().take(3).enumerate().map(|(i, (env, dep))| {
        let info = state_meta(dep_state(dep));
        let (fg, _) = state_colors(info.tone, p);
        let route = Route::Deployments { repo: repo.into(), environment: Some(env.name.clone()) };
        let link = leads_to(
            strong(env.name.clone())
                .id(("sidebar-env", i))
                .aria_label(env.name.clone())
                .flex_initial()
                .min_w_0()
                .truncate(),
            account,
            route,
        )
        .hover(|s| s.text_color(color(p.fg_link)));
        let when = div()
            .flex_none()
            .text_size(px(12.))
            .text_color(color(p.fg_muted))
            .child(time::timestamp(dep_time(dep), now));
        hstack(8.).child(octicon(info.icon, fg).flex_none()).child(link).child(when)
    }));
    let more = (shown.len() > 3).then(|| {
        let text = format!("+ {} more", shown.len() - 3);
        leads_to(div().id("more-deployments-sidebar").aria_label(text.clone()), account, all_route)
            .text_size(px(12.))
            .text_color(color(p.fg_link))
            .hover(|s| s.underline())
            .child(text)
    });
    Some(vstack(12.).child(heading).child(lines).children(more).into_any_element())
}

/// Deployment status box for a pull request, one line per environment.
pub fn pull_line(account: u64, repo: &str, answer: &Value, cx: &App) -> Option<AnyElement> {
    let deps = latest(answer);
    if deps.is_empty() {
        return None;
    }
    let p = cx.palette();
    let now = time::now();
    let rows = deps.into_iter().enumerate().map(|(i, dep)| {
        let info = state_meta(dep_state(&dep));
        let (fg, _) = state_colors(info.tone, p);
        let route = Route::Deployments { repo: repo.into(), environment: Some(dep.environment.clone()) };
        let env_link = leads_to(
            strong(dep.environment.clone())
                .id(("pr-deploy-env", i))
                .aria_label(dep.environment.clone())
                .flex_initial()
                .min_w_0()
                .truncate(),
            account,
            route,
        )
        .hover(|s| s.text_color(color(p.fg_link)));
        let phrase = match info.tone {
            Tone::Attention => hstack(4.)
                .flex_1()
                .min_w_0()
                .child(div().flex_none().child("This branch is being deployed to"))
                .child(env_link),
            Tone::Danger => hstack(4.)
                .flex_1()
                .min_w_0()
                .child(div().flex_none().child("Deploying to"))
                .child(env_link)
                .child(div().flex_none().child("failed")),
            Tone::Success | Tone::Muted => hstack(4.)
                .flex_1()
                .min_w_0()
                .child(div().flex_none().child("This branch was deployed to"))
                .child(env_link),
        };
        let when = div()
            .flex_none()
            .text_size(px(12.))
            .text_color(color(p.fg_muted))
            .child(time::timestamp(dep_time(&dep), now));
        let view = env_url(&dep).map(|url| {
            let url = url.to_string();
            Button::new(("pr-deploy-view", i))
                .small()
                .flex_none()
                .icon(Octicon::LinkExternal)
                .label("View deployment")
                .on_click(move |e, _, cx| open_link(account, &url, e.modifiers().secondary(cx), cx))
        });
        hstack(8.)
            .w_full()
            .px(px(12.))
            .py(px(10.))
            .when(i > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
            .child(octicon(Octicon::Rocket, fg).flex_none())
            .child(phrase)
            .child(when)
            .children(view)
    });
    Some(
        vstack(0.)
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .bg(color(p.bg_default))
            .overflow_hidden()
            .children(rows)
            .into_any_element(),
    )
}

pub struct DeploymentsPage {
    account: u64,
    repo: String,
    environment: Option<String>,
    cursors: Vec<Option<String>>,
    environments: Vec<Environment>,
    deployments: Vec<Deployment>,
    next_cursor: Option<String>,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
}

impl DeploymentsPage {
    pub fn new(account: u64, repo: String, environment: Option<String>, cx: &mut Context<Self>) -> Self {
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| match change {
            Change::Page(account, key)
                if *account == this.account && this.cursors.iter().any(|c| this.page(c.as_deref()).key() == *key) =>
            {
                this.reload(cx);
            }
            _ => {}
        })
        .detach();
        let mut this = Self {
            account,
            repo,
            environment,
            cursors: vec![None],
            environments: vec![],
            deployments: vec![],
            next_cursor: None,
            scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
        };
        this.reload(cx);
        this.ask(FRESH, cx);
        this
    }

    fn page(&self, after: Option<&str>) -> Want {
        wants::deployments(&self.repo, self.environment.as_deref(), after)
    }

    fn place(&self) -> Route {
        Route::Deployments { repo: self.repo.clone(), environment: self.environment.clone() }
    }

    fn ask(&self, max_age: u64, cx: &App) {
        let engine = &hub(cx).read(cx).engine;
        for after in &self.cursors {
            engine.want(self.account, self.page(after.as_deref()), Priority::Now, max_age);
        }
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let hub = hub(cx).read(cx);
        let pages: Vec<_> = self
            .cursors
            .iter()
            .map_while(|after| hub.saved::<DeploymentsAnswer>(self.account, &self.page(after.as_deref())))
            .collect();
        if let Some(first) = pages.first().and_then(|a| a.repository.as_ref()) {
            self.environments = first.environments.nodes.clone();
        }
        let last = pages.last().and_then(|a| a.repository.as_ref()).map(|r| &r.deployments);
        self.next_cursor = last.filter(|d| d.page_info.has_next_page).and_then(|d| d.page_info.end_cursor.clone());
        self.deployments = pages
            .iter()
            .filter_map(|a| a.repository.as_ref())
            .flat_map(|r| r.deployments.nodes.iter().cloned())
            .collect();
        cx.notify();
    }

    fn sidebar(&self, narrow: bool, cx: &App) -> Div {
        let p = cx.palette();
        let item = |id: ElementId, label: String, icon: (Octicon, u32), active: bool, env: Option<String>| {
            let route = Route::Deployments { repo: self.repo.clone(), environment: env };
            let el = hstack(8.)
                .id(id)
                .aria_label(label.clone())
                .px(px(10.))
                .py(px(6.))
                .rounded(px(6.))
                .when(!narrow, |d| d.w_full())
                .when(active, |d| d.bg(color(p.control_transparent_bg_selected)).font_weight(FontWeight::SEMIBOLD))
                .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                .child(octicon(icon.0, icon.1).flex_none())
                .child(div().min_w_0().truncate().child(label));
            leads_to(el, self.account, route)
        };
        let all = item(
            "env-all".into(),
            "All environments".into(),
            (Octicon::Rocket, p.fg_muted),
            self.environment.is_none(),
            None,
        );
        let envs = self.environments.iter().enumerate().map(|(i, env)| {
            let icon = match &env.latest_completed_deployment {
                Some(dep) => {
                    let info = state_meta(dep_state(dep));
                    (info.icon, state_colors(info.tone, p).0)
                }
                None => (Octicon::Dot, p.fg_muted),
            };
            let active = self.environment.as_deref() == Some(env.name.as_str());
            item(("env-item", i).into(), env.name.clone(), icon, active, Some(env.name.clone()))
        });
        let title = strong("Environments").text_size(px(12.)).text_color(color(p.fg_muted));
        if narrow {
            vstack(8.)
                .flex_none()
                .w_full()
                .child(title)
                .child(div().flex().flex_wrap().gap(px(6.)).child(all).children(envs))
        } else {
            vstack(4.).flex_none().w(px(SIDEBAR_WIDTH)).child(title.px(px(10.)).pb(px(4.))).child(all).children(envs)
        }
    }

    fn cards(&self, cx: &App) -> Option<Div> {
        let p = cx.palette();
        let now = time::now();
        let shown: Vec<(&Environment, &Deployment)> = self
            .environments
            .iter()
            .filter(|e| self.environment.as_deref().is_none_or(|name| e.name == name))
            .filter_map(|e| e.latest_completed_deployment.as_ref().map(|d| (e, d)))
            .collect();
        if shown.is_empty() {
            return None;
        }
        let account = self.account;
        let cards = shown.into_iter().enumerate().map(|(i, (env, dep))| {
            let info = state_meta(dep_state(dep));
            let (fg, _) = state_colors(info.tone, p);
            let dot = || div().flex_none().text_color(color(p.fg_muted)).child("·");
            let view = env_url(dep).map(|url| {
                let url = url.to_string();
                Button::new(("env-card-view", i))
                    .small()
                    .flex_none()
                    .icon(Octicon::LinkExternal)
                    .label("View deployment")
                    .on_click(move |e, _, cx| open_link(account, &url, e.modifiers().secondary(cx), cx))
            });
            hstack(8.)
                .w_full()
                .px(px(12.))
                .py(px(10.))
                .rounded(px(6.))
                .border_1()
                .border_color(color(p.border_default))
                .bg(color(p.bg_muted))
                .child(octicon(info.icon, fg).flex_none())
                .child(strong(env.name.clone()).flex_initial().min_w_0().truncate())
                .child(dot())
                .child(div().flex_none().text_color(color(fg)).child(info.label))
                .child(dot())
                .child(
                    div()
                        .flex_none()
                        .text_size(px(12.))
                        .text_color(color(p.fg_muted))
                        .child(time::timestamp(dep_time(dep), now)),
                )
                .child(div().flex_1())
                .children(view)
        });
        Some(vstack(8.).flex_none().w_full().children(cards))
    }

    fn row(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let Some(dep) = self.deployments.get(i) else {
            let last_cursor = self.cursors.last().and_then(|c| c.as_deref());
            let loading = hub(cx).read(cx).engine.page_state(self.account, &self.page(last_cursor).key()).loading;
            let button = Button::new("more-deployments").label("Show more").loading(loading).flex_none().on_click(
                cx.listener(|this, _, _, cx| {
                    if let Some(cursor) = this.next_cursor.clone()
                        && !this.cursors.iter().any(|c| c.as_deref() == Some(cursor.as_str()))
                    {
                        this.cursors.push(Some(cursor));
                        this.ask(FRESH, cx);
                        this.reload(cx);
                    }
                }),
            );
            let line = hstack(0.).w_full().h(px(ROW)).justify_center().border_t_1().border_color(color(p.border_muted));
            return line.child(button).into_any_element();
        };
        let info = state_meta(dep_state(dep));
        let (fg, border) = state_colors(info.tone, p);
        let headline = dep
            .commit
            .as_ref()
            .map(|c| c.message_headline.as_str())
            .filter(|s| !s.is_empty())
            .or_else(|| dep.description.as_deref().filter(|s| !s.is_empty()))
            .or_else(|| (!dep.commit_oid.is_empty()).then(|| short_sha(&dep.commit_oid)))
            .unwrap_or(&dep.environment)
            .to_string();
        let title: AnyElement = if !dep.commit_oid.is_empty() {
            let route = Route::Commit { repo: self.repo.clone(), sha: dep.commit_oid.clone() };
            cards::pointed(
                leads_to(
                    strong(headline.clone())
                        .id(("deploy-commit", i))
                        .aria_label(headline)
                        .flex_initial()
                        .min_w_0()
                        .truncate(),
                    self.account,
                    route,
                )
                .hover(|s| s.text_color(color(p.fg_link))),
                self.account,
                Subject::Commit { repo: self.repo.clone(), rev: dep.commit_oid.clone() },
            )
            .into_any_element()
        } else {
            strong(headline).flex_initial().min_w_0().truncate().into_any_element()
        };
        let mut parts: Vec<String> = vec![];
        if !dep.environment.is_empty() {
            parts.push(dep.environment.clone());
        }
        if let Some(branch) = dep.branch.as_ref().map(|b| b.name.as_str()).filter(|s| !s.is_empty()) {
            parts.push(branch.into());
        }
        if !dep.commit_oid.is_empty() {
            parts.push(short_sha(&dep.commit_oid).into());
        }
        if let Some(login) = dep.creator.as_ref().map(|c| c.login.as_str()).filter(|s| !s.is_empty()) {
            parts.push(login.into());
        }
        let when = dep_time(dep);
        if !when.is_empty() {
            parts.push(time::ago(when, time::now()));
        }
        let meta = div().text_size(px(12.)).text_color(color(p.fg_muted)).min_w_0().truncate().child(parts.join(" · "));
        let account = self.account;
        let view = env_url(dep).map(|url| {
            let url = url.to_string();
            Button::new(("deploy-view", i))
                .small()
                .flex_none()
                .icon(Octicon::LinkExternal)
                .label("View deployment")
                .on_click(move |e, _, cx| open_link(account, &url, e.modifiers().secondary(cx), cx))
        });
        let logs = log_url(dep).map(|url| {
            let url = url.to_string();
            Button::new(("deploy-logs", i))
                .small()
                .flex_none()
                .icon(Octicon::Log)
                .label("Logs")
                .on_click(move |e, _, cx| open_link(account, &url, e.modifiers().secondary(cx), cx))
        });
        hstack(12.)
            .w_full()
            .h(px(ROW))
            .px(px(16.))
            .when(i > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
            .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
            .child(octicon(info.icon, fg).flex_none())
            .child(vstack(4.).flex_1().min_w_0().child(title).child(meta))
            .child(hstack(6.).flex_none().child(tag(info.label, fg, border)).children(view).children(logs))
            .into_any_element()
    }
}

impl Focusable for DeploymentsPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for DeploymentsPage {
    fn title(&self, _: &App) -> SharedString {
        self.place().title().into()
    }

    fn heading(&self, _: &App) -> SharedString {
        match &self.environment {
            Some(env) => format!("{} · Deployments · {env}", self.repo.replace('/', " / ")).into(),
            None => format!("{} · Deployments", self.repo.replace('/', " / ")).into(),
        }
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (self.place().icon(), cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(self.place())
    }
}

impl Render for DeploymentsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let narrow = window.viewport_size().width < px(NARROW_AT);
        let list = if self.deployments.is_empty() {
            let state = hub(cx).read(cx).engine.page_state(self.account, &self.page(None).key());
            let view = cx.weak_entity();
            let retry = move |cx: &mut App| {
                let _ = view.update(cx, |this, cx| {
                    this.ask(0, cx);
                    cx.notify();
                });
            };
            list_box(EMPTY_LIST, p).flex().child(state_box(
                self.account,
                &state,
                "Nothing was deployed from here yet.",
                Rc::new(retry),
                cx,
            ))
        } else {
            let lines = self.deployments.len() + usize::from(self.next_cursor.is_some());
            let rows = uniform_list(
                "deployments",
                lines,
                cx.processor(|this, range: Range<usize>, _, cx| range.map(|i| this.row(i, cx)).collect()),
            );
            list_box(ROW * lines as f32, p)
                .relative()
                .child(rows.track_scroll(&self.scroll).size_full())
                .child(Scrollbar::vertical(&self.scroll))
        };
        let right = vstack(12.).flex_1().min_w_0().min_h_0().children(self.cards(cx)).child(list);
        let body = if narrow {
            vstack(16.).flex_1().min_h_0().child(self.sidebar(true, cx)).child(right.w_full())
        } else {
            div().flex().flex_1().min_h_0().gap(px(24.)).child(self.sidebar(false, cx)).child(right)
        };
        let about = self.environment.clone().unwrap_or_else(|| "Environments and deployment history".into());
        div()
            .id("deployments-page")
            .key_context("Code")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.ask(0, cx);
                cx.notify();
            }))
            .child(page_heading("Deployments", about, window, cx))
            .child(page_column(window).flex_1().min_h_0().pb(px(24.)).flex().flex_col().child(body))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use serde_json::json;

    use super::{super::testing, *};

    #[test]
    fn state_words_and_icons() {
        let cases = [
            ("ACTIVE", "Active", Octicon::CheckCircleFill, Tone::Success),
            ("SUCCESS", "Success", Octicon::CheckCircleFill, Tone::Success),
            ("FAILURE", "Failure", Octicon::XCircleFill, Tone::Danger),
            ("ERROR", "Error", Octicon::XCircleFill, Tone::Danger),
            ("IN_PROGRESS", "In progress", Octicon::DotFill, Tone::Attention),
            ("QUEUED", "Queued", Octicon::Clock, Tone::Attention),
            ("PENDING", "Pending", Octicon::DotFill, Tone::Attention),
            ("WAITING", "Waiting", Octicon::Clock, Tone::Attention),
            ("INACTIVE", "Inactive", Octicon::CircleSlash, Tone::Muted),
            ("DESTROYED", "Destroyed", Octicon::CircleSlash, Tone::Muted),
            ("ABANDONED", "Abandoned", Octicon::CircleSlash, Tone::Muted),
            ("OTHER", "Unknown", Octicon::Dot, Tone::Muted),
        ];
        for (raw, label, icon, tone) in cases {
            let info = state_meta(raw);
            assert_eq!((info.label, info.icon, info.tone), (label, icon, tone), "{raw}");
        }
    }

    #[test]
    fn latest_picks_newest_for_each_environment() {
        let payload = json!({
            "repository": {
                "pullRequest": {
                    "commits": {
                        "nodes": [
                            {
                                "commit": {
                                    "deployments": {
                                        "nodes": [
                                            {
                                                "environment": "staging",
                                                "createdAt": "2025-01-01T00:00:00Z",
                                                "state": "INACTIVE"
                                            },
                                            {
                                                "environment": "preview",
                                                "createdAt": "2025-01-02T00:00:00Z",
                                                "state": "ACTIVE"
                                            }
                                        ]
                                    }
                                }
                            },
                            {
                                "commit": {
                                    "deployments": {
                                        "nodes": [
                                            {
                                                "environment": "staging",
                                                "createdAt": "2025-01-03T00:00:00Z",
                                                "state": "ACTIVE"
                                            },
                                            {
                                                "environment": "preview",
                                                "createdAt": "2025-01-01T12:00:00Z",
                                                "state": "FAILURE"
                                            }
                                        ]
                                    }
                                }
                            }
                        ]
                    }
                }
            }
        });
        for answer in [&payload, &json!({ "data": payload })] {
            let got = latest(answer);
            assert_eq!(got.len(), 2);
            let staging = got.iter().find(|d| d.environment == "staging").unwrap();
            let preview = got.iter().find(|d| d.environment == "preview").unwrap();
            assert_eq!((staging.created_at.as_str(), staging.state.as_str()), ("2025-01-03T00:00:00Z", "ACTIVE"));
            assert_eq!((preview.created_at.as_str(), preview.state.as_str()), ("2025-01-02T00:00:00Z", "ACTIVE"));
        }
    }

    #[gpui_kit::test]
    fn pages_append(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        testing::install(dir.path(), cx);
        let save = |after: Option<&str>, end: Option<&str>, more: bool, ids: &[u64], cx: &mut TestAppContext| {
            let nodes: Vec<_> = ids
                .iter()
                .map(|id| {
                    json!({
                        "databaseId": id,
                        "environment": "production",
                        "state": "ACTIVE",
                        "createdAt": "2025-01-01T00:00:00Z"
                    })
                })
                .collect();
            let body = json!({
                "repository": {
                    "environments": { "totalCount": 1, "nodes": [{ "name": "production" }] },
                    "deployments": {
                        "totalCount": 4,
                        "pageInfo": { "hasNextPage": more, "endCursor": end },
                        "nodes": nodes
                    }
                }
            })
            .to_string();
            let key = wants::deployments("acme/rocket", None, after).key();
            cx.update(|cx| hub(cx).read(cx).store.save_page(1, &key, &body, None, None).unwrap());
        };
        save(None, Some("c1"), true, &[1, 2], cx);
        save(Some("c1"), None, false, &[3, 4], cx);
        let page = cx.add_window(|_, cx| DeploymentsPage::new(1, "acme/rocket".into(), None, cx));
        page.update(cx, |page, _, cx| {
            assert_eq!(page.deployments.len(), 2);
            assert_eq!(page.next_cursor.as_deref(), Some("c1"));
            page.cursors.push(Some("c1".into()));
            page.reload(cx);
            assert_eq!(page.deployments.len(), 4);
            assert_eq!(page.next_cursor, None);
        })
        .unwrap();
    }
}
