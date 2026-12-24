//! The list of alerts of one kind: filtered by words, in groups, and several closed at once.

use std::{collections::BTreeSet, ops::Range, rc::Rc};

use github::security::{CodeAlert, DependabotAlert, SecretAlert, severity_rank};
use gpui_kit::{prelude::*, *};
use store::{Change, OutboxEntry};
use sync::{
    Want,
    security::{self as wants, AlertChange, AlertKind},
};
use ui::{
    ActiveLook, Button, Checkbox, DropdownMenu, Input, InputEvent, InputState, Octicon, PopupMenuItem, Scrollbar,
    Selectable, color, octicon, time,
};

use super::{
    act::{act, ask_why, close_word, reason_words, refused},
    list_is_off, may_see, severity_tag,
};
use crate::{
    Route,
    bits::{EMPTY_LIST, counter, hstack, leads_to, list_box, strong, tag, vstack},
    hub,
    insights::{Part, Tries, boxed, missing, start},
    refused::banners,
    terms,
};

const ROW: f32 = 60.;

/// How a list can be ordered: the word in the filter, and what people read. The first is usual.
const ORDERS: [(&str, &str); 4] =
    [("severity", "Most severe"), ("newest", "Newest"), ("oldest", "Oldest"), ("epss", "Most likely to be exploited")];

/// An alert as a row, whatever its kind.
#[derive(Debug, Clone, Default, PartialEq)]
struct Row {
    number: u64,
    title: String,
    severity: String,
    /// Why it is closed, as GitHub calls it.
    closed: Option<String>,
    /// Closed by a person, so it can be opened again. Not so once it is fixed.
    by_hand: bool,
    /// The package, the rule or the kind of secret.
    group: String,
    place: String,
    created: String,
    epss: f64,
    /// What `key:value` in the filter is compared with.
    facts: Vec<(&'static str, String)>,
}

fn dependabot_row(a: &DependabotAlert) -> Row {
    let package = &a.dependency.package;
    let (advisory, flaw) = (&a.security_advisory, &a.security_vulnerability);
    let severity = if flaw.severity.is_empty() { &advisory.severity } else { &flaw.severity };
    Row {
        number: a.number,
        title: advisory.summary.clone(),
        severity: severity.clone(),
        closed: (a.state != "open").then(|| match (&a.dismissed_reason, a.state.as_str()) {
            (Some(reason), "dismissed") => reason_words(AlertKind::Dependabot, reason),
            (_, "auto_dismissed") => "Closed by a rule".into(),
            _ => "Fixed".into(),
        }),
        by_hand: matches!(a.state.as_str(), "dismissed" | "auto_dismissed"),
        group: package.name.clone(),
        place: a.dependency.manifest_path.clone(),
        created: a.created_at.clone(),
        epss: advisory.epss.as_ref().map_or(0., |e| e.percentage),
        facts: vec![
            ("package", package.name.clone()),
            ("ecosystem", package.ecosystem.clone()),
            ("manifest", a.dependency.manifest_path.clone()),
            ("scope", a.dependency.scope.clone().unwrap_or_default()),
            ("relationship", a.dependency.relationship.clone().unwrap_or_default()),
            ("cve", advisory.cve_id.clone().unwrap_or_default()),
            ("ghsa", advisory.ghsa_id.clone()),
        ],
    }
}

fn code_row(a: &CodeAlert) -> Row {
    let at = &a.most_recent_instance;
    let branch = at.branch.strip_prefix("refs/heads/").unwrap_or(&at.branch);
    let place = if at.location.start_line > 0 {
        format!("{}:{}", at.location.path, at.location.start_line)
    } else {
        at.location.path.clone()
    };
    Row {
        number: a.number,
        title: if a.rule.description.is_empty() { a.rule.id.clone() } else { a.rule.description.clone() },
        severity: a.level().into(),
        closed: (a.state != "open").then(|| match &a.dismissed_reason {
            Some(reason) if a.state == "dismissed" => reason_words(AlertKind::Code, reason),
            _ => "Fixed".into(),
        }),
        by_hand: a.state == "dismissed",
        group: a.rule.id.clone(),
        place,
        created: a.created_at.clone(),
        epss: 0.,
        facts: vec![
            ("rule", a.rule.id.clone()),
            ("tool", a.tool.name.clone()),
            ("branch", branch.into()),
            ("path", at.location.path.clone()),
        ],
    }
}

fn secret_row(a: &SecretAlert) -> Row {
    let kind = if a.secret_type_display_name.is_empty() { &a.secret_type } else { &a.secret_type_display_name };
    let bypassed = if a.push_protection_bypassed == Some(true) { "true" } else { "false" };
    let mut place = match a.validity.as_str() {
        "active" => "Still works".to_string(),
        "inactive" => "No longer works".into(),
        _ => "Nobody knows if it still works".into(),
    };
    if a.publicly_leaked == Some(true) {
        place.push_str(" · public");
    }
    Row {
        number: a.number,
        title: kind.clone(),
        // GitHub gives secrets no level. One that works is as bad as it gets.
        severity: if a.validity == "active" { "critical".into() } else { String::new() },
        closed: (a.state != "open").then(|| match &a.resolution {
            Some(reason) => reason_words(AlertKind::Secret, reason),
            None => "Closed".into(),
        }),
        by_hand: a.state != "open",
        group: kind.clone(),
        place,
        created: a.created_at.clone(),
        epss: 0.,
        facts: vec![("type", a.secret_type.clone()), ("validity", a.validity.clone()), ("bypassed", bypassed.into())],
    }
}

/// Whether the filter lets a row through. Words it doesn't know as keys are looked for in the text.
fn fits(row: &Row, query: &str) -> bool {
    terms::terms(query).all(|term| {
        let (key, value) = term.split_once(':').unwrap_or(("", term));
        let (key, value) = (key.to_ascii_lowercase(), value.replace('"', "").to_lowercase());
        match key.as_str() {
            "is" | "state" | "sort" => true,
            "severity" => value.split(',').any(|v| row.severity.eq_ignore_ascii_case(v)),
            _ => match row.facts.iter().find(|(name, _)| *name == key) {
                Some((_, fact)) => value.split(',').any(|v| fact.eq_ignore_ascii_case(v)),
                None => {
                    let words = term.replace('"', "").to_lowercase();
                    [&row.title, &row.group, &row.place].iter().any(|text| text.to_lowercase().contains(&words))
                }
            },
        }
    })
}

fn order(rows: &mut [Row], by: &str) {
    let newest = |a: &Row, b: &Row| b.created.cmp(&a.created).then(b.number.cmp(&a.number));
    match by {
        "newest" => rows.sort_by(newest),
        "oldest" => rows.sort_by(|a, b| newest(b, a)),
        "epss" => rows.sort_by(|a, b| b.epss.total_cmp(&a.epss).then_with(|| newest(a, b))),
        _ => rows.sort_by(|a, b| severity_rank(&b.severity).cmp(&severity_rank(&a.severity)).then(newest(a, b))),
    }
}

/// A line of the list. All are equally high.
#[derive(Debug, Clone, PartialEq)]
enum Line {
    Group(String, usize),
    /// A place in the rows.
    Alert(usize),
}

/// Groups in the order of their first alert, so the worst one comes first.
fn lines(rows: &[Row], grouped: bool) -> Vec<Line> {
    if !grouped {
        return (0..rows.len()).map(Line::Alert).collect();
    }
    let mut groups: Vec<(&str, Vec<usize>)> = vec![];
    for (i, row) in rows.iter().enumerate() {
        match groups.iter_mut().find(|(name, _)| *name == row.group) {
            Some((_, list)) => list.push(i),
            None => groups.push((&row.group, vec![i])),
        }
    }
    let of_group = |(name, list): (&str, Vec<usize>)| {
        std::iter::once(Line::Group(name.to_string(), list.len())).chain(list.into_iter().map(Line::Alert))
    };
    groups.into_iter().flat_map(of_group).collect()
}

pub struct Alerts {
    account: u64,
    repo: String,
    kind: AlertKind,
    query: String,
    filter: Entity<InputState>,
    grouped: bool,
    /// What the filter lets through, in order.
    rows: Rc<Vec<Row>>,
    lines: Rc<Vec<Line>>,
    /// Numbers of the alerts with a tick.
    chosen: BTreeSet<u64>,
    /// Whether GitHub's list is there, with or without a row for this filter.
    is_read: bool,
    refused: Vec<(OutboxEntry, String)>,
    tries: Tries,
    scroll: UniformListScrollHandle,
}

impl Alerts {
    pub fn new(
        account: u64,
        repo: String,
        kind: AlertKind,
        query: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter alerts").default_value(query.clone()));
        cx.subscribe(&filter, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.query = input.read(cx).value().to_string();
                this.asked(cx);
            }
        })
        .detach();
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| {
            if matches!(change, Change::Outbox(account) if *account == this.account) {
                this.reload(cx);
                cx.notify();
            }
        })
        .detach();
        let mut this = Self {
            account,
            repo,
            kind,
            query,
            filter,
            grouped: false,
            rows: Rc::default(),
            lines: Rc::default(),
            chosen: BTreeSet::new(),
            is_read: false,
            refused: vec![],
            tries: Tries::new(),
            scroll: UniformListScrollHandle::new(),
        };
        start(&mut this, cx);
        this
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    fn open(&self) -> bool {
        terms::state(&self.query) != Some("closed")
    }

    fn want(&self) -> Want {
        wants::alerts(&self.repo, self.kind, self.open())
    }

    /// The filter says something else now.
    fn asked(&mut self, cx: &mut Context<Self>) {
        self.reload(cx);
        let want = self.want();
        let engine = &hub(cx).read(cx).engine;
        // Typing isn't trying again.
        if engine.page_state(self.account, &want.key()).error.is_none() {
            engine.want(self.account, want, sync::Priority::Now, super::FRESH);
        }
        cx.notify();
    }

    fn set_query(&mut self, query: String, window: &mut Window, cx: &mut Context<Self>) {
        self.filter.update(cx, |input, cx| input.set_value(query.clone(), window, cx));
        self.query = query;
        self.asked(cx);
    }

    fn read_rows(&self, cx: &App) -> Option<Vec<Row>> {
        let hub = hub(cx).read(cx);
        let want = self.want();
        match self.kind {
            AlertKind::Dependabot => {
                Some(hub.saved::<Vec<DependabotAlert>>(self.account, &want)?.iter().map(dependabot_row).collect())
            }
            AlertKind::Code => Some(hub.saved::<Vec<CodeAlert>>(self.account, &want)?.iter().map(code_row).collect()),
            AlertKind::Secret => {
                Some(hub.saved::<Vec<SecretAlert>>(self.account, &want)?.iter().map(secret_row).collect())
            }
        }
    }

    fn toggle(&mut self, number: u64, on: bool, cx: &mut Context<Self>) {
        if on {
            self.chosen.insert(number);
        } else {
            self.chosen.remove(&number);
        }
        cx.notify();
    }

    /// Alerts with a tick that something can be done about.
    fn picked(&self) -> Vec<u64> {
        let can = |row: &&Row| self.chosen.contains(&row.number) && (row.closed.is_none() || row.by_hand);
        self.rows.iter().filter(can).map(|row| row.number).collect()
    }

    fn row(&self, row: &Row, may: bool, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let number = row.number;
        let name = format!("Alert {number}: {}", row.title);
        let tick = (may && (row.closed.is_none() || row.by_hand)).then(|| {
            Checkbox::new(("alert-tick", number))
                .accessibility_label(format!("Choose alert {number}"))
                .checked(self.chosen.contains(&number))
                .on_click(cx.listener(move |this, on: &bool, _, cx| this.toggle(number, *on, cx)))
        });
        let title = leads_to(
            strong(row.title.clone())
                .id(("alert", number))
                .aria_label(name)
                .min_w_0()
                .truncate()
                .hover(|s| s.text_color(color(p.fg_link))),
            self.account,
            Route::Alert { repo: self.repo.clone(), kind: self.kind, number },
        );
        let mut about = format!("#{number} opened {}", time::ago(&row.created, now));
        for more in [&row.group, &row.place] {
            // A secret's group is its title already.
            if !more.is_empty() && *more != row.title {
                about.push_str(" · ");
                about.push_str(more);
            }
        }
        let closed = row.closed.clone().map(|why| tag(why, p.fg_muted, p.border_default).flex_none());
        let level = (!row.severity.is_empty()).then(|| severity_tag(&row.severity, p));
        hstack(12.)
            .h(px(ROW))
            .w_full()
            .px(px(16.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .children(tick)
            .child(
                vstack(2.)
                    .flex_1()
                    .min_w_0()
                    .child(hstack(8.).min_w_0().child(title).children(level).children(closed))
                    .child(div().truncate().text_size(px(12.)).text_color(color(p.fg_muted)).child(about)),
            )
            .into_any_element()
    }

    fn head(&self, name: &str, count: usize, cx: &App) -> AnyElement {
        let p = cx.palette();
        hstack(8.)
            .h(px(ROW))
            .w_full()
            .px(px(16.))
            .bg(color(p.bg_muted))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(strong(name.to_string()).min_w_0().truncate())
            .child(counter(count, p))
            .into_any_element()
    }

    /// Open or closed, the order, the groups, and what to do with the chosen ones.
    fn bar(&self, may: bool, cx: &mut Context<Self>) -> Div {
        let open = self.open();
        let side = |id: &'static str, label: &'static str, state: &'static str, on: bool| {
            Button::new(id).small().label(label).selected(on).on_click(cx.listener(move |this, _, window, cx| {
                let query = terms::replace(
                    &this.query,
                    |t| {
                        matches!(
                            t.to_ascii_lowercase().as_str(),
                            "is:open" | "is:closed" | "state:open" | "state:closed"
                        )
                    },
                    &[format!("is:{state}")],
                );
                this.set_query(query, window, cx);
            }))
        };
        let current = terms::values(&self.query, "sort").pop().unwrap_or_else(|| ORDERS[0].0.into());
        let kind = self.kind;
        let view = cx.weak_entity();
        let sort =
            Button::new("alerts-sort").small().label("Sort").dropdown_caret(true).dropdown_menu(move |menu, _, _| {
                let orders = ORDERS.iter().filter(|(id, _)| *id != "epss" || kind == AlertKind::Dependabot);
                orders.fold(menu, |menu, &(id, words)| {
                    let view = view.clone();
                    menu.item(PopupMenuItem::new(words).checked(current == id).on_click(move |_, window, cx| {
                        let _ = view.update(cx, |this, cx| {
                            let query = terms::set(&this.query, "sort", &[format!("sort:{id}")]);
                            this.set_query(query, window, cx);
                        });
                    }))
                })
            });
        let by = match self.kind {
            AlertKind::Dependabot => "Group by package",
            AlertKind::Code => "Group by rule",
            AlertKind::Secret => "Group by type",
        };
        let group = Button::new("alerts-group").small().label(by).selected(self.grouped).on_click(cx.listener(
            |this, _, _, cx| {
                this.grouped = !this.grouped;
                this.lines = Rc::new(lines(&this.rows, this.grouped));
                cx.notify();
            },
        ));
        let picked = if may { self.picked() } else { vec![] };
        let doing = (!picked.is_empty()).then(|| {
            let count = picked.len();
            let label = if open { format!("{} {count}", close_word(kind)) } else { format!("Reopen {count}") };
            Button::new("alerts-act").small().label(label).on_click(cx.listener(move |this, _, window, cx| {
                let numbers = this.picked();
                if open {
                    let view = cx.weak_entity();
                    let done = move |cx: &mut App| {
                        let _ = view.update(cx, |this, cx| {
                            this.chosen.clear();
                            cx.notify();
                        });
                    };
                    ask_why((this.account, this.repo.clone(), kind), numbers, done, window, cx);
                } else {
                    for number in numbers {
                        act(this.account, &this.repo, kind, number, AlertChange::Reopen, cx);
                    }
                    this.chosen.clear();
                    cx.notify();
                }
            }))
        });
        hstack(8.)
            .flex_none()
            .flex_wrap()
            .child(side("alerts-open", "Open", "open", open))
            .child(side("alerts-closed", "Closed", "closed", !open))
            .child(div().flex_1())
            .children(doing)
            .child(group)
            .child(sort)
    }
}

impl Part for Alerts {
    fn account(&self) -> u64 {
        self.account
    }

    fn wants(&self, _: &App) -> Vec<Want> {
        vec![self.want()]
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let read = self.read_rows(cx);
        self.is_read = read.is_some();
        let mut rows = read.unwrap_or_default();
        rows.retain(|row| fits(row, &self.query));
        order(&mut rows, &terms::values(&self.query, "sort").pop().unwrap_or_default());
        // Nobody closes what they can't see.
        self.chosen.retain(|number| rows.iter().any(|row| row.number == *number));
        self.lines = Rc::new(lines(&rows, self.grouped));
        self.rows = Rc::new(rows);
        self.refused = refused(self.account, &self.repo, self.kind, None, cx);
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for Alerts {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let want = self.want();
        let error = hub(cx).read(cx).engine.page_state(self.account, &want.key()).error;
        let may = may_see(self.account, &self.repo, cx) == Some(true);
        if error.as_deref().is_some_and(|error| list_is_off(error, may)) {
            let what = match self.kind {
                AlertKind::Dependabot => "Dependabot alerts are turned off for this repository.",
                AlertKind::Code => "Nothing has scanned this repository's code yet.",
                AlertKind::Secret => "Secret scanning is turned off for this repository.",
            };
            let text = div().text_color(color(p.fg_muted)).child(what);
            return boxed(cx).p(px(24.)).child(text).into_any_element();
        }
        let filter = Input::new(&self.filter).aria_label("Filter alerts").prefix(octicon(Octicon::Search, p.fg_muted));
        let list = if !self.is_read {
            missing(self, &want, "No alerts.", cx)
        } else if self.lines.is_empty() {
            let plain = terms::terms(&self.query).all(|t| t.starts_with("is:") || t.starts_with("sort:"));
            let words = match (plain, self.open()) {
                (false, _) => "No alert fits this filter.",
                (true, true) => "No open alerts.",
                (true, false) => "No closed alerts.",
            };
            let empty = list_box(EMPTY_LIST, p).flex().items_center().justify_center();
            empty.text_color(color(p.fg_muted)).child(strong(words)).into_any_element()
        } else {
            let (lines, rows, now) = (self.lines.clone(), self.rows.clone(), time::now());
            let count = lines.len();
            let drawn = uniform_list(
                "alerts",
                count,
                cx.processor(move |this, range: Range<usize>, _, cx| {
                    let line = |i: usize| match lines.get(i)? {
                        Line::Group(name, count) => Some(this.head(name, *count, cx)),
                        Line::Alert(at) => rows.get(*at).map(|row| this.row(row, may, now, cx)),
                    };
                    range.filter_map(line).collect::<Vec<_>>()
                }),
            );
            list_box(ROW * count as f32, p)
                .relative()
                .child(drawn.track_scroll(&self.scroll).size_full())
                .child(Scrollbar::vertical(&self.scroll))
                .into_any_element()
        };
        vstack(12.)
            .size_full()
            .min_h_0()
            .pb(px(24.))
            .children(banners(&self.refused, cx))
            .child(div().flex_none().child(filter))
            .child(self.bar(may, cx))
            .child(list)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn row(number: u64, severity: &str, group: &str, created: &str) -> Row {
        Row {
            number,
            title: format!("Hole {number}"),
            severity: severity.into(),
            group: group.into(),
            place: "Cargo.lock".into(),
            created: created.into(),
            epss: number as f64 / 10.,
            facts: vec![("package", group.into()), ("ecosystem", "cargo".into())],
            ..Row::default()
        }
    }

    fn numbers(rows: &[Row]) -> Vec<u64> {
        rows.iter().map(|r| r.number).collect()
    }

    #[test]
    fn the_filter_knows_keys_and_words() {
        let one = row(1, "high", "tokio", "2026-12-01T00:00:00Z");
        for yes in
            ["", "is:open", "severity:high", "severity:low,HIGH", "package:tokio ecosystem:cargo", "hole", "cargo.lock"]
        {
            assert!(fits(&one, yes), "{yes}");
        }
        for no in ["severity:low", "package:tok", "package:serde hole", "nothing", "branch:main"] {
            assert!(!fits(&one, no), "{no}");
        }
    }

    #[test]
    fn the_worst_comes_first_unless_asked_otherwise() {
        let mut rows = vec![
            row(1, "low", "a", "2026-12-03T00:00:00Z"),
            row(2, "critical", "b", "2026-12-01T00:00:00Z"),
            row(3, "critical", "a", "2026-12-02T00:00:00Z"),
        ];
        order(&mut rows, "");
        assert_eq!(numbers(&rows), [3, 2, 1]);
        order(&mut rows, "newest");
        assert_eq!(numbers(&rows), [1, 3, 2]);
        order(&mut rows, "oldest");
        assert_eq!(numbers(&rows), [2, 3, 1]);
        order(&mut rows, "epss");
        assert_eq!(numbers(&rows), [3, 2, 1]);
    }

    #[test]
    fn groups_come_in_the_order_of_their_first_alert() {
        let rows = [row(3, "", "a", ""), row(2, "", "b", ""), row(1, "", "a", "")];
        let of = |name: &str, n| Line::Group(name.into(), n);
        assert_eq!(lines(&rows, true), [of("a", 2), Line::Alert(0), Line::Alert(2), of("b", 1), Line::Alert(1)]);
        assert_eq!(lines(&rows, false).len(), 3);
        assert!(lines(&[], true).is_empty());
    }

    #[test]
    fn only_what_a_person_closed_can_be_opened_again() {
        let of = |state: &str, reason: Option<&str>| {
            dependabot_row(&DependabotAlert {
                state: state.into(),
                dismissed_reason: reason.map(Into::into),
                ..Default::default()
            })
        };
        assert_eq!((of("open", None).closed, of("open", None).by_hand), (None, false));
        let dismissed = of("dismissed", Some("not_used"));
        assert_eq!(dismissed.closed.as_deref(), Some("Vulnerable code is not actually used"));
        assert!(dismissed.by_hand);
        assert_eq!((of("fixed", None).closed.as_deref(), of("fixed", None).by_hand), (Some("Fixed"), false));
    }

    #[test]
    fn a_secret_says_whether_it_works() {
        let of = |validity: &str| secret_row(&SecretAlert { validity: validity.into(), ..Default::default() });
        assert_eq!((of("active").place.as_str(), of("active").severity.as_str()), ("Still works", "critical"));
        assert_eq!(of("").severity, "");
    }
}
