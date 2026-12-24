//! Deploy keys: SSH keys of a machine that reach this one repository.

use github::hooks::DeployKey;
use gpui_kit::{prelude::*, *};
use sync::{
    Want,
    automation::Change,
    hooks::{self, HookChange},
};
use ui::{ActiveLook, Button, ButtonVariants, Disableable, Input, InputState, Octicon, Switch, color, octicon, time};

use super::{
    direct::{Sends, Sent, send},
    environments::field,
    rules::confirm,
    values::ask,
};
use crate::{
    bits::{hstack, strong, tag, vstack},
    hub,
    insights::{Part, Tries, card, missing, scrolled, start},
    repos::{small_note, trouble},
};

pub(super) struct Keys {
    account: u64,
    repo: String,
    title: Entity<InputState>,
    key: Entity<InputState>,
    writes: bool,
    sent: Sent,
    tries: Tries,
}

impl Keys {
    pub fn new(account: u64, repo: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let title = field("What it is for", String::new(), window, cx);
        let key = field("ssh-ed25519 AAAA…", String::new(), window, cx);
        let mut this = Self { account, repo, title, key, writes: false, sent: Sent::Idle, tries: Tries::default() };
        start(&mut this, cx);
        this
    }

    fn change(&self, change: HookChange) -> Change {
        Change::Hook { repo: self.repo.clone(), change }
    }

    fn add(&mut self, cx: &mut Context<Self>) {
        let text = |field: &Entity<InputState>| field.read(cx).value().trim().to_string();
        let add = HookChange::AddKey { title: text(&self.title), key: text(&self.key), writes: self.writes };
        let change = self.change(add);
        // The next key can only read again.
        send(self, self.account, change, "Added", |this, _, _| this.writes = false, cx);
    }

    fn ask_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.writes {
            return self.add(cx);
        }
        let lines = vec![
            format!(
                "Whoever has the private half can push to {}, without an account and without signing in.",
                self.repo
            ),
            "They can change and delete branches and tags, as far as no rule forbids it.".into(),
            "It keeps working until you delete it here, also when the person who made it is gone.".into(),
        ];
        let view = cx.weak_entity();
        let go = move |_: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |this, cx| this.add(cx));
        };
        confirm("Add a key that can push?", lines, "Add it with write access", go, window, cx);
    }

    fn form(&self, cx: &mut Context<Self>) -> Div {
        let typed = self.key.read(cx).value().to_string();
        let wrong = hooks::key_trouble(&typed).filter(|_| !typed.trim().is_empty());
        let empty = typed.trim().is_empty() || self.title.read(cx).value().trim().is_empty();
        let writes = Switch::new("key-writes").accessibility_label("Can push").checked(self.writes);
        let writes = writes.on_click(cx.listener(|this, on: &bool, _, cx| {
            this.writes = *on;
            cx.notify();
        }));
        let words = vstack(2.).flex_1().min_w_0().child(strong("Can push"));
        let words = words.child(small_note("Off, it only reads. Most servers that deploy need no more.", cx));
        let add = Button::new("key-add").primary().label("Add key").loading(self.sent.busy());
        let add = add.disabled(empty || wrong.is_some() || self.sent.busy());
        let add = add.on_click(cx.listener(|this, _, window, cx| this.ask_add(window, cx)));
        card("Add a deploy key", "The public half of a key. The private half stays on the machine that uses it.", cx)
            .child(Input::new(&self.title).aria_label("Title"))
            .child(Input::new(&self.key).aria_label("Public key"))
            .children(wrong.map(|why| trouble(why, cx)))
            .child(hstack(16.).child(words).child(writes))
            .child(hstack(8.).flex_wrap().child(add).children(self.sent.shown(cx)))
    }

    fn row(&self, key: &DeployKey, cx: &App) -> Div {
        let (p, now) = (cx.palette(), time::now());
        let used = key.last_used.as_deref().map(|at| format!("Last used {}", time::ago(at, now)));
        let mut about = vec![format!("Added {}", time::ago(&key.created_at, now))];
        about.extend(key.added_by.as_ref().map(|who| format!("by {who}")));
        let about = format!("{} · {}", about.join(" "), used.unwrap_or_else(|| "Never used".into()));
        let rights = if key.read_only {
            tag("Reads", p.fg_muted, p.border_default)
        } else {
            tag("Can push", p.fg_attention, p.fg_attention)
        };
        let code = div().text_size(px(12.)).font_family(cx.look().code_font.clone()).truncate().child(key.key.clone());
        let words = vstack(2.).flex_1().min_w_0();
        let words = words.child(hstack(8.).flex_wrap().child(strong(key.title.clone())).child(rights.flex_none()));
        let words = words.child(code).child(small_note(about, cx));
        let label = SharedString::from(format!("Delete {}", key.title));
        let (account, title, change) = (self.account, key.title.clone(), self.change(HookChange::DropKey(key.id)));
        let away = Button::new(("key-away", key.id)).icon(Octicon::Trash).ghost().accessibility_label(label);
        let away = away.on_click(move |_, window, cx| {
            let lines = vec![
                "The machine that uses it loses access at once. To undo this, the key has to be added again.".into(),
            ];
            ask(format!("Delete {title}?"), lines, "Delete", account, change.clone(), None, window, cx);
        });
        let row = hstack(12.).py(px(10.)).border_t_1().border_color(color(p.border_muted));
        row.child(octicon(Octicon::Key, p.fg_muted).flex_none()).child(words).child(away)
    }
}

impl Sends for Keys {
    fn sent(&mut self) -> &mut Sent {
        &mut self.sent
    }
}

impl Part for Keys {
    fn account(&self) -> u64 {
        self.account
    }

    fn fresh(&self) -> u64 {
        super::FRESH
    }

    fn wants(&self, _: &App) -> Vec<Want> {
        vec![hooks::keys(&self.repo)]
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for Keys {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let want = hooks::keys(&self.repo);
        let list = match hub(cx).read(cx).saved::<Vec<DeployKey>>(self.account, &want) {
            None => missing(self, &want, "GitHub doesn't offer this here.", cx),
            Some(list) => {
                let none = list.is_empty().then(|| small_note("There are none yet.", cx));
                let rows = list.iter().map(|key| self.row(key, cx));
                let about = "Each reaches this repository only, without belonging to a person.";
                card("Deploy keys", about, cx).children(none).children(rows).into_any_element()
            }
        };
        scrolled("keys-settings", vstack(24.).child(list).child(self.form(cx)))
    }
}
