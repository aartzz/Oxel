//! Autolinks: a prefix such as TICKET- and the address that it leads to.

use github::site::Autolink;
use gpui_kit::{prelude::*, *};
use sync::{
    Want,
    automation::Change,
    hooks::HookChange,
    site::{self, SiteChange},
};
use ui::{ActiveLook, Button, ButtonVariants, Disableable, Input, InputState, Octicon, Switch, color, octicon};

use super::{
    direct::{Sends, Sent, send},
    environments::field,
    values::ask,
};
use crate::{
    bits::{hstack, strong, vstack},
    hub,
    insights::{Part, Tries, card, missing, scrolled, start},
    repos::{small_note, trouble},
};

/// What somebody writes, and where it leads.
fn example(prefix: &str, url: &str, letters: bool) -> String {
    let number = if letters { "12ab" } else { "123" };
    format!("{prefix}{number} leads to {}", url.replace("<num>", number))
}

pub(super) struct Autolinks {
    account: u64,
    repo: String,
    prefix: Entity<InputState>,
    url: Entity<InputState>,
    letters: bool,
    /// The fields are emptied once GitHub took it.
    added: bool,
    sent: Sent,
    tries: Tries,
}

impl Autolinks {
    pub fn new(account: u64, repo: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let prefix = field("TICKET-", String::new(), window, cx);
        let url = field("https://example.com/tickets/<num>", String::new(), window, cx);
        let (sent, tries) = (Sent::Idle, Tries::default());
        let mut this = Self { account, repo, prefix, url, letters: false, added: false, sent, tries };
        start(&mut this, cx);
        this
    }

    fn change(&self, change: SiteChange) -> Change {
        Change::Hook { repo: self.repo.clone(), change: HookChange::Site(change) }
    }

    fn form(&self, cx: &mut Context<Self>) -> Div {
        let text = |field: &Entity<InputState>| field.read(cx).value().trim().to_string();
        let (prefix, url, letters) = (text(&self.prefix), text(&self.url), self.letters);
        let empty = prefix.is_empty() || url.is_empty();
        let wrong = site::link_trouble(&prefix, &url).filter(|_| !empty);
        let shown = (!empty && wrong.is_none()).then(|| small_note(example(&prefix, &url, letters), cx));
        let switch = Switch::new("link-letters").accessibility_label("Letters too").checked(letters);
        let switch = switch.on_click(cx.listener(|this, on: &bool, _, cx| {
            this.letters = *on;
            cx.notify();
        }));
        let words = vstack(2.).flex_1().min_w_0().child(strong("Letters too"));
        let words = words.child(small_note("Off, only digits count as the number.", cx));
        let add = Button::new("link-add").primary().label("Add autolink").loading(self.sent.busy());
        let add = add.disabled(empty || wrong.is_some() || self.sent.busy());
        let add = add.on_click(cx.listener(move |this, _, _, cx| {
            let change = this.change(SiteChange::AddLink { prefix: prefix.clone(), url: url.clone(), letters });
            send(this, this.account, change, "Added", |this, _, _| this.added = true, cx);
        }));
        card("Add an autolink", "<num> in the address stands for what follows the prefix.", cx)
            .child(Input::new(&self.prefix).aria_label("Prefix"))
            .child(Input::new(&self.url).aria_label("Address"))
            .children(wrong.map(|why| trouble(why, cx)))
            .children(shown)
            .child(hstack(16.).child(words).child(switch))
            .child(hstack(8.).flex_wrap().child(add).children(self.sent.shown(cx)))
    }

    fn row(&self, link: &Autolink, cx: &App) -> Div {
        let p = cx.palette();
        let words = vstack(2.).flex_1().min_w_0().child(strong(format!("{}<num>", link.key_prefix)));
        let words = words.child(small_note(example(&link.key_prefix, &link.url_template, link.is_alphanumeric), cx));
        let (account, prefix) = (self.account, link.key_prefix.clone());
        let change = self.change(SiteChange::DropLink(link.id));
        let away = Button::new(("link-away", link.id)).icon(Octicon::Trash).ghost();
        let away = away.accessibility_label(format!("Delete {prefix}")).on_click(move |_, window, cx| {
            let lines = vec!["What people wrote stays, but it no longer leads anywhere.".into()];
            ask(format!("Delete the autolink {prefix}?"), lines, "Delete", account, change.clone(), None, window, cx);
        });
        let row = hstack(12.).py(px(10.)).border_t_1().border_color(color(p.border_muted));
        row.child(octicon(Octicon::Link, p.fg_muted).flex_none()).child(words).child(away)
    }
}

impl Sends for Autolinks {
    fn sent(&mut self) -> &mut Sent {
        &mut self.sent
    }
}

impl Part for Autolinks {
    fn account(&self) -> u64 {
        self.account
    }

    fn fresh(&self) -> u64 {
        super::FRESH
    }

    fn wants(&self, _: &App) -> Vec<Want> {
        vec![site::autolinks(&self.repo)]
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for Autolinks {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.added) {
            for field in [&self.prefix, &self.url] {
                field.update(cx, |field, cx| field.set_value("", window, cx));
            }
        }
        let want = site::autolinks(&self.repo);
        let list = match hub(cx).read(cx).saved::<Vec<Autolink>>(self.account, &want) {
            None => missing(self, &want, "GitHub doesn't offer autolinks here.", cx),
            Some(list) => {
                let none = list.is_empty().then(|| small_note("There are none yet.", cx));
                let rows = list.iter().map(|link| self.row(link, cx));
                let about = "GitHub makes links of them in issues, pull requests and commits.";
                card("Autolinks", about, cx).children(none).children(rows).into_any_element()
            }
        };
        scrolled("autolinks-settings", vstack(24.).child(list).child(self.form(cx)))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn the_example_shows_where_it_leads() {
        assert_eq!(example("T-", "https://a.b/<num>", false), "T-123 leads to https://a.b/123");
        assert!(example("T-", "https://a.b/<num>", true).ends_with("/12ab"));
    }
}
