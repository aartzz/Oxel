//! A push that GitHub stopped. Because of a secret: which one, where, and letting it through. Because of
//! the rules of a branch: which ones.

use git::{BlockedSecret, RefusedPush};
use gpui_kit::{prelude::*, *};
use sync::security::LET_THROUGH;
use ui::{ActiveLook, Button, ButtonVariants, Disableable, Octicon, WindowExt, color, octicon};

use super::LocalPage;
use crate::{
    bits::{hstack, strong, vstack},
    branch_rules::{self, Why},
    hub,
    repos::{small_note, trouble},
};

pub(super) fn summary(count: usize) -> String {
    let what = if count == 1 { "a secret" } else { "secrets" };
    format!("GitHub stopped this push because it found {what} in it. Nothing was pushed.")
}

pub(super) fn refused_summary(refused: &RefusedPush) -> String {
    format!("GitHub refused this push because of the rules of {}. Nothing was pushed.", refused.branch)
}

impl LocalPage {
    pub(super) fn refused_push(&self, cx: &mut Context<Self>) -> Option<Div> {
        let refused = self.error.as_ref()?.refused.clone()?;
        let p = cx.palette();
        let reasons = refused.reasons.iter().map(|why| {
            let why = div().flex_1().min_w_0().child(why.clone());
            hstack(8.).items_start().child(octicon(Octicon::Shield, p.fg_muted).flex_none().mt(px(2.))).child(why)
        });
        let reasons: Vec<_> = reasons.collect();
        let why = self.github_repo().map(|repo| {
            Button::new("why-refused").small().label("Why can't I push?").on_click(cx.listener(
                move |_, _, window, cx| {
                    let account = hub(cx).read(cx).main_account().map_or(0, |a| a.id);
                    branch_rules::open(account, &repo, &refused.branch, Why::Push(refused.reasons.clone()), window, cx);
                },
            ))
        });
        let advice = "Your commits are still here. A new branch can usually be pushed, for a pull request.";
        let foot = hstack(12.).child(div().flex_1().min_w_0().child(small_note(advice, cx))).children(why);
        Some(vstack(8.).p(px(12.)).rounded(px(6.)).bg(color(p.bg_default)).children(reasons).child(foot))
    }

    pub(super) fn blocked_secrets(&self, cx: &mut Context<Self>) -> Option<Div> {
        let secrets = &self.error.as_ref()?.secrets;
        if secrets.is_empty() {
            return None;
        }
        let p = cx.palette();
        let rows = secrets.iter().enumerate().map(|(i, secret)| {
            let places =
                secret.places.iter().map(|(commit, path)| small_note(format!("{path} in commit {commit}"), cx));
            let button = secret.unblock.is_some().then(|| {
                Button::new(("let-through", i))
                    .small()
                    .label("Let it through…")
                    .on_click(cx.listener(move |this, _, window, cx| this.ask_let_through(i, window, cx)))
            });
            hstack(12.)
                .items_start()
                .child(octicon(Octicon::Key, p.fg_muted).flex_none().mt(px(2.)))
                .child(vstack(2.).flex_1().min_w_0().child(strong(secret.kind.clone())).children(places))
                .children(button)
        });
        let advice = "Take the secret out of the commits and push again. If it was ever shared, make a new one.";
        Some(
            vstack(12.)
                .p(px(12.))
                .rounded(px(6.))
                .bg(color(p.bg_default))
                .children(rows.collect::<Vec<_>>())
                .child(small_note(advice, cx)),
        )
    }

    /// Asks for one of GitHub's reasons. Only the button sends it.
    fn ask_let_through(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(secret) = self.error.as_ref().and_then(|e| e.secrets.get(index)).cloned() else { return };
        let page = cx.weak_entity();
        let chosen = cx.new(|_| None::<usize>);
        // What went wrong, and whether GitHub is being asked.
        let state = cx.new(|_| (None::<String>, false));
        window.open_dialog(cx, move |dialog, _, cx| {
            let p = cx.palette();
            let at = *chosen.read(cx);
            let (error, busy) = state.read(cx).clone();
            let reasons = LET_THROUGH.iter().enumerate().map(|(i, &(_, words, about))| {
                let on = at == Some(i);
                let chosen = chosen.clone();
                let dot = div()
                    .flex_none()
                    .mt(px(2.))
                    .size(px(16.))
                    .rounded_full()
                    .border_1()
                    .border_color(color(if on { p.border_accent_emphasis } else { p.border_default }))
                    .when(on, |d| d.border_4());
                hstack(8.)
                    .id(("reason", i))
                    .role(Role::RadioButton)
                    .aria_label(words)
                    .items_start()
                    .p(px(8.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                    .on_click(move |_, window, cx| {
                        chosen.update(cx, |chosen, _| *chosen = Some(i));
                        window.refresh();
                    })
                    .child(dot)
                    .child(vstack(2.).flex_1().min_w_0().child(words).child(small_note(about, cx)))
            });
            let reasons: Vec<_> = reasons.collect();
            let send = {
                let (page, state, secret) = (page.clone(), state.clone(), secret.clone());
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    let Some((reason, ..)) = at.and_then(|i| LET_THROUGH.get(i)) else { return };
                    let _ =
                        page.update(cx, |this, cx| this.let_through(secret.clone(), reason, state.clone(), window, cx));
                }
            };
            let buttons = hstack(8.)
                .justify_end()
                .child(Button::new("stay").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
                .child(
                    Button::new("let-secret-through")
                        .danger()
                        .label("Let it through")
                        .loading(busy)
                        .disabled(at.is_none() || busy)
                        .on_click(send),
                );
            let warning = format!(
                "Everyone who can read the repository will be able to read this secret ({}), also in the history.",
                secret.kind
            );
            let inner = vstack(16.)
                .py(px(8.))
                .child(warning)
                .child(vstack(2.).children(reasons))
                .children(error.map(|why| trouble(why, cx)))
                .child(buttons);
            dialog.title("Let a secret through").w(px(520.)).child(inner)
        });
    }

    fn let_through(
        &mut self,
        secret: BlockedSecret,
        reason: &str,
        state: Entity<(Option<String>, bool)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((repo, id)) = secret.unblock.clone() else { return };
        let answer = {
            let hub = hub(cx).read(cx);
            let account = hub.main_account().map_or(0, |a| a.id);
            hub.engine.let_secret_through(account, &repo, &id, reason)
        };
        state.update(cx, |state, _| *state = (None, true));
        window.refresh();
        cx.spawn_in(window, async move |this, cx| {
            let result = answer.recv().await.unwrap_or_else(|_| Err("Sign in to GitHub first.".into()));
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(()) => {
                        window.close_dialog(cx);
                        this.passed(&secret, cx);
                    }
                    Err(why) => state.update(cx, |state, _| *state = (Some(crate::refused::why(&why)), false)),
                }
                window.refresh();
            });
        })
        .detach();
    }

    /// GitHub lets the secret through for three hours. With the last one, the push goes out again.
    fn passed(&mut self, secret: &BlockedSecret, cx: &mut Context<Self>) {
        let Some(error) = &mut self.error else { return };
        error.secrets.retain(|other| other.unblock != secret.unblock);
        if error.secrets.is_empty() {
            self.error = None;
            self.do_push(false, cx);
        } else {
            error.summary = summary(error.secrets.len());
        }
        cx.notify();
    }
}
