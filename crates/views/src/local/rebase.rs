//! Interactive rebase plan editor: reorder steps, choose pick/reword/squash/fixup/drop, and run.

use git::{RebaseAction, RebaseStep};
use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Button, ButtonVariants, Disableable, Input, InputEvent, InputState, Octicon, color, octicon};

use super::{BusyOp, LocalPage};
use crate::bits::{hstack, icon_button, strong, vstack};

/// Moves step at `index` by `delta` (`-1` up, `+1` down) and returns the new index.
pub fn move_step(steps: &mut [RebaseStep], index: usize, delta: isize) -> usize {
    if steps.is_empty() || index >= steps.len() {
        return index.min(steps.len().saturating_sub(1));
    }
    let target = index.saturating_add_signed(delta).min(steps.len() - 1);
    if target != index {
        steps.swap(index, target);
    }
    target
}

/// Sets the action on `steps[index]`.
pub fn set_step_action(steps: &mut [RebaseStep], index: usize, action: RebaseAction) {
    if let Some(step) = steps.get_mut(index) {
        step.action = action;
    }
}

pub(crate) struct RebaseEditor {
    pub onto: String,
    pub steps: Vec<RebaseStep>,
    pub selected: usize,
    pub reword_input: Entity<InputState>,
    pub reword_index: Option<usize>,
}

impl RebaseEditor {
    pub fn new(onto: String, steps: Vec<RebaseStep>, window: &mut Window, cx: &mut Context<LocalPage>) -> Self {
        let reword_input = cx.new(|cx| InputState::new(window, cx).placeholder("New commit message…"));
        cx.subscribe_in(&reword_input, window, |this, input, event: &InputEvent, window, cx| {
            if let Some(ed) = &mut this.rebase {
                match event {
                    InputEvent::Change => {
                        if let Some(ix) = ed.reword_index {
                            let val = input.read(cx).value().to_string();
                            set_step_action(&mut ed.steps, ix, RebaseAction::Reword(val));
                            cx.notify();
                        }
                    }
                    InputEvent::PressEnter { .. } => {
                        ed.reword_index = None;
                        this.focus.clone().focus(window, cx);
                        cx.notify();
                    }
                    _ => {}
                }
            }
        })
        .detach();
        Self { onto, steps, selected: 0, reword_input, reword_index: None }
    }
}

impl LocalPage {
    pub(crate) fn open_interactive_rebase(&mut self, onto: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else { return };
        let onto_bg = onto.clone();
        let work = cx.background_spawn(async move { repo.rebase_plan(&onto_bg) });
        cx.spawn_in(window, async move |this, cx| {
            let res = work.await;
            let _ = this.update_in(cx, |this, window, cx| match res {
                Ok(steps) if steps.is_empty() => {
                    this.set_plain_error("No commits between that commit and HEAD to rebase.".into(), cx);
                }
                Ok(steps) => {
                    this.rebase = Some(RebaseEditor::new(onto, steps, window, cx));
                    this.focus.clone().focus(window, cx);
                    cx.notify();
                }
                Err(err) => this.set_git_error(err, cx),
            });
        })
        .detach();
    }

    pub(crate) fn rebase_move(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(ed) = &mut self.rebase else { return };
        ed.selected = move_step(&mut ed.steps, ed.selected, delta);
        ed.reword_index = None;
        cx.notify();
    }

    pub(crate) fn rebase_step_select(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(ed) = &mut self.rebase else { return };
        if ed.steps.is_empty() {
            return;
        }
        ed.selected = ed.selected.saturating_add_signed(delta).min(ed.steps.len() - 1);
        cx.notify();
    }

    pub(crate) fn rebase_set_action(&mut self, action: RebaseAction, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = &mut self.rebase else { return };
        let ix = ed.selected;
        if ix >= ed.steps.len() {
            return;
        }
        if matches!(action, RebaseAction::Reword(_)) {
            let current = match &ed.steps[ix].action {
                RebaseAction::Reword(m) if !m.is_empty() => m.clone(),
                _ => ed.steps[ix].subject.clone(),
            };
            set_step_action(&mut ed.steps, ix, RebaseAction::Reword(current.clone()));
            ed.reword_index = Some(ix);
            ed.reword_input.update(cx, |input, cx| {
                input.set_value(current, window, cx);
                input.focus(window, cx);
            });
        } else {
            set_step_action(&mut ed.steps, ix, action);
            ed.reword_index = None;
        }
        cx.notify();
    }

    fn start_interactive_rebase(&mut self, cx: &mut Context<Self>) {
        let Some(ed) = self.rebase.take() else { return };
        let onto = ed.onto;
        let steps = ed.steps;
        self.run_mutation(BusyOp::Rebase, true, move |repo| repo.run_rebase(&onto, &steps), cx);
    }

    pub(crate) fn render_rebase_editor(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ed = self.rebase.as_ref()?;
        let p = cx.palette();
        let busy = self.busy.is_some();
        let short_onto = &ed.onto[..ed.onto.len().min(7)];

        let rows = ed.steps.iter().enumerate().map(|(i, step)| {
            let active = ed.selected == i;
            let short = &step.oid[..step.oid.len().min(7)];
            let (act_label, act_color) = match &step.action {
                RebaseAction::Pick => ("pick", p.fg_success),
                RebaseAction::Reword(_) => ("reword", p.fg_note),
                RebaseAction::Squash => ("squash", p.fg_done),
                RebaseAction::Fixup => ("fixup", p.fg_attention),
                RebaseAction::Drop => ("drop", p.fg_danger),
                RebaseAction::Amend(_) | RebaseAction::Gone => ("change", p.fg_note),
            };
            let is_rewording = ed.reword_index == Some(i);
            let act_btn = |id: &'static str, label: &'static str, matches_cur: bool, action: RebaseAction| {
                Button::new((id, i))
                    .xsmall()
                    .when(matches_cur, |b| b.primary())
                    .when(!matches_cur, |b| b.ghost())
                    .label(label)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(ed) = &mut this.rebase {
                            ed.selected = i;
                        }
                        this.rebase_set_action(action.clone(), window, cx);
                    }))
            };

            vstack(4.)
                .id(("rebase-step", i))
                .role(Role::ListItem)
                .aria_label(format!("{act_label} {short}: {}", step.subject))
                .aria_selected(active)
                .px(px(12.))
                .py(px(6.))
                .border_b_1()
                .border_color(color(p.border_muted))
                .when(active, |d| d.bg(color(p.control_transparent_bg_selected)))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(ed) = &mut this.rebase {
                        ed.selected = i;
                        cx.notify();
                    }
                }))
                .child(
                    hstack(8.)
                        .child(
                            div()
                                .w(px(54.))
                                .flex_none()
                                .font_family(cx.look().code_font.clone())
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(act_color))
                                .child(act_label),
                        )
                        .child(
                            div()
                                .flex_none()
                                .font_family(cx.look().code_font.clone())
                                .text_size(px(12.))
                                .text_color(color(p.fg_muted))
                                .child(short.to_string()),
                        )
                        .child(div().flex_1().min_w_0().truncate().child(match &step.action {
                            RebaseAction::Reword(new) => new.clone(),
                            _ => step.subject.clone(),
                        }))
                        .child(
                            hstack(2.)
                                .child(act_btn(
                                    "rb-p",
                                    "Pick",
                                    matches!(step.action, RebaseAction::Pick),
                                    RebaseAction::Pick,
                                ))
                                .child(act_btn(
                                    "rb-r",
                                    "Reword",
                                    matches!(step.action, RebaseAction::Reword(_)),
                                    RebaseAction::Reword(String::new()),
                                ))
                                .child(act_btn(
                                    "rb-s",
                                    "Squash",
                                    matches!(step.action, RebaseAction::Squash),
                                    RebaseAction::Squash,
                                ))
                                .child(act_btn(
                                    "rb-f",
                                    "Fixup",
                                    matches!(step.action, RebaseAction::Fixup),
                                    RebaseAction::Fixup,
                                ))
                                .child(act_btn(
                                    "rb-d",
                                    "Drop",
                                    matches!(step.action, RebaseAction::Drop),
                                    RebaseAction::Drop,
                                ))
                                .child(icon_button(("rb-up", i), Octicon::ArrowUp, "Move up", p).on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        if let Some(ed) = &mut this.rebase {
                                            ed.selected = i;
                                        }
                                        this.rebase_move(-1, cx);
                                    },
                                )))
                                .child(icon_button(("rb-dn", i), Octicon::ArrowDown, "Move down", p).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        if let Some(ed) = &mut this.rebase {
                                            ed.selected = i;
                                        }
                                        this.rebase_move(1, cx);
                                    }),
                                )),
                        ),
                )
                .when(is_rewording, |d| d.child(div().pl(px(62.)).child(Input::new(&ed.reword_input))))
        });

        Some(
            vstack(0.)
                .size_full()
                .bg(color(p.bg_default))
                .child(
                    hstack(8.)
                        .px(px(16.))
                        .py(px(10.))
                        .bg(color(p.bg_muted))
                        .border_b_1()
                        .border_color(color(p.border_default))
                        .child(octicon(Octicon::GitBranch, p.fg_accent))
                        .child(strong(format!("Interactive rebase onto {short_onto}")))
                        .child(div().flex_1().text_size(px(12.)).text_color(color(p.fg_muted)).child(
                            if cfg!(target_os = "macos") {
                                "Keys: p pick · r reword · s squash · f fixup · d drop · ⌥↑/⌥↓ reorder"
                            } else {
                                "Keys: p pick · r reword · s squash · f fixup · d drop · Alt+↑/↓ reorder"
                            },
                        ))
                        .child(Button::new("rb-cancel").small().label("Cancel").disabled(busy).on_click(cx.listener(
                            |this, _, window, cx| {
                                this.rebase = None;
                                this.focus.clone().focus(window, cx);
                                cx.notify();
                            },
                        )))
                        .child(
                            Button::new("rb-start")
                                .small()
                                .primary()
                                .label("Start rebase")
                                .loading(self.busy == Some(BusyOp::Rebase))
                                .disabled(busy)
                                .on_click(cx.listener(|this, _, _, cx| this.start_interactive_rebase(cx))),
                        ),
                )
                .child(
                    div()
                        .id("rebase-steps-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(vstack(0.).children(rows)),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn steps_move_and_stop_at_the_ends() {
        let step =
            |s: &str| RebaseStep { action: RebaseAction::Pick, oid: s.into(), subject: s.into(), body: String::new() };
        let mut steps = [step("a"), step("b"), step("c")];
        assert_eq!(move_step(&mut steps, 0, 1), 1);
        assert_eq!(steps.each_ref().map(|s| s.oid.as_str()), ["b", "a", "c"]);
        assert_eq!(move_step(&mut steps, 0, -1), 0);
        assert_eq!(move_step(&mut steps, 2, 1), 2);
        assert_eq!(steps.each_ref().map(|s| s.oid.as_str()), ["b", "a", "c"]);
        assert_eq!(move_step(&mut [], 0, 1), 0);
    }
}
