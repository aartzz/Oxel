//! Signing commits: what holds for this clone, and setting it up with an SSH key.

use super::{BusyOp, LocalPage, util::display_path};
use crate::{
    bits::{hstack, strong, tag, vstack},
    leave::{Gap, outside},
};
use git::{PublicKey, Repo, SignScope, SignState, SignWith, Signature, Signing, SigningPlan};
use gpui_kit::{prelude::*, *};
use std::{path::PathBuf, sync::Arc};
use ui::{
    ActiveLook, Button, ButtonVariants, Checkbox, Disableable, Input, InputState, Octicon, Palette, WindowExt, color,
    octicon,
};

const NEW_KEY: &str = "id_ed25519_signing";

fn words(s: &Signing) -> String {
    if !s.on {
        return "Commits aren’t signed.".into();
    }
    let key = match (&s.public, &s.key) {
        (Some(key), _) if key.comment.is_empty() => format!("the key {}", key.fingerprint),
        (Some(key), _) => format!("the key {} ({})", key.fingerprint, key.comment),
        (None, Some(key)) if s.with == SignWith::Ssh => format!("the key {key}, whose public half can’t be read"),
        (None, Some(key)) => format!("the key {key}"),
        (None, None) if s.with == SignWith::Ssh => {
            return "Commits should be signed with SSH, but no key is set.".into();
        }
        (None, None) => "the key for your email".into(),
    };
    let place = if s.only_here { "Set for this clone." } else { "Set for all clones." };
    format!("Every commit is signed with {}, {key}. {place}", s.with.name())
}

/// Label, color, border and what it means.
fn state_words(s: &Signature, p: &Palette) -> (&'static str, u32, u32, &'static str) {
    let good = (p.fg_success, p.border_success_muted);
    let odd = (p.fg_attention, p.border_attention_muted);
    let bad = (p.fg_danger, p.border_danger_muted);
    let (label, (fg, border), means) = match s.state {
        SignState::Verified => ("Verified", good, ui::mac!("Signed with a key that this Mac trusts.")),
        SignState::UnknownKey => {
            ("Signed", odd, ui::mac!("The signature fits, but this Mac doesn’t know whose key it is."))
        }
        SignState::Expired => ("Expired", odd, "Signed with a key that has expired."),
        SignState::Revoked => ("Revoked", bad, "Signed with a key that was withdrawn."),
        SignState::Bad => ("Bad signature", bad, "The commit isn’t what was signed."),
        SignState::CantCheck => ("Signed", odd, "It can’t be checked here, because the public key or GPG is missing."),
    };
    (label, fg, border, means)
}

pub(super) fn signature_tag(s: &Signature, cx: &App) -> Stateful<Div> {
    let (label, fg, border, means) = state_words(s, cx.palette());
    let mut more = format!("{means} {}", s.with.name());
    for part in [&s.signer, &s.key] {
        if !part.is_empty() {
            more += &format!(" · {part}");
        }
    }
    tag(label, fg, border).id("signature").tooltip(move |window, cx| ui::Tooltip::new(more.clone()).build(window, cx))
}

impl LocalPage {
    pub(super) fn signing_rows(&self, signing: &Signing, busy: bool, cx: &Context<Self>) -> Div {
        let on = signing.on;
        vstack(8.).child(strong("Signing")).child(words(signing)).child(
            hstack(8.)
                .flex_wrap()
                .child(
                    Button::new("setup-signing")
                        .small()
                        .label("Set up signing with an SSH key…")
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, window, cx| this.ask_signing(window, cx))),
                )
                .when(on || signing.key.is_some(), |d| {
                    let label = if on { "Don’t sign in this clone" } else { "Sign in this clone" };
                    d.child(Button::new("sign-here").small().label(label).disabled(busy).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.run_mutation(BusyOp::Here, false, move |repo| repo.sign_here(Some(!on)), cx);
                        },
                    )))
                })
                .when(signing.only_here, |d| {
                    d.child(Button::new("sign-usual").small().label("Same as all clones").disabled(busy).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.run_mutation(BusyOp::Here, false, |repo| repo.sign_here(None), cx);
                        }),
                    ))
                }),
        )
    }

    fn ask_signing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else { return };
        self.look_first(
            BusyOp::Here,
            |repo| {
                Ok((std::env::home_dir().map(|home| git::ssh_keys(&home)).unwrap_or_default(), repo.commit_as().ok()))
            },
            move |(keys, who), window, cx| {
                let page = cx.weak_entity();
                let comment = who.map(|who| who.person.email).unwrap_or_default();
                let form = cx.new(|cx| Setup {
                    page,
                    repo,
                    keys,
                    comment,
                    name: cx
                        .new(|cx| InputState::new(window, cx).placeholder("Name of the file").default_value(NEW_KEY)),
                    chosen: None,
                    scope: SignScope::ThisClone,
                    plan: None,
                    replace: false,
                    busy: false,
                    problem: None,
                    done: false,
                    seq: 0,
                });
                window.open_dialog(cx, move |dialog, _, _| {
                    dialog.title("Sign commits with an SSH key").w(px(600.)).child(form.clone())
                });
            },
            window,
            cx,
        );
    }

    /// Checks the signatures of the commits that are shown, a few at a time.
    pub(super) fn read_signatures(&mut self, cx: &mut Context<Self>) {
        const AT_ONCE: usize = 50;
        let h = &mut self.history;
        if h.checking {
            return;
        }
        let Some(repo) = self.repo.clone() else { return };
        let oids: Vec<String> =
            h.commits.iter().map(|c| &c.oid).filter(|oid| !h.checked.contains(*oid)).take(AT_ONCE).cloned().collect();
        if oids.is_empty() {
            return;
        }
        h.checking = true;
        let asked = oids.clone();
        let work = cx.background_spawn(async move { repo.signatures(&oids) });
        cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                this.history.checking = false;
                // Also after a failure, or it would try forever.
                this.history.checked.extend(asked);
                this.history.signatures.extend(found.unwrap_or_default());
                this.read_signatures(cx);
                cx.notify();
            });
        })
        .detach();
    }
}

struct Setup {
    page: WeakEntity<LocalPage>,
    repo: Arc<Repo>,
    keys: Vec<PublicKey>,
    comment: String,
    name: Entity<InputState>,
    chosen: Option<PathBuf>,
    scope: SignScope,
    /// What would be written, as it was read last.
    plan: Option<SigningPlan>,
    replace: bool,
    busy: bool,
    problem: Option<String>,
    done: bool,
    seq: usize,
}

impl Setup {
    /// Runs `work` in the background, then `then` with what it found. Problems are shown.
    fn run<T: Send + 'static>(
        &mut self,
        work: impl FnOnce(&Repo) -> git::Result<T> + Send + 'static,
        then: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.busy = true;
        self.problem = None;
        self.seq += 1;
        let seq = self.seq;
        let repo = self.repo.clone();
        let work = cx.background_spawn(async move { work(&repo) });
        cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.seq != seq {
                    return;
                }
                this.busy = false;
                match found {
                    Ok(found) => then(this, found, cx),
                    Err(e) => {
                        let (summary, _) = super::util::describe_git_error(&e);
                        this.problem = Some(match e {
                            git::GitError::Signing { why, .. } => why,
                            _ => summary,
                        });
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        self.plan = None;
        self.replace = false;
        let (Some(path), scope) = (self.chosen.clone(), self.scope) else { return };
        self.run(move |repo| repo.plan_signing(&path, scope), |this, plan, _| this.plan = Some(plan), cx);
    }

    fn make(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_string();
        let comment = self.comment.clone();
        self.run(
            move |_| {
                let home = std::env::home_dir().ok_or_else(|| git::GitError::NotFound("your home folder".into()))?;
                git::new_ssh_key(&home, &name, &comment)
            },
            |this, key, cx| {
                this.chosen = key.path.clone();
                this.keys.push(key);
                this.look(cx);
            },
            cx,
        );
    }

    fn apply(&mut self, cx: &mut Context<Self>) {
        let (Some(plan), Some(path)) = (self.plan.clone(), self.chosen.clone()) else { return };
        let replace = self.replace;
        self.run(
            move |repo| {
                // First, or every commit would fail from then on.
                git::try_ssh_key(&path)?;
                repo.apply_signing(&plan, replace)
            },
            |this, (), cx| {
                this.done = true;
                let _ = this.page.update(cx, |page, cx| {
                    page.here.reload();
                    page.history.checked.clear();
                    page.refresh(cx);
                    cx.notify();
                });
            },
            cx,
        );
    }

    fn render_keys(&self, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let muted = |text: String| div().text_size(px(12.)).text_color(color(p.fg_muted)).child(text);
        let mut rows = vstack(4.).id("ssh-keys").max_h(px(180.)).overflow_y_scroll();
        for (i, key) in self.keys.iter().enumerate() {
            let Some(path) = key.path.clone() else { continue };
            let on = self.chosen.as_ref() == Some(&path);
            let name = display_path(&path);
            rows = rows.child(
                hstack(8.)
                    .id(("ssh-key", i))
                    .role(Role::RadioButton)
                    .aria_label(name.clone())
                    .aria_selected(on)
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(color(if on { p.border_accent_emphasis } else { p.border_default }))
                    .cursor_pointer()
                    .when(on, |d| d.bg(color(p.bg_accent_muted)))
                    .when(!self.busy, |d| {
                        d.on_click(cx.listener(move |this, _, _, cx| {
                            this.chosen = Some(path.clone());
                            this.look(cx);
                        }))
                    })
                    .child(octicon(Octicon::Key, p.fg_muted))
                    .child(
                        vstack(0.)
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().child(name))
                            .child(muted(format!("{} {}", key.fingerprint, key.comment)).truncate()),
                    ),
            );
        }
        vstack(8.)
            .child(strong("1. Choose a key"))
            .when(self.keys.is_empty(), |d| d.child(muted("There is no SSH key in ~/.ssh yet.".into())))
            .child(rows)
            .child(
                hstack(8.)
                    .child(div().flex_1().min_w_0().child(Input::new(&self.name).aria_label("Name of the new key")))
                    .child(
                        Button::new("new-key")
                            .label("Make a new key")
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.make(cx))),
                    ),
            )
            .child(muted("A new key goes in ~/.ssh and has no passphrase. ssh-keygen -p gives it one later.".into()))
    }

    fn render_plan(&self, plan: &SigningPlan, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let file = match plan.scope {
            SignScope::ThisClone => "These settings go in this clone’s own git settings:",
            SignScope::AllClones => ui::mac!("These settings go in your git settings for all clones on this Mac:"),
        };
        let mut lines = vstack(2.)
            .p(px(10.))
            .rounded(px(6.))
            .bg(color(p.bg_muted))
            .font_family(cx.look().code_font.clone())
            .text_size(px(12.));
        for change in &plan.changes {
            lines = lines.child(format!("{} = {}", change.key, change.new)).children(
                change
                    .now
                    .as_ref()
                    .filter(|now| **now != change.new)
                    .map(|now| div().text_color(color(p.fg_attention)).child(format!("  replaces {now}"))),
            );
        }
        vstack(8.).child(file).child(lines).when(plan.replaced().next().is_some(), |d| {
            d.child(
                Checkbox::new("replace-settings")
                    .label("Replace the settings that are there")
                    .checked(self.replace)
                    .disabled(self.busy)
                    .on_change(cx.listener(|this, on: &bool, _, cx| {
                        this.replace = *on;
                        cx.notify();
                    })),
            )
        })
    }

    fn render_done(&self, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let line = self.keys.iter().find(|k| k.path == self.chosen).map(|k| k.line.clone()).unwrap_or_default();
        let copy = line.clone();
        vstack(12.)
            .child(
                hstack(8.)
                    .child(octicon(Octicon::CheckCircle, p.fg_success))
                    .child("New commits are signed with this key. A test with it worked."),
            )
            .child(strong("3. Add the key to GitHub"))
            .child(
                "GitHub shows “Verified” once it knows the key. Oxel’s sign-in isn’t allowed to add keys, so paste \
                 this public key there, and choose “Signing Key” as its type.",
            )
            .child(
                div()
                    .p(px(10.))
                    .rounded(px(6.))
                    .bg(color(p.bg_muted))
                    .font_family(cx.look().code_font.clone())
                    .text_size(px(12.))
                    .child(line),
            )
            .child(
                hstack(8.)
                    .justify_end()
                    .child(Button::new("copy-key").label("Copy the public key").on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                    }))
                    .child(outside(
                        "github-keys",
                        "Open GitHub’s page for keys",
                        Gap::EditProfile,
                        "https://github.com/settings/ssh/new",
                    ))
                    .child(
                        Button::new("signing-done")
                            .primary()
                            .label("Done")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
    }
}

impl Render for Setup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.done {
            return self.render_done(cx);
        }
        let p = cx.palette();
        let mut places = hstack(8.);
        for (label, scope) in [("Only this clone", SignScope::ThisClone), ("All clones", SignScope::AllClones)] {
            places = places.child(
                Button::new(label)
                    .small()
                    .label(label)
                    .when(self.scope == scope, |b| b.primary())
                    .disabled(self.busy)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.scope = scope;
                        this.look(cx);
                        cx.notify();
                    })),
            );
        }
        let ready = self.plan.as_ref().is_some_and(|plan| self.replace || plan.replaced().next().is_none());
        vstack(14.)
            .child(self.render_keys(cx))
            .child(vstack(8.).child(strong("2. Tell git")).child(places))
            .children(self.plan.as_ref().map(|plan| self.render_plan(plan, cx)))
            .children(self.problem.clone().map(|why| div().text_color(color(p.fg_danger)).child(why)))
            .child(
                hstack(8.)
                    .justify_end()
                    .child(Button::new("cancel").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
                    .child(
                        Button::new("apply-signing")
                            .primary()
                            .label("Sign with this key")
                            .loading(self.busy)
                            .disabled(self.busy || !ready)
                            .on_click(cx.listener(|this, _, _, cx| this.apply(cx))),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::words;
    use git::{PublicKey, SignWith, Signing};

    #[test]
    fn it_says_what_signs() {
        let mut s = Signing { on: false, with: SignWith::Gpg, key: None, public: None, only_here: false };
        assert_eq!(words(&s), "Commits aren’t signed.");
        s.on = true;
        assert_eq!(words(&s), "Every commit is signed with GPG, the key for your email. Set for all clones.");
        s.with = SignWith::Ssh;
        assert!(words(&s).contains("no key is set"));
        s.key = Some("~/.ssh/a.pub".into());
        s.only_here = true;
        assert!(words(&s).contains("can’t be read"));
        s.public = Some(PublicKey {
            path: None,
            line: "ssh-ed25519 AAAA".into(),
            fingerprint: "SHA256:x".into(),
            comment: "ann".into(),
        });
        assert_eq!(words(&s), "Every commit is signed with SSH, the key SHA256:x (ann). Set for this clone.");
    }
}
