//! A person's own secrets for codespaces. A value goes in and never comes back out.

use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{
    Priority,
    automation::{Hidden, name_trouble},
    codespace_secrets::{self as wants, UserSecret},
};
use ui::{
    ActiveLook, Button, ButtonVariants, Disableable, Input, InputEvent, InputState, Textarea, TextareaState, WindowExt,
    color, time,
};

use super::work::close;
use crate::{
    bits::{hstack, strong, subheading, vstack},
    hub, refused,
    repos::{field_label, small_note, trouble},
};

pub(super) struct Secrets {
    account: u64,
    list: Option<Vec<UserSecret>>,
}

impl Secrets {
    pub fn new(account: u64, cx: &mut Context<Self>) -> Self {
        let key = wants::list().key();
        cx.subscribe(&hub(cx).clone(), move |this: &mut Self, _, change: &Change, cx| {
            if matches!(change, Change::Page(account, changed) if *account == this.account && *changed == key) {
                this.reload(cx);
            }
        })
        .detach();
        hub(cx).read(cx).engine.want(account, wants::list(), Priority::Now, 15);
        let mut this = Self { account, list: None };
        this.reload(cx);
        this
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.list = sync::automation::saved(&hub(cx).read(cx).store, self.account, &wants::list(), "secrets");
        cx.notify();
    }

    fn row(&self, secret: &UserSecret, cx: &App) -> Div {
        let id = |what: &str| SharedString::from(format!("{what}-{}", secret.name));
        let (account, name) = (self.account, secret.name.clone());
        let change = Button::new(id("secret-edit")).label("Change").small();
        let change = change.on_click(move |_, window, cx| edit(account, Some(name.clone()), window, cx));
        let name = secret.name.clone();
        let delete = Button::new(id("secret-delete")).label("Delete").small().danger();
        let delete = delete.on_click(move |_, window, cx| remove(account, name.clone(), window, cx));
        let age = format!("changed {}", time::ago(&secret.updated_at, time::now()));
        hstack(8.)
            .px(px(16.))
            .py(px(8.))
            .border_t_1()
            .border_color(color(cx.palette().border_muted))
            .child(strong(secret.name.clone()).flex_1().min_w_0().truncate())
            .child(small_note(age, cx).flex_none())
            .child(change)
            .child(delete)
    }
}

impl Render for Secrets {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let account = self.account;
        let new = Button::new("secret-new").label("New secret").small();
        let new = new.on_click(move |_, window, cx| edit(account, None, window, cx));
        let head = hstack(8.).child(subheading("Secrets").flex_1()).child(new);
        let about = "Your codespaces get these as environment variables, in the repositories that you name.";
        let list = match &self.list {
            None => None,
            Some(list) if list.is_empty() => Some(div().px(px(16.)).py(px(12.)).child("You have none yet.")),
            Some(list) => Some(vstack(0.).children(list.iter().map(|secret| self.row(secret, cx)))),
        };
        let list = list.map(|list| {
            div()
                .rounded(px(6.))
                .border_1()
                .border_color(color(cx.palette().border_default))
                .overflow_hidden()
                .child(list)
        });
        vstack(8.).child(head).child(small_note(about, cx)).children(list)
    }
}

enum Step {
    Ask,
    Busy,
    Refused(String),
}

struct Edit {
    account: u64,
    /// The name of one that exists, which stays.
    fixed: Option<String>,
    delete: bool,
    name: Entity<InputState>,
    value: Entity<TextareaState>,
    repos: Entity<TextareaState>,
    /// Those that get it now haven't arrived yet.
    waits: bool,
    step: Step,
}

/// What was typed as repositories, or the first word that can't be one.
fn repositories(text: &str) -> Result<Vec<String>, String> {
    let words = text.split(|c: char| c.is_whitespace() || c == ',').filter(|word| !word.is_empty());
    let mut all: Vec<String> = vec![];
    for word in words {
        let fine = |part: &str| {
            !part.is_empty()
                && !part.chars().all(|c| c == '.')
                && part.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
        };
        if !word.split_once('/').is_some_and(|(owner, name)| fine(owner) && fine(name)) {
            return Err(format!("{word} isn't a repository. Write it as owner/name."));
        }
        if !all.iter().any(|one| one.eq_ignore_ascii_case(word)) {
            all.push(word.into());
        }
    }
    Ok(all)
}

fn edit(account: u64, fixed: Option<String>, window: &mut Window, cx: &mut App) {
    let title = match &fixed {
        Some(name) => format!("Change {name}"),
        None => "New secret for codespaces".into(),
    };
    show(account, fixed, false, title, window, cx);
}

fn remove(account: u64, name: String, window: &mut Window, cx: &mut App) {
    let title = format!("Delete {name}");
    show(account, Some(name), true, title, window, cx);
}

fn show(account: u64, fixed: Option<String>, delete: bool, title: String, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| Edit::new(account, fixed, delete, window, cx));
    window.open_dialog(cx, move |dialog, _, cx| {
        let busy = matches!(view.read(cx).step, Step::Busy);
        let dialog = dialog.on_ok(|_, _, _| false).close_button(!busy).overlay_closable(false).keyboard(!busy);
        dialog.title(title.clone()).w(px(540.)).child(view.clone())
    });
}

impl Edit {
    fn area(hint: &str, rows: usize, window: &mut Window, cx: &mut Context<Self>) -> Entity<TextareaState> {
        let hint = hint.to_string();
        let area = cx.new(|cx| TextareaState::new(window, cx).placeholder(hint).rows(rows));
        cx.subscribe(&area, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        area
    }

    fn new(account: u64, fixed: Option<String>, delete: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("API_KEY"));
        cx.subscribe(&name, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let value = Self::area("", 3, window, cx);
        let repos = Self::area("owner/name, one per line", 3, window, cx);
        let waits = fixed.is_some() && !delete;
        if let Some(name) = fixed.as_ref().filter(|_| waits) {
            let answer = hub(cx).read(cx).engine.codespace_secret_repositories(account, name.clone());
            cx.spawn_in(window, async move |this, cx| {
                let answer = answer.recv().await.unwrap_or_else(|_| Err("No answer came from GitHub".into()));
                let _ = this.update_in(cx, |this, window, cx| {
                    match answer {
                        Ok(names) => {
                            this.waits = false;
                            this.repos.update(cx, |repos, cx| repos.set_value(names.join("\n"), window, cx));
                        }
                        Err(why) => this.step = Step::Refused(why),
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        Self { account, fixed, delete, name, value, repos, waits, step: Step::Ask }
    }

    fn named(&self, cx: &App) -> String {
        self.fixed.clone().unwrap_or_else(|| self.name.read(cx).value().trim().to_uppercase())
    }

    fn ready(&self, cx: &App) -> bool {
        if matches!(self.step, Step::Busy) || self.waits {
            return false;
        }
        let name = self.named(cx);
        let valued = self.fixed.is_some() || !self.value.read(cx).value().is_empty();
        let known = self.fixed.is_some() || (!name.is_empty() && name_trouble(&name).is_none());
        self.delete || (known && valued && repositories(&self.repos.read(cx).value()).is_ok())
    }

    fn go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready(cx) {
            return;
        }
        let (account, name) = (self.account, self.named(cx));
        let engine = &hub(cx).read(cx).engine;
        let answer = if self.delete {
            engine.delete_codespace_secret(account, name)
        } else {
            let repos = repositories(&self.repos.read(cx).value()).unwrap_or_default();
            let value = self.value.read(cx).value();
            let value = (!value.is_empty()).then(|| Hidden::new(value.to_string()));
            let answer = engine.save_codespace_secret(account, name, value, repos);
            // Its text and what could be undone go with the old field.
            self.value = Self::area("", 3, window, cx);
            answer
        };
        self.step = Step::Busy;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let done = answer.recv().await.unwrap_or_else(|_| Err("Oxel stopped before GitHub answered".into()));
            let _ = this.update_in(cx, |this, window, cx| {
                match done {
                    Ok(()) => return window.close_dialog(cx),
                    Err(why) => this.step = Step::Refused(why),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for Edit {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = matches!(self.step, Step::Busy);
        let body = vstack(16.).py(px(8.));
        let body = if self.delete {
            body.child(
                "Codespaces that start from now on won't have it. GitHub can't show you its value, so keep a copy \
                        if you need it.",
            )
        } else {
            let wrong = |why: String, cx: &App| small_note(why, cx).text_color(color(cx.palette().fg_danger));
            let name = self.fixed.is_none().then(|| {
                let typed = self.named(cx);
                let why = (!typed.is_empty()).then(|| name_trouble(&typed)).flatten();
                let field = Input::new(&self.name).aria_label("Name").disabled(busy);
                vstack(6.)
                    .child(field_label("Name", true, cx))
                    .child(field)
                    .children(why.map(|why| wrong(why.into(), cx)))
            });
            let kept = self.fixed.is_some().then(|| small_note("Leave it empty to keep the value it has.", cx));
            let value = Textarea::new(&self.value).aria_label("Value").disabled(busy);
            let value = vstack(6.).child(field_label("Value", self.fixed.is_none(), cx)).child(value).children(kept);
            let why = repositories(&self.repos.read(cx).value()).err();
            let repos = Textarea::new(&self.repos).aria_label("Repositories").disabled(busy || self.waits);
            let repos = vstack(6.)
                .child(field_label("Repositories that get it", false, cx))
                .child(repos)
                .children(why.map(|why| wrong(why, cx)));
            let promise =
                ui::mac!("The value is encrypted on this Mac so that only GitHub can read it. Oxel doesn't keep it.");
            body.children(name).child(value).child(repos).child(small_note(promise, cx))
        };
        let why = if let Step::Refused(why) = &self.step {
            Some(trouble(refused::sentence(&refused::why(why)), cx))
        } else {
            None
        };
        let yes = Button::new("secret-do")
            .label(if self.delete { "Delete" } else { "Save" })
            .loading(busy)
            .disabled(!self.ready(cx))
            .on_click(cx.listener(|this, _, window, cx| this.go(window, cx)));
        let yes = if self.delete { yes.danger() } else { yes.primary() };
        body.children(why).child(hstack(8.).justify_end().child(close("Cancel").disabled(busy)).child(yes))
    }
}

#[cfg(test)]
mod tests {
    use super::repositories;

    #[test]
    fn repositories_are_read_from_lines_and_commas() {
        let read = repositories("moonbase/lander\nmona-dev/dotfiles, Moonbase/Lander\n");
        assert_eq!(read.unwrap(), ["moonbase/lander", "mona-dev/dotfiles"]);
        assert!(repositories("lander").is_err() && repositories("a/b/c").is_err() && repositories("a/..").is_err());
        assert_eq!(repositories(" "), Ok(vec![]));
    }
}
