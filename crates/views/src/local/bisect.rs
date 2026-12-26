//! Finding the commit that broke something: start form, progress banner, and running a test command.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use git::{Bisect, BisectRun, Kind, Stop, Verdict};
use gpui_kit::{prelude::*, *};
use ui::{
    ActiveLook, Button, ButtonVariant, ButtonVariants, Disableable, Input, InputEvent, InputState, Octicon, WindowExt,
    color, octicon,
};

use super::{
    BusyOp, LocalPage, LocalTab,
    commit_form::{add_output, plain},
    util::{describe_git_error, next_question},
};
use crate::bits::{hstack, vstack};

const MAX_MAYBE: usize = 10;

pub(super) struct BisectState {
    pub(super) now: Option<Bisect>,
    pub(super) form: Option<StartForm>,
    command: Entity<InputState>,
    show_run: bool,
    running: Option<Running>,
    last_output: Option<(String, ScrollHandle)>,
}

pub(super) struct StartForm {
    bad: Entity<InputState>,
    good: Entity<InputState>,
    hint_error: Option<String>,
    before_seq: u64,
    _subs: Vec<Subscription>,
}

struct Running {
    stop: Stop,
    said: String,
    scroll: ScrollHandle,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.stop();
    }
}

impl BisectState {
    pub(super) fn new(window: &mut Window, cx: &mut Context<LocalPage>) -> Self {
        let command =
            cx.new(|cx| InputState::new(window, cx).placeholder("Exit code 0 is good, 125 skips, others are bad"));
        cx.subscribe(&command, |this, _, event: &InputEvent, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => this.run_bisect_command(cx),
            _ => {}
        })
        .detach();
        Self { now: None, form: None, command, show_run: false, running: None, last_output: None }
    }

    pub(super) fn sync(&mut self, next: Option<Bisect>) {
        if next.is_some() {
            self.form = None;
        } else {
            self.show_run = false;
            if self.running.is_none() {
                self.last_output = None;
            }
        }
        self.now = next;
    }
}

fn short_oid(oid: &str) -> &str {
    &oid[..oid.len().min(7)]
}

pub(super) fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

pub(super) fn left_text(left: Option<(usize, usize)>) -> String {
    match left {
        None => "Mark one commit that works and one that doesn't.".into(),
        Some((n, 1)) => format!("{n} left, about 1 more answer"),
        Some((n, steps)) => format!("{n} left, about {steps} more answers"),
    }
}

pub(super) fn maybe_heading(count: usize) -> String {
    format!("It is one of these {count}, the others were skipped.")
}

pub(super) fn maybe_slice(maybe: &[(String, String)]) -> (&[(String, String)], usize) {
    let shown = maybe.len().min(MAX_MAYBE);
    (&maybe[..shown], maybe.len() - shown)
}

impl LocalPage {
    pub(super) fn open_bisect_form(
        &mut self,
        bad: Option<String>,
        good: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.operation.is_some() {
            return;
        }
        self.set_tab(LocalTab::History, window, cx);
        self.history.compare = None;
        self.history.apply_patch = None;
        self.history.find = None;
        self.history.file = None;

        let default_bad = bad.unwrap_or_else(|| {
            self.status
                .as_ref()
                .and_then(|s| s.head.branch.clone().or_else(|| s.head.oid.as_deref().map(|o| short_oid(o).to_owned())))
                .unwrap_or_default()
        });
        let default_good = good.unwrap_or_default();

        let bad_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Commit, branch or tag").default_value(default_bad));
        let good_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Commit, branch or tag").default_value(default_good.clone())
        });
        if default_good.is_empty() {
            good_input.update(cx, |i, cx| i.focus(window, cx));
        } else {
            bad_input.update(cx, |i, cx| i.focus(window, cx));
        }
        let subs = [&bad_input, &good_input]
            .into_iter()
            .map(|input| {
                cx.subscribe(input, |this, input, event: &InputEvent, cx| match event {
                    InputEvent::Change => {
                        if let Some(form) = &mut this.bisect.form {
                            form.hint_error = None;
                            // What is typed counts more than an answer that is still to come.
                            if input == form.good {
                                form.before_seq = next_question();
                            }
                        }
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => this.submit_bisect_start(cx),
                    _ => {}
                })
            })
            .collect();

        self.bisect.form =
            Some(StartForm { bad: bad_input, good: good_input, hint_error: None, before_seq: 0, _subs: subs });
        cx.notify();
    }

    pub(super) fn close_bisect_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.bisect.form.take().is_some() {
            self.focus.clone().focus(window, cx);
            cx.notify();
        }
    }

    fn fill_good_before(&mut self, days: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else { return };
        let Some(form) = &mut self.bisect.form else { return };
        form.before_seq = next_question();
        form.hint_error = None;
        let seq = form.before_seq;
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        let target = now - days * 86_400;
        cx.notify();

        let work = cx.background_spawn(async move { repo.commit_before(target) });
        cx.spawn_in(window, async move |this, cx| {
            let res = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(form) = &mut this.bisect.form else { return };
                if form.before_seq != seq {
                    return;
                }
                match res {
                    Ok(Some(oid)) => {
                        form.hint_error = None;
                        let short = short_oid(&oid).to_owned();
                        form.good.update(cx, |i, cx| i.set_value(short, window, cx));
                    }
                    Ok(None) => form.hint_error = Some("This branch has nothing that old.".into()),
                    Err(err) => form.hint_error = Some(describe_git_error(&err).0),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn submit_bisect_start(&mut self, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let Some(form) = &self.bisect.form else { return };
        let bad = form.bad.read(cx).value().trim().to_owned();
        let good = form.good.read(cx).value().trim().to_owned();
        if bad.is_empty() || good.is_empty() {
            return;
        }
        self.run_mutation(BusyOp::Bisect, false, move |repo| repo.bisect_start(&bad, &good), cx);
    }

    fn bisect_mark(&mut self, verdict: Verdict, seen: String, cx: &mut Context<Self>) {
        self.bisect.last_output = None;
        self.run_mutation(BusyOp::Bisect, false, move |repo| repo.bisect_mark(verdict, &seen), cx);
    }

    fn bisect_end(&mut self, cx: &mut Context<Self>) {
        self.bisect.last_output = None;
        self.run_mutation(BusyOp::Bisect, false, |repo| repo.bisect_end(), cx);
    }

    fn confirm_bisect_give_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        let what = match self.bisect.now.as_ref().is_some_and(|now| now.elsewhere) {
            true => "The answers are lost. Your files stay as they are.",
            false => "Your answers are lost. The branch comes back as it was before, with your changes.",
        };
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .title("Give up the bisect?")
                .description(what)
                .show_cancel(true)
                .ok_text("Give up")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.bisect_end(cx));
                    true
                })
        });
    }

    fn run_bisect_command(&mut self, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let command = self.bisect.command.read(cx).value().to_string();
        if command.trim().is_empty() {
            return;
        }
        let Some(repo) = self.repo.clone() else { return };
        let stop = Stop::default();
        self.busy = Some(BusyOp::Bisect);
        self.error = None;
        self.bisect.last_output = None;
        self.bisect.running = Some(Running { stop: stop.clone(), said: String::new(), scroll: ScrollHandle::new() });
        cx.notify();

        let (tx, rx) = async_channel::unbounded::<String>();
        let work = cx.background_spawn(async move {
            let mut hear = |text: &str| {
                let _ = tx.try_send(text.to_owned());
            };
            repo.bisect_run(&command, &stop, &mut hear)
        });
        cx.spawn(async move |this, cx| {
            while let Ok(mut text) = rx.recv().await {
                let mut stepped = text.starts_with('▸');
                while let Ok(more) = rx.try_recv() {
                    if more.starts_with('▸') {
                        stepped = true;
                    }
                    text.push_str(&more);
                }
                let heard = this.update(cx, |this, cx| {
                    if let Some(running) = &mut this.bisect.running {
                        add_output(&mut running.said, &text);
                        running.scroll.scroll_to_bottom();
                        if stepped {
                            this.refresh(cx);
                        }
                        cx.notify();
                    }
                });
                if heard.is_err() {
                    return;
                }
                cx.background_executor().timer(Duration::from_millis(50)).await;
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let res = work.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = None;
                if let Some(mut running) = this.bisect.running.take()
                    && !running.said.trim().is_empty()
                {
                    this.bisect.last_output = Some((std::mem::take(&mut running.said), running.scroll.clone()));
                }
                match res {
                    Ok(BisectRun::Over) | Ok(BisectRun::Stopped) => {}
                    Err(err) => this.set_git_error(err, cx),
                }
                this.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_bisect_form(&self, cx: &mut Context<Self>) -> Option<Div> {
        let form = self.bisect.form.as_ref()?;
        let p = cx.palette();
        let busy = self.busy.is_some();
        let can_start =
            !busy && !form.bad.read(cx).value().trim().is_empty() && !form.good.read(cx).value().trim().is_empty();
        let has_tracked_changes = self.status.as_ref().is_some_and(|s| {
            s.files.iter().any(|f| f.staged.is_some() || f.unstaged.is_some_and(|k| k != Kind::Untracked))
        });

        Some(
            vstack(8.)
                .w_full()
                .px(px(16.))
                .py(px(10.))
                .bg(color(p.bg_muted))
                .border_b_1()
                .border_color(color(p.border_default))
                .child(
                    hstack(8.)
                        .flex_wrap()
                        .child(
                            hstack(6.)
                                .child(
                                    div()
                                        .flex_none()
                                        .text_size(px(12.))
                                        .text_color(color(p.fg_muted))
                                        .child("Doesn't work"),
                                )
                                .child(div().w(px(170.)).child(Input::new(&form.bad))),
                        )
                        .child(
                            hstack(6.)
                                .child(
                                    div().flex_none().text_size(px(12.)).text_color(color(p.fg_muted)).child("Worked"),
                                )
                                .child(div().w(px(170.)).child(Input::new(&form.good))),
                        )
                        .children([(1, "Yesterday"), (7, "Last week"), (30, "Last month")].map(|(days, label)| {
                            Button::new(("bisect-before", days as usize)).small().label(label).disabled(busy).on_click(
                                cx.listener(move |this, _, window, cx| {
                                    this.fill_good_before(days, window, cx);
                                }),
                            )
                        }))
                        .child(
                            Button::new("bisect-start")
                                .small()
                                .primary()
                                .label("Start")
                                .loading(self.busy == Some(BusyOp::Bisect))
                                .disabled(!can_start)
                                .on_click(cx.listener(|this, _, _, cx| this.submit_bisect_start(cx))),
                        )
                        .child(Button::new("bisect-cancel").small().label("Cancel").on_click(cx.listener(
                            |this, _, window, cx| {
                                this.close_bisect_form(window, cx);
                            },
                        ))),
                )
                .children(
                    form.hint_error
                        .as_ref()
                        .map(|msg| div().text_size(px(12.)).text_color(color(p.fg_danger)).child(msg.clone())),
                )
                .when(has_tracked_changes, |d| {
                    d.child(
                        div()
                            .text_size(px(12.))
                            .text_color(color(p.fg_muted))
                            .child("Your changes are stashed and come back at the end."),
                    )
                }),
        )
    }

    pub(super) fn render_bisect_banner(&self, cx: &mut Context<Self>) -> Option<Div> {
        let now = self.bisect.now.as_ref()?;
        let p = cx.palette();
        let busy = self.busy.is_some();

        let banner = vstack(6.)
            .w_full()
            .px(px(16.))
            .py(px(8.))
            .bg(color(p.bg_attention_muted))
            .border_b_1()
            .border_color(color(p.border_attention_muted));

        let banner = if let Some((oid, subject)) = &now.found {
            let oid_show = oid.clone();
            let oid_copy = oid.clone();
            banner.child(
                hstack(8.)
                    .flex_wrap()
                    .child(octicon(Octicon::Alert, p.fg_attention))
                    .child(
                        hstack(6.)
                            .flex_1()
                            .min_w(px(200.))
                            .child(
                                div()
                                    .flex_none()
                                    .font_family(cx.look().code_font.clone())
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(short_oid(oid).to_owned()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(format!("{subject} broke it.")),
                            ),
                    )
                    .child(
                        hstack(6.)
                            .flex_wrap()
                            .child(Button::new("bisect-show-commit").small().label("Show commit").on_click(
                                cx.listener(move |this, _, window, cx| {
                                    this.show_commit(oid_show.clone(), window, cx);
                                }),
                            ))
                            .child(Button::new("bisect-copy-sha").small().label("Copy SHA").on_click(
                                move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(oid_copy.clone()));
                                },
                            ))
                            .child(
                                Button::new("bisect-finish")
                                    .small()
                                    .primary()
                                    .label("Finish")
                                    .loading(self.busy == Some(BusyOp::Bisect))
                                    .disabled(busy)
                                    .on_click(cx.listener(|this, _, _, cx| this.bisect_end(cx))),
                            ),
                    ),
            )
        } else if !now.maybe.is_empty() {
            let (shown, more) = maybe_slice(&now.maybe);
            banner
                .child(
                    hstack(8.)
                        .flex_wrap()
                        .child(octicon(Octicon::Alert, p.fg_attention))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(200.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(maybe_heading(now.maybe.len())),
                        )
                        .child(
                            Button::new("bisect-finish-maybe")
                                .small()
                                .primary()
                                .label("Finish")
                                .loading(self.busy == Some(BusyOp::Bisect))
                                .disabled(busy)
                                .on_click(cx.listener(|this, _, _, cx| this.bisect_end(cx))),
                        ),
                )
                .child(
                    vstack(2.)
                        .pl(px(24.))
                        .children(shown.iter().enumerate().map(|(i, (oid, subject))| {
                            let oid_click = oid.clone();
                            hstack(6.)
                                .id(("bisect-maybe", i))
                                .role(Role::Button)
                                .aria_label(format!("Show commit {} {subject}", short_oid(oid)))
                                .cursor_pointer()
                                .text_size(px(12.))
                                .hover(|s| s.text_color(color(p.fg_link)))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.show_commit(oid_click.clone(), window, cx);
                                }))
                                .child(
                                    div()
                                        .flex_none()
                                        .font_family(cx.look().code_font.clone())
                                        .text_color(color(p.fg_muted))
                                        .child(short_oid(oid).to_owned()),
                                )
                                .child(div().flex_1().min_w_0().truncate().child(subject.clone()))
                        }))
                        .when(more > 0, |d| {
                            d.child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(color(p.fg_muted))
                                    .child(format!("and {more} more")),
                            )
                        }),
                )
        } else if now.elsewhere {
            banner
                .child(
                    hstack(8.)
                        .flex_wrap()
                        .child(octicon(Octicon::Alert, p.fg_attention))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(200.))
                                .font_weight(FontWeight::MEDIUM)
                                .child("A bisect that goes on in the terminal"),
                        )
                        .child(
                            Button::new("bisect-give-up")
                                .small()
                                .danger()
                                .label("Abort…")
                                .disabled(busy)
                                .on_click(cx.listener(|this, _, window, cx| this.confirm_bisect_give_up(window, cx))),
                        ),
                )
                .child(div().pl(px(24.)).text_size(px(12.)).text_color(color(p.fg_muted)).child(format!(
                    "It was started without checking anything out, so the files here aren't those of {}. {}.",
                    short_oid(&now.at.0),
                    left_text(now.left).trim_end_matches('.')
                )))
        } else {
            let seen_good = now.at.0.clone();
            let seen_bad = now.at.0.clone();
            let seen_skip = now.at.0.clone();
            let good_label = capitalize(&now.good);
            let bad_label = capitalize(&now.bad);
            let run_ready = !busy && !self.bisect.command.read(cx).value().trim().is_empty();

            banner
                .child(
                    hstack(8.)
                        .flex_wrap()
                        .child(octicon(Octicon::Alert, p.fg_attention))
                        .child(div().font_weight(FontWeight::MEDIUM).child("Finding the commit that broke it"))
                        .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(left_text(now.left))),
                )
                .child(
                    hstack(8.)
                        .flex_wrap()
                        .pl(px(24.))
                        .child(
                            hstack(6.)
                                .flex_1()
                                .min_w(px(220.))
                                .child(
                                    div()
                                        .flex_none()
                                        .font_family(cx.look().code_font.clone())
                                        .text_size(px(12.))
                                        .text_color(color(p.fg_muted))
                                        .child(short_oid(&now.at.0).to_owned()),
                                )
                                .child(div().flex_1().min_w_0().truncate().child(now.at.1.clone()))
                                .child(
                                    div()
                                        .flex_none()
                                        .text_size(px(12.))
                                        .text_color(color(p.fg_muted))
                                        .child("Does this one work?"),
                                ),
                        )
                        .child(
                            hstack(6.)
                                .flex_wrap()
                                .child(Button::new("bisect-good").small().label(good_label).disabled(busy).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        this.bisect_mark(Verdict::Good, seen_good.clone(), cx);
                                    }),
                                ))
                                .child(Button::new("bisect-bad").small().label(bad_label).disabled(busy).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        this.bisect_mark(Verdict::Bad, seen_bad.clone(), cx);
                                    }),
                                ))
                                .child(Button::new("bisect-skip").small().label("Skip").disabled(busy).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        this.bisect_mark(Verdict::Skip, seen_skip.clone(), cx);
                                    }),
                                ))
                                .child(
                                    Button::new("bisect-toggle-run")
                                        .small()
                                        .label("Run a command…")
                                        .disabled(busy)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.bisect.show_run = !this.bisect.show_run;
                                            if this.bisect.show_run {
                                                this.bisect.command.update(cx, |i, cx| i.focus(window, cx));
                                            }
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new("bisect-give-up")
                                        .small()
                                        .danger()
                                        .label("Give up…")
                                        .disabled(busy)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.confirm_bisect_give_up(window, cx);
                                        })),
                                ),
                        ),
                )
                .when(self.bisect.show_run && self.bisect.running.is_none(), |d| {
                    d.child(
                        hstack(8.)
                            .flex_wrap()
                            .pl(px(24.))
                            .child(div().flex_1().min_w(px(240.)).child(Input::new(&self.bisect.command)))
                            .child(
                                Button::new("bisect-run-go")
                                    .small()
                                    .primary()
                                    .label("Run")
                                    .disabled(!run_ready)
                                    .on_click(cx.listener(|this, _, _, cx| this.run_bisect_command(cx))),
                            ),
                    )
                })
        };

        let output_box = |said: &str, scroll: &ScrollHandle| {
            let text = plain(said);
            (!text.trim().is_empty()).then(|| {
                div()
                    .id("bisect-output")
                    .max_h(px(160.))
                    .overflow_y_scroll()
                    .track_scroll(scroll)
                    .p(px(8.))
                    .rounded(px(6.))
                    .bg(color(p.bg_inset))
                    .font_family(cx.look().code_font.clone())
                    .text_size(px(11.))
                    .child(text.trim_end().to_owned())
            })
        };

        let banner = if let Some(running) = &self.bisect.running {
            let asked = running.stop.is_asked();
            banner.child(
                vstack(6.).pl(px(24.)).children(output_box(&running.said, &running.scroll)).child(
                    hstack(8.)
                        .child(div().flex_1().text_size(px(12.)).text_color(color(p.fg_muted)).child(if asked {
                            "Stopping…"
                        } else {
                            "Running command…"
                        }))
                        .child(Button::new("bisect-stop").small().label("Stop").disabled(asked).on_click(cx.listener(
                            |this, _, _, cx| {
                                if let Some(running) = &this.bisect.running {
                                    running.stop.stop();
                                    cx.notify();
                                }
                            },
                        ))),
                ),
            )
        } else if let Some((said, scroll)) = &self.bisect.last_output {
            banner.children(output_box(said, scroll).map(|box_el| div().pl(px(24.)).child(box_el)))
        } else {
            banner
        };

        Some(banner.when(now.stashed, |d| {
            d.child(
                div()
                    .pl(px(24.))
                    .text_size(px(12.))
                    .text_color(color(p.fg_muted))
                    .child("Your changes come back at the end."),
            )
        }))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::{capitalize, left_text, maybe_heading, maybe_slice};

    #[test]
    fn capitalizes_verdict_words() {
        assert_eq!(capitalize("good"), "Good");
        assert_eq!(capitalize("bad"), "Bad");
        assert_eq!(capitalize("old"), "Old");
        assert_eq!(capitalize("new"), "New");
        assert_eq!(capitalize(""), "");
    }

    #[test]
    fn left_texts_cover_none_singular_and_plural() {
        assert_eq!(left_text(None), "Mark one commit that works and one that doesn't.");
        assert_eq!(left_text(Some((1, 1))), "1 left, about 1 more answer");
        assert_eq!(left_text(Some((2, 1))), "2 left, about 1 more answer");
        assert_eq!(left_text(Some((99, 6))), "99 left, about 6 more answers");
    }

    #[test]
    fn maybe_list_caps_at_ten_with_overflow_count() {
        assert_eq!(maybe_heading(4), "It is one of these 4, the others were skipped.");
        let few: Vec<_> = (0..4).map(|i| (format!("{i:07}"), format!("msg {i}"))).collect();
        let (shown, more) = maybe_slice(&few);
        assert_eq!((shown.len(), more), (4, 0));

        let many: Vec<_> = (0..13).map(|i| (format!("{i:07}"), format!("msg {i}"))).collect();
        let (shown, more) = maybe_slice(&many);
        assert_eq!((shown.len(), more), (10, 3));
    }
}
