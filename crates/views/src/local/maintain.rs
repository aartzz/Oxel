//! What this clone takes on the disk, tidying it up, and commits that nothing names any more.

use super::{BusyOp, LocalPage, util::ago_unix};
use crate::{
    bits::{grouped, hstack, one_line, strong, vstack},
    code::format_bytes,
    releases::{Field, ask_for},
};
use git::{LostCommit, Space, Stop, Upkeep};
use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Button, Disableable, WindowExt, color};

/// More would hardly be read, and the newest come first.
const MOST_LOST: usize = 50;

#[derive(Default)]
pub(super) struct Tidying {
    doing: &'static str,
    stop: Stop,
    /// Before the last tidying.
    before: Option<u64>,
    lost: Option<Vec<LostCommit>>,
}

fn space_words(space: &Space, before: Option<u64>) -> String {
    let mut words = format!("The history takes {}: ", format_bytes(space.bytes));
    words += &match (space.packs, space.loose) {
        (0, loose) => format!("{} loose objects", grouped(loose)),
        (packs, loose) => {
            let packs = if packs == 1 { "1 pack".into() } else { format!("{} packs", grouped(packs)) };
            format!("{packs} and {} loose objects", grouped(loose))
        }
    };
    if space.leftovers > 0 {
        words += &format!(", {} files left over from something that was interrupted", grouped(space.leftovers));
    }
    words.push('.');
    if let Some(before) = before.filter(|&b| b != space.bytes) {
        words += &format!(" Before tidying up it was {}.", format_bytes(before));
    }
    words
}

impl LocalPage {
    fn tidy_up(&mut self, how: Upkeep, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let stop = Stop::default();
        self.tidying.stop = stop.clone();
        self.tidying.doing = "Tidying up…";
        // Some of them may be gone after this.
        self.tidying.lost = None;
        self.tidying.before = self.here.data.as_ref().map(|d| d.space.bytes);
        self.run_mutation(BusyOp::Upkeep, false, move |repo| repo.tidy_up(how, &stop).map(drop), cx);
    }

    fn ask_full_tidy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .title("Pack everything anew?")
                .description(
                    "In a big clone this takes minutes. Commits and files that nothing has led to for two weeks go for \
                     good: no branch, tag, stash, Undo or recent position. If you miss a commit, look for lost commits \
                     first.",
                )
                .show_cancel(true)
                .ok_text("Clean up")
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.tidy_up(Upkeep::Full, cx));
                    true
                })
        });
    }

    fn find_lost(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let stop = Stop::default();
        self.tidying.stop = stop.clone();
        self.tidying.doing = "Looking through the whole history…";
        self.look_first(
            BusyOp::Upkeep,
            move |repo| repo.lost_commits(MOST_LOST, &stop),
            |found, window, cx| {
                cx.defer_in(window, move |this, _, cx| {
                    if found.is_some() {
                        this.tidying.lost = found;
                    }
                    cx.notify();
                });
            },
            window,
            cx,
        );
    }

    fn bring_back_lost(&mut self, oid: String, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        let go = move |values: &[String], cx: &mut App| {
            let name = values.first().cloned().unwrap_or_default();
            if name.is_empty() {
                return Some("Give the branch a name.");
            }
            let oid = oid.clone();
            let _ = view.update(cx, |this, cx| {
                this.run_mutation(BusyOp::Branch, false, move |repo| repo.create_branch(&name, Some(&oid), false), cx)
            });
            None
        };
        let field = Field { label: "New branch", hint: "found-again", value: String::new() };
        ask_for("Bring this commit back on a branch", "Create branch", vec![field], go, window, cx);
    }

    pub(super) fn tidy_rows(&self, space: &Space, busy: bool, cx: &Context<Self>) -> Div {
        let p = cx.palette();
        let muted = |text: String| div().text_size(px(12.)).text_color(color(p.fg_muted)).child(text);
        let rows = vstack(8.).child(strong("Space on this Mac")).child(space_words(space, self.tidying.before)).child(
            if self.busy == Some(BusyOp::Upkeep) {
                let asked = self.tidying.stop.is_asked();
                hstack(8.).child(if asked { "Stopping…" } else { self.tidying.doing }).child(
                    Button::new("stop-tidying").small().label("Stop").disabled(asked).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.tidying.stop.stop();
                            cx.notify();
                        },
                    )),
                )
            } else {
                hstack(8.)
                    .flex_wrap()
                    .child(
                        Button::new("tidy-quick")
                            .small()
                            .label("Tidy up")
                            .tooltip("Packs loose objects, which makes git faster. Nothing is thrown away.")
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| this.tidy_up(Upkeep::Quick, cx))),
                    )
                    .child(
                        Button::new("tidy-full")
                            .small()
                            .label("Pack everything anew…")
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| this.ask_full_tidy(window, cx))),
                    )
                    .child(
                        Button::new("find-lost")
                            .small()
                            .label("Look for lost commits")
                            .tooltip("Commits that no branch, tag, stash or recent position leads to")
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, window, cx| this.find_lost(window, cx))),
                    )
            },
        );
        let Some(lost) = &self.tidying.lost else { return rows };
        // Those that are back on a branch by now aren't lost.
        let lost: Vec<_> = lost.iter().filter(|c| !self.branches.iter().any(|b| b.oid == c.oid)).collect();
        if lost.is_empty() {
            return rows.child(muted("No commit is lost.".into()));
        }
        let about = "Lost commits, the newest first. Each also brings back those before it.";
        rows.child(muted(about.into())).children(lost.into_iter().enumerate().map(|(i, commit)| {
            let oid = commit.oid.clone();
            let short = &commit.oid[..commit.oid.len().min(7)];
            hstack(8.)
                .child(
                    vstack(2.)
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().child(one_line(&commit.subject)))
                        .child(muted(format!("{short} · {} · {}", commit.author, ago_unix(commit.time)))),
                )
                .child(
                    Button::new(("bring-back-lost", i)).small().label("Bring back…").disabled(busy).on_click(
                        cx.listener(move |this, _, window, cx| this.bring_back_lost(oid.clone(), window, cx)),
                    ),
                )
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::space_words;
    use git::Space;

    #[test]
    fn the_space_in_words() {
        let mut space = Space { loose: 1200, bytes: 2_000_000, ..Space::default() };
        assert!(space_words(&space, None).ends_with(": 1,200 loose objects."));
        space.packs = 1;
        space.leftovers = 3;
        let words = space_words(&space, Some(5_000_000));
        assert!(words.contains("1 pack and 1,200 loose objects, 3 files left over"), "{words}");
        assert!(words.contains("Before tidying up it was"), "{words}");
        assert!(!space_words(&space, Some(2_000_000)).contains("Before"));
    }
}
