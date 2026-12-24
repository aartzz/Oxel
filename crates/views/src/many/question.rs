//! Explain what will change before adding anything to the outbox.

use super::*;

fn words(wish: &Wish, n: usize, kind: &str) -> (&'static str, String, String) {
    let what = format!("{n} {kind}{}", if n == 1 { "" } else { "s" });
    let (name, question) = match wish {
        Wish::Close(reason) => {
            let how = match (kind, *reason) {
                ("pull request", _) => "",
                (_, "completed") => " as completed",
                _ => " as not planned",
            };
            ("Close", format!("Close {what}{how}"))
        }
        Wish::Reopen => ("Open", format!("Open {what}")),
        Wish::Milestone(Some((_, title))) => ("Set milestone", format!("Set the milestone of {what} to {title}")),
        Wish::Milestone(None) => ("Clear milestone", format!("Clear the milestone of {what}")),
        Wish::Read => return ("Mark as read", format!("Mark {n} as read?"), format!("Mark {n} as read")),
        Wish::Subscribe(true) => ("Subscribe", format!("Subscribe to {what}")),
        Wish::Subscribe(false) => ("Unsubscribe", format!("Unsubscribe from {what}")),
        Wish::Labels { add, remove } | Wish::Assign { add, remove } => {
            let labels = matches!(wish, Wish::Labels { .. });
            let names = |list: &[String]| {
                let prefix = if !labels {
                    ""
                } else if list.len() == 1 {
                    "the label "
                } else {
                    "the labels "
                };
                format!("{prefix}{}", list.join(", "))
            };
            let (give, take) = if labels { ("Add", "Remove") } else { ("Assign", "Unassign") };
            if remove.is_empty() {
                (give, format!("{give} {} to {what}", names(add)))
            } else if add.is_empty() {
                (take, format!("{take} {} from {what}", names(remove)))
            } else {
                (
                    "Update",
                    format!(
                        "{give} {} to {what} and {} {} from {}",
                        names(add),
                        take.to_lowercase(),
                        names(remove),
                        if n == 1 { "it" } else { "them" }
                    ),
                )
            }
        }
    };
    let button = match wish {
        Wish::Subscribe(_) => question.clone(),
        Wish::Labels { .. } | Wish::Assign { .. } | Wish::Milestone(_) => format!("Update {what}"),
        _ => format!("{name} {what}"),
    };
    (name, format!("{question}?"), button)
}

pub(super) fn reasons(wish: &Wish, plan: &Plan) -> Vec<String> {
    let mut lines = vec![];
    let are = |n| if n == 1 { "is" } else { "are" };
    let n = plan.same;
    if n > 0 {
        let state = match wish {
            Wish::Close(_) => "closed",
            Wish::Reopen => "open",
            Wish::Read => "read",
            _ => "up to date",
        };
        lines.push(format!("{n} {} {state} already.", are(n)));
    }
    let n = plan.merged;
    if n > 0 {
        lines.push(format!("{n} {} merged.", are(n)));
    }
    if !plan.refused.is_empty() {
        let repos = plan.refused.iter().map(|(repo, n)| format!("{repo} ({n})")).collect::<Vec<_>>().join(", ");
        lines.push(format!("Left out, because you can't write there: {repos}."));
    }
    if !plan.unknown.is_empty() {
        lines.push("Looking up where you may write…".into());
    }
    lines
}

fn named(ask: String, plan: &Plan) -> Asked {
    (ask, plan.items.iter().map(|item| (item.repo.clone(), item.number)).collect())
}

impl Many {
    pub(super) fn planned(&self, wish: &Wish, cx: &App) -> (Plan, &'static str) {
        let h = hub(cx).read(cx);
        let inbox =
            if matches!(wish, Wish::Read) { h.store.inbox(Some(self.account)).unwrap_or_default() } else { vec![] };
        let rows = self.choice.targets();
        let kind = if rows.iter().all(|r| r.pull) {
            "pull request"
        } else if rows.iter().any(|r| r.pull) {
            "item"
        } else {
            "issue"
        };
        let plan = plan::plan(
            wish,
            &rows,
            |repo| {
                let r = h.saved::<Repository>(self.account, &wants::repository(repo))?;
                let p = &r.permissions;
                Some(p.triage || p.push || p.maintain || p.admin)
            },
            |repo, n| {
                inbox
                    .iter()
                    .find(|t| t.unread && t.number == Some(n) && t.repo.eq_ignore_ascii_case(repo))
                    .map(|t| t.id.clone())
            },
        );
        (plan, kind)
    }

    /// Sends what the question on screen named. If a page has changed that since, the new question shows instead.
    pub(super) fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(wish) = &self.wish else { return };
        let (plan, kind) = self.planned(wish, cx);
        if !plan.unknown.is_empty() {
            return;
        }
        let (name, ask, _) = words(wish, plan.items.len(), kind);
        if self.asked != Some(named(ask, &plan)) {
            cx.notify();
            return;
        }
        if plan.items.is_empty() {
            self.cancel(window, cx);
            return;
        }
        match hub(cx).read(cx).engine.bulk(self.account, name, plan.items) {
            Ok(_) => {
                self.clear();
                self.focus.focus(window, cx);
            }
            Err(err) => self.error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub(super) fn question(&mut self, wish: &Wish, cx: &mut Context<Self>) -> Stateful<Div> {
        let (plan, kind) = self.planned(wish, cx);
        let (_, ask, button) = words(wish, plan.items.len(), kind);
        self.asked = Some(named(ask.clone(), &plan));
        let pending = !plan.unknown.is_empty();
        let empty = plan.items.is_empty() && !pending;
        let p = cx.palette();
        let mut text = vstack(2.).flex_1().min_w_0().when(!plan.items.is_empty(), |d| d.child(ask));
        for line in reasons(wish, &plan) {
            text = text.child(div().text_color(color(p.fg_muted)).child(line));
        }
        hstack(8.)
            .id("question")
            .key_context("Confirming")
            .track_focus(&self.asking)
            .on_action(cx.listener(|m, _: &Confirm, window, cx| m.confirm(window, cx)))
            .flex_1()
            .py(px(7.))
            .child(text.children(self.error.clone()))
            .child(
                // Enter on the button itself must not confirm.
                div().on_action(cx.listener(|m, _: &Confirm, window, cx| m.cancel(window, cx))).child(
                    Button::new("cancel-many")
                        .label(if empty { "OK" } else { "Cancel" })
                        .on_click(cx.listener(|m, _, window, cx| m.cancel(window, cx))),
                ),
            )
            .when(!empty, |d| {
                d.child(
                    Button::new("confirm-many")
                        .primary()
                        .label(button)
                        .disabled(pending)
                        .on_click(cx.listener(|m, _, window, cx| m.confirm(window, cx))),
                )
            })
    }
}
