//! One alert: what is wrong, where, and what can be done about it.

use std::{collections::HashSet, rc::Rc, time::Duration};

use github::{
    models::{Repository, User},
    security::{CodeAlert, CodeInstance, DependabotAlert, SecretAlert, SecretLocation},
};
use gpui_kit::{prelude::*, *};
use render::html::Block;
use serde::Deserialize;
use store::{Change, OutboxEntry, OutboxState};
use sync::{
    Action, Priority, Want, code, editing,
    security::{self as wants, AlertChange, AlertKind},
};
use ui::{ActiveLook, Button, ButtonVariants, Octicon, Selectable, color, octicon, time};

use super::{
    act::{act, ask_why, close_word, reason_words, refused},
    icon_of, is_off, may_see, severity_tag,
};
use crate::{
    Gap, Page, Route,
    bits::{gutter, heading, hstack, leads_to, page_row, person, strong, tag, vstack},
    code::Refresh,
    content::{Draw, Fold, OnFold},
    hub,
    insights::{Part, Tries, boxed, missing, start},
    leave::outside,
    open_link,
    picker::{Picker, PickerEvent, PickerItem, PickerVisual},
    refused::banners,
    releases::{Field, ask_for},
    repos::small_note,
    route::SecurityTab,
};

/// Lines shown before and after the ones an alert is about.
const AROUND: usize = 4;
/// A secret is covered again after this time, should someone walk away.
const SHOWN_FOR: Duration = Duration::from_secs(60);
/// Copilot takes a while. Asked for again this often, and so many times.
const FIX_PAUSE: Duration = Duration::from_secs(4);
const FIX_TRIES: usize = 45;

enum Alert {
    Dependabot(Rc<DependabotAlert>),
    Code(Rc<CodeAlert>),
    Secret(Rc<SecretAlert>),
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Autofix {
    status: Option<String>,
    description: Option<String>,
}

/// The secret itself. Only in memory, only while it shows.
enum Shown {
    Asking,
    Text(SharedString),
    Failed(String),
}

/// How an alert was closed: whether it can be opened again, and the words for it.
#[derive(Debug, PartialEq)]
struct Closed {
    by_hand: bool,
    words: String,
    comment: Option<String>,
}

/// Lines of a file with their numbers, and whether each is one the alert is about.
fn snippet(text: &str, from: usize, to: usize) -> Vec<(usize, String, bool)> {
    let (from, to) = (from.max(1), to.max(from).max(1));
    let first = from.saturating_sub(AROUND).max(1);
    let lines = text.lines().enumerate().skip(first - 1).take(to + AROUND + 1 - first);
    // A line can be a whole minified file.
    let cut = |line: &str| line.chars().take(400).collect::<String>().replace('\t', "    ");
    lines.map(|(i, line)| (i + 1, cut(line), (from..=to).contains(&(i + 1)))).collect()
}

/// "12.3%", for a share from 0 to 1.
fn percent(share: f64) -> String {
    let percent = share * 100.;
    if percent >= 10. { format!("{percent:.0}%") } else { format!("{percent:.1}%") }
}

pub struct AlertPage {
    account: u64,
    repo: String,
    kind: AlertKind,
    number: u64,
    alert: Option<Alert>,
    instances: Vec<CodeInstance>,
    locations: Vec<SecretLocation>,
    fix: Option<Autofix>,
    fix_tries: usize,
    /// A fix was asked for here, and GitHub hasn't heard of it yet.
    asked_fix: bool,
    waiting: Option<Task<()>>,
    /// The advisory or the help of the rule.
    text: Vec<Block>,
    source: String,
    lines: Vec<(usize, String, bool)>,
    folds: HashSet<Fold>,
    shown: Option<Shown>,
    hiding: Option<Task<()>>,
    picker: Option<Entity<Picker>>,
    default_branch: String,
    refused: Vec<(OutboxEntry, String)>,
    tries: Tries,
    focus: FocusHandle,
}

impl AlertPage {
    pub fn new(account: u64, repo: String, kind: AlertKind, number: u64, cx: &mut Context<Self>) -> Self {
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| match change {
            Change::Outbox(account) if *account == this.account => {
                this.reload(cx);
                this.look_for_fix(cx);
                cx.notify();
            }
            Change::Page(account, key) if *account == this.account && *key == this.people().key() => {
                let (items, loading) = this.people_items(cx);
                if let Some(picker) = &this.picker {
                    picker.update(cx, |picker, cx| picker.set_items(items, loading, cx));
                }
            }
            _ => {}
        })
        .detach();
        let mut this = Self {
            account,
            repo,
            kind,
            number,
            alert: None,
            instances: vec![],
            locations: vec![],
            fix: None,
            fix_tries: 0,
            asked_fix: false,
            waiting: None,
            text: vec![],
            source: String::new(),
            lines: vec![],
            folds: HashSet::new(),
            shown: None,
            hiding: None,
            picker: None,
            default_branch: String::new(),
            refused: vec![],
            tries: Tries::new(),
            focus: cx.focus_handle(),
        };
        start(&mut this, cx);
        this
    }

    fn want(&self) -> Want {
        wants::alert(&self.repo, self.kind, self.number)
    }

    fn people(&self) -> Want {
        editing::assignees(&self.repo)
    }

    fn act(&self, change: AlertChange, cx: &App) {
        act(self.account, &self.repo, self.kind, self.number, change, cx);
    }

    fn assigned(&self) -> Vec<User> {
        match &self.alert {
            Some(Alert::Dependabot(a)) => a.assignees.clone(),
            Some(Alert::Code(a)) => a.assignees.clone(),
            Some(Alert::Secret(a)) => a.assigned_to.iter().cloned().collect(),
            None => vec![],
        }
    }

    /// `None` while it is open.
    fn closed(&self) -> Option<Closed> {
        let by = |reason: &Option<String>, by: &Option<User>, at: &Option<String>| {
            let mut words = reason.as_deref().map_or("Closed".into(), |r| reason_words(self.kind, r));
            if let Some(user) = by {
                words.push_str(&format!(" · by {}", user.login));
            }
            if let Some(at) = at {
                words.push_str(&format!(" · {}", time::ago(at, time::now())));
            }
            words
        };
        let fixed = || Closed { by_hand: false, words: "Fixed".into(), comment: None };
        match self.alert.as_ref()? {
            Alert::Dependabot(a) => match a.state.as_str() {
                "open" => None,
                "dismissed" => Some(Closed {
                    by_hand: true,
                    words: by(&a.dismissed_reason, &a.dismissed_by, &a.dismissed_at),
                    comment: a.dismissed_comment.clone(),
                }),
                "auto_dismissed" => Some(Closed { by_hand: true, words: "Closed by a rule".into(), comment: None }),
                _ => Some(fixed()),
            },
            Alert::Code(a) => match a.state.as_str() {
                "open" => None,
                "dismissed" => Some(Closed {
                    by_hand: true,
                    words: by(&a.dismissed_reason, &a.dismissed_by, &a.dismissed_at),
                    comment: a.dismissed_comment.clone(),
                }),
                _ => Some(fixed()),
            },
            Alert::Secret(a) if a.state == "open" => None,
            Alert::Secret(a) => Some(Closed {
                by_hand: true,
                words: by(&a.resolution, &a.resolved_by, &a.resolved_at),
                comment: a.resolution_comment.clone(),
            }),
        }
    }

    fn heading_text(&self) -> String {
        match &self.alert {
            Some(Alert::Dependabot(a)) => a.security_advisory.summary.clone(),
            Some(Alert::Code(a)) if !a.rule.description.is_empty() => a.rule.description.clone(),
            Some(Alert::Code(a)) => a.rule.id.clone(),
            Some(Alert::Secret(a)) if !a.secret_type_display_name.is_empty() => a.secret_type_display_name.clone(),
            Some(Alert::Secret(a)) => a.secret_type.clone(),
            None => format!("Alert {}", self.number),
        }
    }

    fn severity(&self) -> String {
        match &self.alert {
            Some(Alert::Dependabot(a)) if !a.security_vulnerability.severity.is_empty() => {
                a.security_vulnerability.severity.clone()
            }
            Some(Alert::Dependabot(a)) => a.security_advisory.severity.clone(),
            Some(Alert::Code(a)) => a.level().into(),
            _ => String::new(),
        }
    }

    /// The file an alert of code scanning is about, as it was then.
    fn file(&self) -> Option<Want> {
        let Some(Alert::Code(a)) = &self.alert else { return None };
        let at = &a.most_recent_instance;
        let known = !at.location.path.is_empty() && !at.commit_sha.is_empty();
        known.then(|| code::blob_raw(&self.repo, &at.commit_sha, &at.location.path))
    }

    /// Reads the fix once the wish for it is sent. There was no answer before that could be renewed.
    fn look_for_fix(&mut self, cx: &App) {
        if !self.asked_fix {
            return;
        }
        let hub = hub(cx).read(cx);
        let waits = hub.store.outbox(Some(self.account)).unwrap_or_default().into_iter().any(|entry| {
            let Ok(Action::Alert { repo, kind, number, change }) = serde_json::from_str(&entry.action) else {
                return false;
            };
            let ours = repo == self.repo && kind == self.kind && number == self.number;
            ours && change == AlertChange::MakeFix && entry.state != OutboxState::Failed
        });
        if !waits {
            self.asked_fix = false;
            hub.engine.want(self.account, wants::autofix(&self.repo, self.number), Priority::Now, 0);
        }
    }

    /// Asks for Copilot's fix again while it is being made.
    fn wait_for_fix(&mut self, cx: &mut Context<Self>) {
        let pending = self.fix.as_ref().is_some_and(|f| f.status.as_deref() == Some("pending"));
        if !pending {
            self.waiting = None;
            return;
        }
        if self.waiting.is_some() || self.fix_tries >= FIX_TRIES {
            return;
        }
        self.fix_tries += 1;
        self.waiting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FIX_PAUSE).await;
            let _ = this.update(cx, |this, cx| {
                this.waiting = None;
                let want = wants::autofix(&this.repo, this.number);
                hub(cx).read(cx).engine.want(this.account, want, Priority::Now, 0);
            });
        }));
    }

    /// Shows the secret after a click, straight from GitHub, or covers it again.
    fn toggle_secret(&mut self, cx: &mut Context<Self>) {
        self.hiding = None;
        cx.notify();
        if self.shown.take().is_some() {
            return;
        }
        self.shown = Some(Shown::Asking);
        let answer = hub(cx).read(cx).engine.reveal_secret(self.account, &self.repo, self.number);
        self.hiding = Some(cx.spawn(async move |this, cx| {
            let shown = match answer.recv().await {
                Ok(Ok(secret)) => Shown::Text(secret.into()),
                Ok(Err(why)) => Shown::Failed(why),
                Err(_) => Shown::Failed("You're signed out.".into()),
            };
            let _ = this.update(cx, |this, cx| {
                this.shown = Some(shown);
                cx.notify();
            });
            cx.background_executor().timer(SHOWN_FOR).await;
            let _ = this.update(cx, |this, cx| {
                this.shown = None;
                cx.notify();
            });
        }));
    }

    fn people_items(&self, cx: &App) -> (Vec<PickerItem>, bool) {
        let people = hub(cx).read(cx).saved::<Vec<User>>(self.account, &self.people());
        let loading = people.is_none();
        let item = |u: &User| PickerItem {
            id: u.login.clone(),
            title: u.login.clone(),
            detail: u.name.clone(),
            visual: PickerVisual::Avatar { account: self.account, url: u.avatar_url.clone() },
        };
        (people.map_or(vec![], |list| list.iter().map(item).collect()), loading)
    }

    fn pick_people(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.picker.take().is_some() {
            cx.notify();
            return;
        }
        hub(cx).read(cx).engine.want(self.account, self.people(), Priority::Now, super::FRESH);
        let before: Vec<String> = self.assigned().into_iter().map(|u| u.login).collect();
        let (items, loading) = self.people_items(cx);
        let several = self.kind != AlertKind::Secret;
        let selected = before.clone();
        let picker = cx.new(|cx| {
            Picker::new("Assignees", "Filter people", several, items, selected, window, cx).with_loading(loading)
        });
        cx.subscribe(&picker, move |this, _, event: &PickerEvent, cx| {
            this.picker = None;
            if let PickerEvent::Close(logins) = event
                && *logins != before
            {
                this.act(AlertChange::Assign { logins: logins.clone() }, cx);
            }
            cx.notify();
        })
        .detach();
        self.picker = Some(picker);
        cx.notify();
    }

    fn commit_fix(&self, window: &mut Window, cx: &mut App) {
        let (account, repo, number) = (self.account, self.repo.clone(), self.number);
        let main = self.default_branch.clone();
        let fields = vec![
            Field { label: "Branch", hint: "One that exists already", value: String::new() },
            Field { label: "Message", hint: "What the fix does", value: format!("Fix code scanning alert {number}") },
        ];
        let go = move |values: &[String], cx: &mut App| {
            let [branch, message] = values else { return None };
            if branch.is_empty() {
                return Some("Name a branch.");
            }
            if *branch == main {
                return Some("Take a branch of its own, so that someone can look at the fix first.");
            }
            if message.is_empty() {
                return Some("Say what the fix does.");
            }
            let change = AlertChange::CommitFix { branch: branch.clone(), message: message.clone() };
            act(account, &repo, AlertKind::Code, number, change, cx);
            None
        };
        ask_for("Commit the fix", "Commit", fields, go, window, cx);
    }

    fn top(&self, may: bool, window: &Window, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let closed = self.closed();
        let severity = self.severity();
        let level = (!severity.is_empty()).then(|| severity_tag(&severity, p));
        let state = match &closed {
            None => tag("Open", p.fg_success, p.border_success_muted),
            Some(_) => tag("Closed", p.fg_done, p.border_default),
        };
        let created = match &self.alert {
            Some(Alert::Dependabot(a)) => a.created_at.clone(),
            Some(Alert::Code(a)) => a.created_at.clone(),
            Some(Alert::Secret(a)) => a.created_at.clone(),
            None => String::new(),
        };
        let opened = (!created.is_empty()).then(|| format!(" opened {}", time::ago(&created, time::now())));
        let about = format!("#{}{}", self.number, opened.unwrap_or_default());
        let button = (may && self.alert.is_some()).then(|| match &closed {
            None => Some(Button::new("close-alert").label(close_word(self.kind)).on_click(cx.listener(
                |this, _, window, cx| {
                    let place = (this.account, this.repo.clone(), this.kind);
                    ask_why(place, vec![this.number], |_| {}, window, cx);
                },
            ))),
            Some(closed) if closed.by_hand => Some(
                Button::new("reopen-alert")
                    .label("Reopen")
                    .on_click(cx.listener(|this, _, _, cx| this.act(AlertChange::Reopen, cx))),
            ),
            Some(_) => None,
        });
        let list = SecurityTab::of(self.kind);
        let back = leads_to(
            hstack(6.)
                .id("all-alerts")
                .aria_label(format!("All {} alerts", list.name()))
                .text_size(px(12.))
                .text_color(color(p.fg_muted))
                .hover(|s| s.text_color(color(p.fg_link)))
                .child(octicon(icon_of(list), p.fg_muted).size(px(14.)))
                .child(list.name()),
            self.account,
            Route::security(&self.repo, list),
        );
        let title = hstack(12.)
            .items_start()
            .child(heading(self.heading_text()).flex_1().min_w_0())
            .children(button.flatten())
            .child(outside("alert-on-github", "Open on github.com", Gap::Security, self.place().url()));
        let line = hstack(8.).flex_wrap().child(state).children(level).child(small_note(about, cx));
        let why = closed.map(|c| {
            let comment = c.comment.filter(|t| !t.is_empty()).map(|text| div().child(text));
            boxed(cx).p(px(12.)).gap(px(4.)).bg(color(p.bg_muted)).child(strong(c.words)).children(comment)
        });
        let all = vstack(10.).child(div().flex().child(back)).child(title).child(line).children(why);
        page_row(window, all).flex_none().pt(px(16.)).pb(px(16.))
    }

    fn block(&self, title: &'static str, inner: impl IntoElement, cx: &App) -> Div {
        let p = cx.palette();
        let head = div().px(px(16.)).py(px(10.)).bg(color(p.bg_muted)).border_b_1();
        boxed(cx).child(head.border_color(color(p.border_muted)).child(strong(title))).child(inner)
    }

    /// The advisory or the rule's help, as GitHub writes it.
    fn words(&self, title: &'static str, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        if self.text.is_empty() {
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
        let blocks =
            Draw::new(self.account, self.number, &self.folds, on_fold, width).blocks(&self.text, false, None, cx);
        Some(self.block(title, vstack(12.).p(px(16.)).children(blocks), cx))
    }

    fn code(&self, cx: &mut Context<Self>) -> Option<Div> {
        let Some(Alert::Code(a)) = &self.alert else { return None };
        let (p, look) = (cx.palette(), cx.look());
        let at = &a.most_recent_instance;
        let (from, to) = (at.location.start_line, at.location.end_line.max(at.location.start_line));
        let name = format!("{}:{from}", at.location.path);
        let route = Route::Lines {
            repo: self.repo.clone(),
            rev: at.commit_sha.clone(),
            path: at.location.path.clone(),
            from: from as usize,
            to: to as usize,
        };
        let place = leads_to(
            div()
                .id("alert-place")
                .aria_label(name.clone())
                .min_w_0()
                .truncate()
                .text_color(color(p.fg_link))
                .hover(|s| s.underline())
                .child(name),
            self.account,
            route,
        );
        let rows = self.lines.iter().map(|(n, text, about)| {
            hstack(16.)
                .px(px(16.))
                .h(px(20.))
                .when(*about, |d| d.bg(color(p.bg_attention_muted)))
                .child(div().flex_none().w(px(40.)).text_right().text_color(color(p.fg_muted)).child(n.to_string()))
                .child(div().flex_1().min_w_0().truncate().child(text.clone()))
        });
        let lines = vstack(0.).py(px(8.)).font_family(look.code_font.clone()).text_size(px(12.)).children(rows);
        let message =
            (!at.message.text.is_empty()).then(|| div().px(px(16.)).py(px(12.)).child(at.message.text.clone()));
        let inner = vstack(0.)
            .child(div().px(px(16.)).pt(px(12.)).flex().child(place))
            .children(message)
            .when(!self.lines.is_empty(), |d| d.border_color(color(p.border_muted)).child(lines));
        Some(self.block("Where", inner, cx))
    }

    fn fix(&self, may: bool, cx: &mut Context<Self>) -> Option<Div> {
        if self.kind != AlertKind::Code || !may || self.closed().is_some() {
            return None;
        }
        let known = self.fix.as_ref().and_then(|f| f.status.as_deref()).unwrap_or_default();
        let status = if self.asked_fix { "pending" } else { known };
        let make = |label: &'static str| {
            Button::new("make-fix").small().label(label).on_click(cx.listener(|this, _, _, cx| {
                (this.fix_tries, this.asked_fix) = (0, true);
                cx.notify();
                this.act(AlertChange::MakeFix, cx);
            }))
        };
        let inner = match status {
            "success" => {
                let what = self.fix.as_ref().and_then(|f| f.description.clone()).unwrap_or_default();
                let commit = Button::new("commit-fix").small().primary().label("Commit to a branch");
                let commit = commit.on_click(cx.listener(|this, _, window, cx| this.commit_fix(window, cx)));
                vstack(12.).child(div().child(what)).child(div().flex().child(commit))
            }
            "pending" if self.fix_tries < FIX_TRIES => {
                hstack(8.).child(ui::Spinner::new()).child(small_note("Copilot is writing a fix…", cx))
            }
            "" => vstack(12.)
                .child(small_note("Copilot can suggest a change that fixes this.", cx))
                .child(div().flex().child(make("Generate fix"))),
            _ => vstack(12.)
                .child(small_note("Copilot has no fix for this one.", cx))
                .child(div().flex().child(make("Try again"))),
        };
        Some(self.block("Fix", div().p(px(16.)).child(inner), cx))
    }

    fn secret(&self, may: bool, cx: &mut Context<Self>) -> Vec<Div> {
        let Some(Alert::Secret(_)) = &self.alert else { return vec![] };
        let (p, look) = (cx.palette(), cx.look());
        let (text, label) = match &self.shown {
            Some(Shown::Text(secret)) => (secret.clone(), "Hide"),
            Some(Shown::Failed(why)) => (format!("GitHub didn't show it: {why}").into(), "Close"),
            Some(Shown::Asking) => ("Asking GitHub…".into(), "Cancel"),
            None => ("••••••••••••••••".into(), "Show"),
        };
        let show = may.then(|| {
            Button::new("show-secret")
                .small()
                .icon(Octicon::Eye)
                .label(label)
                .selected(matches!(self.shown, Some(Shown::Text(_))))
                .on_click(cx.listener(|this, _, _, cx| this.toggle_secret(cx)))
        });
        let value = div().flex_1().min_w_0().font_family(look.code_font.clone()).text_size(px(12.)).child(text);
        let note = "Oxel never saves it, and hides it again after a minute.";
        let inner = vstack(8.)
            .p(px(16.))
            .child(hstack(12.).items_start().child(value).children(show))
            .child(small_note(note, cx));
        let places = self.locations.iter().enumerate().filter_map(|(i, at)| {
            let url = wants::web_address(&self.repo, at)?;
            let name = match (at.path(), at.line()) {
                (Some(path), Some(line)) => format!("{path}:{line}"),
                (Some(path), None) => path.to_string(),
                _ => url.trim_start_matches("https://github.com/").to_string(),
            };
            let what = at.kind.replace('_', " ");
            let account = self.account;
            let link = div()
                .id(("secret-place", i))
                .role(Role::Link)
                .aria_label(name.clone())
                .min_w_0()
                .truncate()
                .cursor_pointer()
                .text_color(color(p.fg_link))
                .hover(|s| s.underline())
                .on_click(move |e, _, cx| open_link(account, &url, e.modifiers().secondary(cx), cx))
                .child(name);
            Some(
                hstack(8.)
                    .px(px(16.))
                    .py(px(10.))
                    .when(i > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
                    .child(link)
                    .child(small_note(what, cx).flex_none()),
            )
        });
        let places: Vec<_> = places.collect();
        let mut all = vec![self.block("Secret", inner, cx)];
        if !places.is_empty() {
            all.push(self.block("Where it was found", vstack(0.).children(places), cx));
        }
        all
    }

    /// Names and values at the right.
    fn facts(&self) -> Vec<(&'static str, String)> {
        let mut facts: Vec<(&'static str, String)> = vec![];
        match &self.alert {
            Some(Alert::Dependabot(a)) => {
                let (advisory, flaw) = (&a.security_advisory, &a.security_vulnerability);
                facts.push(("Package", format!("{} ({})", a.dependency.package.name, a.dependency.package.ecosystem)));
                facts.push(("Affected versions", flaw.vulnerable_version_range.clone()));
                let fixed = flaw.first_patched_version.as_ref().map(|v| v.identifier.clone());
                facts.push(("Fixed in", fixed.filter(|v| !v.is_empty()).unwrap_or_else(|| "No version yet".into())));
                let how = match a.dependency.relationship.as_deref() {
                    Some("direct") => "Asked for directly, in ",
                    Some("transitive") => "Through another package, in ",
                    _ => "In ",
                };
                facts.push(("How it gets in", format!("{how}{}", a.dependency.manifest_path)));
                facts.push(("Used for", a.dependency.scope.clone().unwrap_or_default()));
                // The newest version of the score that is there.
                let score = advisory.score();
                facts.push(("CVSS", score.map(|s| format!("{s:.1} of 10")).unwrap_or_default()));
                let epss = advisory.epss.as_ref();
                let likely = epss.map(|e| format!("{} within 30 days", percent(e.percentage)));
                facts.push(("Chance of an attack", likely.unwrap_or_default()));
                let weak = advisory.cwes.iter().map(|c| format!("{} {}", c.cwe_id, c.name)).collect::<Vec<_>>();
                facts.push(("Weakness", weak.join("\n")));
                facts.push((
                    "Known as",
                    [Some(advisory.ghsa_id.clone()), advisory.cve_id.clone()]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join("\n"),
                ));
            }
            Some(Alert::Code(a)) => {
                facts.push(("Rule", a.rule.id.clone()));
                facts.push((
                    "Tool",
                    [Some(a.tool.name.clone()), a.tool.version.clone()]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join(" "),
                ));
                let branches = self.instances.iter().map(|i| {
                    let name = i.branch.strip_prefix("refs/heads/").unwrap_or(&i.branch);
                    format!("{name}: {}", i.state)
                });
                facts.push(("Branches", branches.collect::<Vec<_>>().join("\n")));
                facts.push(("Tags", a.rule.tags.join(", ")));
            }
            Some(Alert::Secret(a)) => {
                let works = match a.validity.as_str() {
                    "active" => "Yes. Replace it at once.",
                    "inactive" => "No",
                    _ => "Nobody knows",
                };
                facts.push(("Still works", works.into()));
                if a.publicly_leaked == Some(true) {
                    facts.push(("Public", "It is in a public repository".into()));
                }
                if a.push_protection_bypassed == Some(true) {
                    facts.push(("Push protection", "Someone pushed it in spite of the warning".into()));
                }
            }
            None => {}
        }
        facts.retain(|(_, value)| !value.is_empty());
        facts
    }

    fn side(&self, may: bool, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let people = self.assigned();
        let edit = may.then(|| {
            Button::new("assign-alert")
                .xsmall()
                .label("Assign")
                .on_click(cx.listener(|this, _, window, cx| this.pick_people(window, cx)))
        });
        let who = if people.is_empty() {
            small_note("Nobody", cx)
        } else {
            vstack(6.).children(people.iter().map(|user| person(self.account, user, cx)))
        };
        let assignees = vstack(6.)
            .relative()
            .child(hstack(8.).justify_between().child(small_note("Assignees", cx)).children(edit))
            .child(who)
            .children(
                self.picker
                    .clone()
                    .map(|picker| deferred(div().absolute().top(px(28.)).right_0().child(picker)).with_priority(2)),
            );
        let facts = self.facts().into_iter().map(|(name, value)| {
            vstack(2.)
                .pt(px(12.))
                .border_t_1()
                .border_color(color(p.border_muted))
                .child(small_note(name, cx))
                .children(value.lines().map(|line| div().child(line.to_string())))
        });
        vstack(12.).child(assignees).children(facts)
    }
}

impl Part for AlertPage {
    fn account(&self) -> u64 {
        self.account
    }

    fn wants(&self, cx: &App) -> Vec<Want> {
        let mut all = vec![self.want(), code::repository(&self.repo)];
        match self.kind {
            AlertKind::Dependabot => {}
            AlertKind::Code => {
                all.push(wants::instances(&self.repo, self.number));
                all.extend(self.file());
                if may_see(self.account, &self.repo, cx) == Some(true) {
                    all.push(wants::autofix(&self.repo, self.number));
                }
            }
            AlertKind::Secret => all.push(wants::locations(&self.repo, self.number)),
        }
        all
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let (account, want) = (self.account, self.want());
        let hub_now = hub(cx).read(cx);
        self.alert = match self.kind {
            AlertKind::Dependabot => hub_now.saved(account, &want).map(Alert::Dependabot),
            AlertKind::Code => hub_now.saved(account, &want).map(Alert::Code),
            AlertKind::Secret => hub_now.saved(account, &want).map(Alert::Secret),
        };
        if let Some(meta) = hub_now.saved::<Repository>(account, &code::repository(&self.repo)) {
            self.default_branch = meta.default_branch.clone();
        }
        let source = match &self.alert {
            Some(Alert::Dependabot(a)) => a.security_advisory.description.clone(),
            Some(Alert::Code(a)) => {
                a.rule.help.clone().filter(|h| !h.is_empty()).unwrap_or_else(|| a.rule.full_description.clone())
            }
            _ => String::new(),
        };
        match self.kind {
            AlertKind::Dependabot => {}
            AlertKind::Code => {
                let instances = hub_now.saved::<Vec<CodeInstance>>(account, &wants::instances(&self.repo, self.number));
                self.instances = instances.map_or(vec![], |list| list.to_vec());
                let fix = hub_now.saved::<Autofix>(account, &wants::autofix(&self.repo, self.number));
                self.fix = fix.map(|fix| (*fix).clone());
                let text = self.file().and_then(|want| hub_now.store.page(account, &want.key()).ok().flatten());
                if let (Some(text), Some(Alert::Code(a))) = (text, &self.alert) {
                    let at = &a.most_recent_instance.location;
                    self.lines = snippet(&text.body, at.start_line as usize, at.end_line as usize);
                }
            }
            AlertKind::Secret => {
                let found = hub_now.saved::<Vec<SecretLocation>>(account, &wants::locations(&self.repo, self.number));
                self.locations = found.map_or(vec![], |list| list.to_vec());
            }
        }
        if source != self.source {
            self.text = render::html::parse(&render::preview(&source, false));
            self.source = source;
        }
        self.refused = refused(account, &self.repo, self.kind, Some(self.number), cx);
        self.wait_for_fix(cx);
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl AlertPage {
    fn place(&self) -> Route {
        Route::Alert { repo: self.repo.clone(), kind: self.kind, number: self.number }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.tries.clear();
        for want in self.wants(cx) {
            hub(cx).read(cx).engine.want(self.account, want, Priority::Now, 0);
        }
        cx.notify();
    }
}

impl Focusable for AlertPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for AlertPage {
    fn title(&self, _: &App) -> SharedString {
        self.place().title().into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (icon_of(SecurityTab::of(self.kind)), cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(self.place())
    }
}

impl Render for AlertPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let may = may_see(self.account, &self.repo, cx) == Some(true);
        let mut body = vstack(16.).flex_1().min_w_0();
        if self.alert.is_none() {
            let want = self.want();
            let error = hub(cx).read(cx).engine.page_state(self.account, &want.key()).error;
            let off = error.as_deref().is_some_and(is_off);
            let off =
                off.then(|| boxed(cx).p(px(24.)).child("This is turned off for the repository.").into_any_element());
            body = body.child(off.unwrap_or_else(|| missing(self, &want, "No alert.", cx)));
        } else {
            let words = if self.kind == AlertKind::Code { "About this rule" } else { "What is wrong" };
            body = body
                .children(self.code(cx))
                .children(self.fix(may, cx))
                .children(self.secret(may, cx))
                .children(self.words(words, window, cx));
        }
        let narrow = window.viewport_size().width < px(900.);
        let side = self.side(may, cx);
        let columns = if narrow {
            vstack(24.).child(side).child(body)
        } else {
            hstack(24.).items_start().child(body).child(side.flex_none().w(px(280.)))
        };
        let refused = banners(&self.refused, cx).map(|b| page_row(window, b).flex_none().pt(px(12.)));
        let content =
            vstack(0.).children(refused).child(self.top(may, window, cx)).child(page_row(window, columns).pb(px(32.)));
        div()
            .id("alert-page")
            .key_context("Code")
            .track_focus(&self.focus)
            .size_full()
            .bg(color(cx.palette().bg_default))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.refresh(cx)))
            .child(div().id("alert-scroll").size_full().overflow_y_scroll().child(content))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn a_snippet_has_the_lines_around() {
        let text = (1..=20).map(|n| format!("line {n}\n")).collect::<String>();
        let shown = snippet(&text, 10, 11);
        assert_eq!((shown.first().unwrap().0, shown.last().unwrap().0), (6, 15));
        assert_eq!(shown.iter().filter(|(_, _, about)| *about).map(|(n, ..)| *n).collect::<Vec<_>>(), [10, 11]);
        // At the ends of the file, past them, and without a line at all.
        assert_eq!(snippet(&text, 1, 1).first().unwrap().0, 1);
        assert_eq!(snippet(&text, 20, 20).last().unwrap().0, 20);
        assert!(snippet(&text, 90, 91).is_empty());
        assert_eq!(snippet(&text, 0, 0).first().unwrap().0, 1);
        assert_eq!(snippet(&"x".repeat(9000), 1, 1)[0].1.len(), 400);
    }

    #[test]
    fn small_shares_keep_a_digit() {
        assert_eq!((percent(0.8742), percent(0.023), percent(0.)), ("87%".into(), "2.3%".into(), "0.0%".into()));
    }
}
