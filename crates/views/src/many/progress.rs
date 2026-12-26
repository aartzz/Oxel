//! Progress and individual answers from GitHub.

use super::*;
use std::time::Duration;
use sync::bulk::{BulkPart, Step};
use ui::Tooltip;

fn complete(bulk: &Bulk) -> bool {
    bulk.parts.iter().all(|p| p.step == Step::Sent)
}

impl Many {
    /// Whether a list should leave its rows where they are: until all is sent, and while the line says so. What was
    /// refused or stopped stays longer, and must not keep a list from being fresh.
    pub fn busy(&self) -> bool {
        self.bulks.iter().any(|b| b.is_running() || complete(b))
    }

    /// Whether the page knows that all is sent. From then on its clock closes the line, which ends the change.
    #[cfg(test)]
    pub fn knows_all_is_sent(&self) -> bool {
        !self.bulks.is_empty() && self.bulks.iter().all(complete)
    }

    pub(super) fn progress(&mut self, cx: &mut Context<Self>) {
        let h = hub(cx).read(cx);
        let account = self.account;
        let Ok(bulks) = h.engine.bulks(account) else { return };
        let was_busy = self.busy();
        for bulk in &bulks {
            let old = self.bulks.iter().find(|b| b.id == bulk.id);
            let done = complete(bulk);
            let seconds = if done && !old.is_some_and(complete) {
                5
            } else if old.is_none() && bulk.is_running() {
                (bulk.started_at + 10).saturating_sub(store::now())
            } else {
                continue;
            };
            let id = bulk.id;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(seconds)).await;
                let _ = this.update(cx, |m, cx| {
                    if done && m.bulks.iter().any(|b| b.id == id && complete(b)) {
                        let _ = hub(cx).read(cx).engine.close_bulk(account, id);
                    } else {
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        self.bulks = bulks;
        if was_busy && !self.busy() {
            cx.emit(Finished);
        }
        cx.notify();
    }

    pub fn bar(&self, cx: &App) -> Option<Div> {
        let mut running = self.bulks.iter().rev().filter(|b| b.is_running());
        let b = running.next().or_else(|| self.bulks.last())?;
        let (account, id) = (self.account, b.id);
        let total = b.parts.len();
        let sent = b.count(|s| *s == Step::Sent);
        let refused = b.count(|s| matches!(s, Step::Refused(_)));
        let cut = b.count(|s| *s == Step::TakenBack);
        let going = b.is_running();
        let mut text = format!("{sent} of {total}");
        let button = if going {
            let more = running.count();
            if more > 0 {
                text.push_str(&format!(" and {more} more after it"));
            }
            let waiting = b.count(|s| *s == Step::Waiting);
            let tip = if waiting == 1 {
                "Takes back the 1 that wasn't sent yet".into()
            } else {
                format!("Takes back the {waiting} that weren't sent yet")
            };
            Button::new("stop-many")
                .label(if store::now() < b.started_at + 10 { "Undo" } else { "Stop" })
                .tooltip(tip)
                .on_click(move |_, _, cx| {
                    let _ = hub(cx).read(cx).engine.stop_bulk(account, id);
                })
        } else {
            if cut > 0 {
                let verb = if sent == 1 { "was" } else { "were" };
                let stay = if cut == 1 { "stays as it was" } else { "stay as they were" };
                text = format!("Stopped. {text} {verb} changed, {cut} {stay}.");
            } else {
                text.push_str(" done");
            }
            if refused > 0 {
                if cut > 0 {
                    text.push_str(&format!(" {refused} refused."));
                } else {
                    text.push_str(&format!(", {refused} refused"));
                }
            }
            Button::new("close-many")
                .ghost()
                .icon(Octicon::X)
                .accessibility_label("Close")
                .tooltip(if refused > 0 { "Close, and forget what was refused" } else { "Close" })
                .on_click(move |_, _, cx| {
                    let _ = hub(cx).read(cx).engine.close_bulk(account, id);
                })
        };
        let p = cx.palette();
        Some(
            hstack(12.)
                .flex_none()
                .h(px(40.))
                .px(px(12.))
                .border_1()
                .border_color(color(p.border_default))
                .rounded(px(6.))
                .child(b.name.clone())
                .child(
                    div()
                        .flex_1()
                        .rounded_full()
                        .overflow_hidden()
                        .h(px(8.))
                        .bg(color(p.bg_neutral_muted))
                        .child(div().h_full().w(relative(sent as f32 / total as f32)).bg(color(p.bg_success_emphasis))),
                )
                .child(text)
                .child(button.small()),
        )
    }

    fn parts(&self, index: usize) -> impl Iterator<Item = &BulkPart> {
        let row = self.choice.rows.get(index);
        self.bulks
            .iter()
            .rev()
            .flat_map(|b| &b.parts)
            .filter(move |p| row.is_some_and(|r| r.number == p.number && r.repo.eq_ignore_ascii_case(&p.repo)))
    }

    pub fn faded(&self, index: usize, state: Option<&str>) -> bool {
        let Some(row) = self.choice.rows.get(index) else { return false };
        matches!((state, row.open), (Some("open"), false) | (Some("closed"), true))
            && self.parts(index).any(|p| p.step == Step::Sent)
    }

    pub fn clock(&self, index: usize, cx: &App) -> Option<AnyElement> {
        self.parts(index).any(|p| matches!(p.step, Step::Waiting | Step::Sending)).then(|| {
            div()
                .id(("waiting", index))
                .flex_none()
                .tooltip(|w, cx| Tooltip::new("Waiting to be sent").build(w, cx))
                .child(octicon(Octicon::Clock, cx.palette().fg_muted))
                .into_any_element()
        })
    }

    /// About how much higher the question and the refusals make the box around the list.
    pub fn extra_height(&self, cx: &App) -> Pixels {
        let reasons = self.wish.as_ref().map_or(0, |wish| question::reasons(wish, &self.planned(wish, cx).0).len());
        let refused = (0..self.choice.rows.len())
            .filter(|&row| self.parts(row).any(|p| matches!(p.step, Step::Refused(_))))
            .count();
        px(24. * reasons as f32 + 36. * refused as f32)
    }

    pub fn refusal(&self, index: usize, cx: &App) -> Option<Div> {
        let (id, error) = self.parts(index).find_map(|p| match &p.step {
            Step::Refused(e) => Some((p.entry, e)),
            _ => None,
        })?;
        let account = self.account;
        let action = |label: &'static str, retry: bool| {
            Button::new((label, index)).small().label(label).on_click(move |_, _, cx| {
                cx.stop_propagation();
                let h = hub(cx).read(cx);
                if let Ok(entries) = h.store.outbox(Some(account))
                    && let Some(entry) = entries.iter().find(|e| e.id == id)
                {
                    let _ = if retry { h.engine.retry(entry) } else { h.engine.discard(entry) };
                }
            })
        };
        let danger = cx.palette().fg_danger;
        Some(
            hstack(6.)
                .text_color(color(danger))
                .child(octicon(Octicon::Alert, danger))
                .child(div().flex_1().min_w_0().child(error.clone()))
                .child(action("Try again", true))
                .child(action("Dismiss", false)),
        )
    }
}
