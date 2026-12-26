//! Drawing helpers for project field values, pills, and option colors.

use github::{models::Label, projects::LinkedPr};
use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Octicon, Palette, Tooltip, color, octicon};

use super::model::{Cell, ItemKind, format_number};
use crate::{
    Route, avatar,
    bits::{code_title, has_profile, hstack, label_chip, leads_to, tag},
    cards::{self, Subject},
};

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// Background, border and foreground colors for GitHub's project option color names.
pub fn option_colors(name: &str, p: &Palette) -> (Hsla, Hsla, Hsla) {
    match name.to_ascii_uppercase().as_str() {
        "BLUE" => (color(p.bg_accent_muted), color(p.border_accent_muted), color(p.fg_accent)),
        "GREEN" => (color(p.bg_success_muted), color(p.border_success_muted), color(p.fg_success)),
        "YELLOW" => (color(p.bg_attention_muted), color(p.border_attention_muted), color(p.fg_attention)),
        "ORANGE" => (color(p.bg_severe_muted), color(p.fg_severe).opacity(0.4), color(p.fg_severe)),
        "RED" => (color(p.bg_danger_muted), color(p.border_danger_muted), color(p.fg_danger)),
        "PINK" => (color(p.fg_sponsors).opacity(0.15), color(p.fg_sponsors).opacity(0.4), color(p.fg_sponsors)),
        "PURPLE" => (color(p.bg_done_muted), color(p.border_done_emphasis).opacity(0.5), color(p.fg_done)),
        _ => (color(p.bg_neutral_muted), color(p.border_default), color(p.fg_muted)),
    }
}

/// A tinted 20px pill for single-select, multi-select, iteration and project status values.
pub fn tinted_pill(label: &str, color_name: &str, p: &Palette) -> Div {
    let (bg, border, fg) = option_colors(color_name, p);
    div()
        .flex_none()
        .max_w_full()
        .h(px(20.))
        .px(px(8.))
        .flex()
        .items_center()
        .rounded_full()
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_color(fg)
        .text_size(px(12.))
        .line_height(px(18.))
        .font_weight(FontWeight::MEDIUM)
        .truncate()
        .child(label.to_string())
}

/// Small colored ring shown next to a single-select group header.
pub fn option_ring(color_name: &str, p: &Palette) -> Div {
    let (bg, _, fg) = option_colors(color_name, p);
    div().size(px(14.)).flex_none().rounded_full().border_2().border_color(fg).bg(bg)
}

/// Formats `"2026-12-23"` or `"2026-12-23T..."` as `"Dec 23, 2026"`.
pub fn format_date(raw: &str) -> String {
    let part = raw.get(0..10).unwrap_or(raw);
    let mut segs = part.split('-');
    let (Some(y), Some(m), Some(d)) = (segs.next(), segs.next(), segs.next()) else {
        return raw.to_string();
    };
    let (Ok(year), Ok(month), Ok(day)) = (y.parse::<i32>(), m.parse::<usize>(), d.parse::<u32>()) else {
        return raw.to_string();
    };
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return raw.to_string();
    }
    format!("{} {day}, {year}", MONTHS[month - 1])
}

/// State icon and color for an item's title cell.
pub fn item_icon(
    kind: ItemKind,
    state: Option<&str>,
    state_reason: Option<&str>,
    is_draft: bool,
    p: &Palette,
) -> (Octicon, u32) {
    match kind {
        ItemKind::Redacted => (Octicon::Lock, p.fg_muted),
        ItemKind::Draft => (Octicon::IssueDraft, p.fg_muted),
        ItemKind::PullRequest => match state.unwrap_or("OPEN") {
            "MERGED" => (Octicon::GitMerge, p.fg_done),
            "CLOSED" => (Octicon::GitPullRequestClosed, p.fg_closed),
            _ if is_draft => (Octicon::GitPullRequestDraft, p.fg_muted),
            _ => (Octicon::GitPullRequest, p.fg_open),
        },
        ItemKind::Issue => match state.unwrap_or("OPEN") {
            "OPEN" => (Octicon::IssueOpened, p.fg_open),
            _ if matches!(state_reason, Some("NOT_PLANNED" | "DUPLICATE")) => (Octicon::Skip, p.fg_muted),
            _ => (Octicon::IssueClosed, p.fg_done),
        },
    }
}

fn pr_icon(pr: &LinkedPr, p: &Palette) -> (Octicon, u32) {
    item_icon(ItemKind::PullRequest, Some(&pr.state), None, pr.is_draft, p)
}

/// Draws a single table cell value.
pub fn draw_cell(account: u64, row_id: usize, col: usize, cell: &Cell, cx: &App) -> AnyElement {
    let p = cx.palette();
    match cell {
        Cell::Empty => div().into_any_element(),
        Cell::Title { title, number, kind, state, state_reason, is_draft, repo } => {
            let (icon, tint) = item_icon(*kind, state.as_deref(), state_reason.as_deref(), *is_draft, p);
            if *kind == ItemKind::Redacted {
                return hstack(8.)
                    .w_full()
                    .min_w_0()
                    .text_color(color(p.fg_muted))
                    .child(octicon(icon, tint))
                    .child(div().flex_1().min_w_0().truncate().child("You can't see this item"))
                    .into_any_element();
            }
            let route = match (*kind, repo, number) {
                (ItemKind::Issue, Some(r), Some(n)) => Some(Route::Issue { repo: r.clone(), number: *n }),
                (ItemKind::PullRequest, Some(r), Some(n)) => Some(Route::pull(r.clone(), *n)),
                _ => None,
            };
            let text = div().min_w_0().truncate().child(code_title(title, cx));
            let title_el = match route {
                Some(route) => {
                    let link = leads_to(
                        text.id(SharedString::from(format!("pt-{row_id}-{col}"))).aria_label(title.clone()),
                        account,
                        route.clone(),
                    )
                    .hover(|s| s.text_color(color(p.fg_link)).underline());
                    match cards::of(&route) {
                        Some(subject) => cards::pointed(link, account, subject),
                        None => link,
                    }
                    .into_any_element()
                }
                None => text.into_any_element(),
            };
            hstack(8.)
                .w_full()
                .min_w_0()
                .child(octicon(icon, tint))
                .child(title_el)
                .children(
                    number.map(|n| {
                        div().flex_none().text_size(px(12.)).text_color(color(p.fg_muted)).child(format!("#{n}"))
                    }),
                )
                .into_any_element()
        }
        Cell::Text(s) => div().w_full().min_w_0().truncate().child(s.clone()).into_any_element(),
        Cell::Number(n) => div().w_full().flex().justify_end().child(format_number(*n)).into_any_element(),
        Cell::Date(d) => div().w_full().min_w_0().truncate().child(format_date(d)).into_any_element(),
        Cell::Choice(c) => hstack(0.).min_w_0().child(tinted_pill(&c.name, &c.color, p)).into_any_element(),
        Cell::Choices(list) => hstack(4.)
            .min_w_0()
            .overflow_hidden()
            .children(list.iter().map(|c| tinted_pill(&c.name, &c.color, p)))
            .into_any_element(),
        Cell::Iteration(it) => hstack(0.).min_w_0().child(tinted_pill(&it.title, "BLUE", p)).into_any_element(),
        Cell::Assignees(people) => {
            let faces = people.iter().take(3).enumerate().map(|(i, u)| {
                let login = u.login.clone();
                let el = div()
                    .id(SharedString::from(format!("pa-{row_id}-{col}-{i}")))
                    .flex_none()
                    .when(i > 0, |d| d.ml(px(-4.)))
                    .rounded_full()
                    .border_1()
                    .border_color(color(p.bg_default))
                    .tooltip(move |window, cx| Tooltip::new(login.clone()).build(window, cx))
                    .child(avatar(account, &u.avatar_url, 20., cx));
                if has_profile(&u.login) {
                    cards::pointed(el, account, Subject::Person { login: u.login.clone() })
                } else {
                    el
                }
            });
            let names = (people.len() <= 2).then(|| {
                let text = people.iter().map(|u| u.login.as_str()).collect::<Vec<_>>().join(", ");
                div().flex_1().min_w_0().truncate().text_size(px(12.)).text_color(color(p.fg_muted)).child(text)
            });
            hstack(6.)
                .w_full()
                .min_w_0()
                .child(hstack(0.).flex_none().children(faces))
                .children(names)
                .into_any_element()
        }
        Cell::Labels(labels) => hstack(4.)
            .min_w_0()
            .overflow_hidden()
            .children(labels.iter().map(|l| {
                let label = Label { name: l.name.clone(), color: l.color.clone(), description: None };
                label_chip(&label, p)
            }))
            .into_any_element(),
        Cell::Milestone(m) => hstack(6.)
            .w_full()
            .min_w_0()
            .child(octicon(Octicon::Milestone, p.fg_muted))
            .child(div().flex_1().min_w_0().truncate().child(m.title.clone()))
            .into_any_element(),
        Cell::Repository(repo) => hstack(6.)
            .w_full()
            .min_w_0()
            .child(octicon(Octicon::Repo, p.fg_muted))
            .child(div().flex_1().min_w_0().truncate().text_color(color(p.fg_muted)).child(repo.clone()))
            .into_any_element(),
        Cell::LinkedPrs(prs) => hstack(6.)
            .min_w_0()
            .overflow_hidden()
            .children(prs.iter().enumerate().map(|(i, pr)| {
                let (icon, tint) = pr_icon(pr, p);
                let label = format!("#{}", pr.number);
                let chip = hstack(4.)
                    .id(SharedString::from(format!("plpr-{row_id}-{col}-{i}")))
                    .aria_label(format!(
                        "Pull request #{}{}",
                        pr.number,
                        if pr.repository.name_with_owner.is_empty() {
                            String::new()
                        } else {
                            format!(" in {}", pr.repository.name_with_owner)
                        }
                    ))
                    .flex_none()
                    .text_size(px(12.))
                    .text_color(color(p.fg_muted))
                    .child(octicon(icon, tint))
                    .child(label);
                if pr.repository.name_with_owner.is_empty() {
                    chip.into_any_element()
                } else {
                    cards::pointed(
                        leads_to(chip, account, Route::pull(pr.repository.name_with_owner.clone(), pr.number))
                            .hover(|s| s.text_color(color(p.fg_link)).underline()),
                        account,
                        Subject::Thread { repo: pr.repository.name_with_owner.clone(), number: pr.number },
                    )
                    .into_any_element()
                }
            }))
            .into_any_element(),
        Cell::Reviewers(reviewers) => hstack(0.)
            .min_w_0()
            .overflow_hidden()
            .children(reviewers.iter().take(4).enumerate().map(|(i, r)| {
                let name = r.name.clone();
                let el = div()
                    .id(SharedString::from(format!("pr-{row_id}-{col}-{i}")))
                    .flex_none()
                    .when(i > 0, |d| d.ml(px(-4.)))
                    .rounded_full()
                    .border_1()
                    .border_color(color(p.bg_default))
                    .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
                    .child(avatar(account, &r.avatar_url, 20., cx));
                if !r.is_team && has_profile(&r.name) {
                    cards::pointed(el, account, Subject::Person { login: r.name.clone() })
                } else {
                    el
                }
            }))
            .into_any_element(),
        Cell::Parent(parent) => {
            let link = div()
                .id(SharedString::from(format!("pp-{row_id}-{col}")))
                .aria_label(parent.title.clone())
                .min_w_0()
                .truncate()
                .child(parent.title.clone());
            if parent.repository.name_with_owner.is_empty() {
                link.into_any_element()
            } else {
                cards::pointed(
                    leads_to(
                        link,
                        account,
                        Route::Issue { repo: parent.repository.name_with_owner.clone(), number: parent.number },
                    )
                    .hover(|s| s.text_color(color(p.fg_link)).underline()),
                    account,
                    Subject::Thread { repo: parent.repository.name_with_owner.clone(), number: parent.number },
                )
                .into_any_element()
            }
        }
        Cell::SubIssues(s) => {
            let pct = (s.completed as f32 / s.total.max(1) as f32).clamp(0.0, 1.0);
            let bar = div()
                .w(px(56.))
                .h(px(6.))
                .flex_none()
                .rounded_full()
                .bg(color(p.bg_neutral_muted))
                .overflow_hidden()
                .child(div().h_full().w(relative(pct)).bg(color(p.bg_success_emphasis)));
            hstack(8.)
                .min_w_0()
                .child(bar)
                .child(
                    div()
                        .flex_none()
                        .text_size(px(12.))
                        .text_color(color(p.fg_muted))
                        .child(format!("{}/{}", s.completed, s.total)),
                )
                .into_any_element()
        }
        Cell::IssueType(t) => {
            let tint = crate::thread::side::type_color(t.color.as_deref(), p);
            hstack(0.).min_w_0().child(tag(t.name.clone(), tint, tint)).into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn formats_dates_cleanly() {
        assert_eq!(format_date("2026-12-23"), "Dec 23, 2026");
        assert_eq!(format_date("2026-01-05T14:30:00Z"), "Jan 5, 2026");
        assert_eq!(format_date("not-a-date"), "not-a-date");
    }
}
