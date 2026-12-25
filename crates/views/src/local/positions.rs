//! Where a branch was, newest first.

use super::{
    BusyOp, LocalPage,
    util::{ago_unix, describe_git_error},
};
use crate::bits::{hstack, one_line, tag, vstack};
use git::Position;
use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Button, Disableable, DropdownMenu, Octicon, color, menu_item, octicon};

const HEAD_LABEL: &str = "Every switch and commit";

#[derive(Default)]
pub(super) struct Positions {
    branch: Option<String>,
    shown: String,
    list: Option<Vec<Position>>,
    error: Option<String>,
    reading: Option<Task<()>>,
}

fn words(came: &str, left: Option<&str>) -> String {
    match left {
        Some(left) => format!("After {came}, before {left}"),
        None => format!("After {came}"),
    }
}

fn can_go_back(branch: &str, now: &str, position: &Position) -> bool {
    !branch.is_empty() && position.there && position.oid != now
}

impl LocalPage {
    pub(super) fn read_positions(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else { return };
        let branch =
            self.positions.branch.clone().or_else(|| self.status.as_ref()?.head.branch.clone()).unwrap_or_default();
        if self.positions.shown != branch {
            self.positions.list = None;
            self.positions.shown = branch.clone();
        }
        self.positions.error = None;
        let work = cx.background_spawn(async move { repo.positions(&branch, 200) });
        self.positions.reading = Some(cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(list) => this.positions.list = Some(list),
                    Err(err) => {
                        this.positions.list = None;
                        this.positions.error = Some(describe_git_error(&err).0);
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn render_positions(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let busy = self.busy.is_some();
        let branch = &self.positions.shown;
        let names: Vec<_> = self.branches.iter().filter(|b| b.remote.is_none()).map(|b| b.name.clone()).collect();
        let view = cx.weak_entity();
        let picker = Button::new("positions-branch")
            .small()
            .label(if branch.is_empty() { HEAD_LABEL.to_owned() } else { branch.clone() })
            .disabled(busy)
            .dropdown_menu(move |mut menu, _, _| {
                for name in names.iter().cloned().chain([String::new()]) {
                    let view = view.clone();
                    let item = if name.is_empty() {
                        menu_item(HEAD_LABEL, Octicon::History)
                    } else {
                        menu_item(name.clone(), Octicon::GitBranch)
                    };
                    menu = menu.item(item.on_click(move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.positions.branch = Some(name.clone());
                            this.read_positions(cx);
                            cx.notify();
                        });
                    }));
                }
                menu
            });
        let head = hstack(8.)
            .px(px(16.))
            .py(px(10.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(picker)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(12.))
                    .text_color(color(p.fg_muted))
                    .child("Where this branch was. Git remembers it for about 90 days."),
            )
            .child(if self.busy == Some(BusyOp::Upkeep) {
                self.stop_tidying(cx).into_any_element()
            } else {
                Button::new("find-lost")
                    .small()
                    .label("Look for lost commits and closed stashes")
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.find_lost(window, cx)))
                    .into_any_element()
            });
        let mut rows = vstack(0.).child(head).children(self.lost_rows(busy, cx).map(|d| d.px(px(16.)).py(px(8.))));
        match self.positions.list.as_deref() {
            Some([]) => rows = rows.child(div().p(px(16.)).child("Nothing is remembered about this branch yet.")),
            Some(list) => {
                rows =
                    rows.children(list.iter().enumerate().map(|(i, pos)| self.position_row(i, pos, &list[0].oid, cx)))
            }
            None => {
                if let Some(error) = &self.positions.error {
                    rows = rows.child(div().p(px(16.)).child(error.clone()));
                }
            }
        }
        div().id("positions-scroll").size_full().overflow_y_scroll().child(rows).into_any_element()
    }

    fn position_row(&self, i: usize, pos: &Position, now: &str, cx: &Context<Self>) -> Div {
        let p = cx.palette();
        let busy = self.busy.is_some();
        let branch = &self.positions.shown;
        let subject = if pos.there {
            div().truncate().child(one_line(&pos.subject))
        } else {
            div().truncate().text_color(color(p.fg_muted)).child("This commit was cleaned up")
        };
        let title = hstack(6.)
            .min_w_0()
            .child(subject)
            .when(i == 0 && !branch.is_empty(), |d| d.child(tag("Now", p.fg_accent, p.border_accent_emphasis)));
        let detail = hstack(4.)
            .text_size(px(12.))
            .text_color(color(p.fg_muted))
            .child(div().font_family(cx.look().code_font.clone()).child(pos.oid[..7].to_owned()))
            .child(div().truncate().child(format!(
                "· {} · {}",
                words(&pos.came, pos.left.as_deref()),
                ago_unix(pos.time)
            )));
        hstack(10.)
            .px(px(16.))
            .py(px(8.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(octicon(Octicon::History, p.fg_muted))
            .child(vstack(2.).flex_1().min_w_0().child(title).child(detail))
            .when(can_go_back(branch, now, pos), |d| {
                let (branch, now, pos) = (branch.clone(), now.to_owned(), pos.clone());
                d.child(Button::new(("go-back", i)).small().label("Go back…").disabled(busy).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.ask_go_back(branch.clone(), now.clone(), pos.clone(), window, cx);
                    },
                )))
            })
            .when(pos.there, |d| {
                let oid = pos.oid.clone();
                d.child(Button::new(("branch-at", i)).small().label("New branch here…").disabled(busy).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.ask_branch_at(oid.clone(), "Start a branch from this position", window, cx);
                    }),
                ))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn what_moved_the_branch() {
        assert_eq!(words("the commit", None), "After the commit");
        assert_eq!(words("the clone", Some("the merge")), "After the clone, before the merge");
    }

    #[test]
    fn only_a_different_commit_still_there_on_a_named_branch() {
        let mut pos = Position {
            oid: "old".into(),
            time: 0,
            came: String::new(),
            left: None,
            subject: String::new(),
            there: true,
        };
        assert!(can_go_back("main", "new", &pos));
        assert!(!can_go_back("", "new", &pos));
        assert!(!can_go_back("main", "old", &pos));
        pos.there = false;
        assert!(!can_go_back("main", "new", &pos));
    }
}
