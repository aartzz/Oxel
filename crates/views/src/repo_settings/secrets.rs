//! Secrets and variables of a repository, for each of those who use them.

use gpui_kit::{prelude::*, *};
use sync::{Want, automation::User};
use ui::{ActiveLook, color};

use super::values::Values;
use crate::{
    bits::{hstack, vstack},
    insights::{Part, Tries, scrolled, start},
};

fn name(user: User) -> &'static str {
    match user {
        User::Actions => "Actions",
        User::Dependabot => "Dependabot",
        User::Codespaces => "Codespaces",
        User::Agents => "Agents",
    }
}

/// What its secrets and its variables are for.
fn about(user: User) -> [&'static str; 2] {
    match user {
        User::Actions => [
            "For workflows, as secrets.NAME. They are encrypted, and hidden in logs.",
            "For workflows, as vars.NAME. Everybody who can run them can read these.",
        ],
        User::Dependabot => ["For Dependabot, to reach private registries. Its workflow runs get these too.", ""],
        User::Codespaces => ["For codespaces of this repository, as environment variables.", ""],
        User::Agents => {
            ["For Copilot's coding agent while it works here.", "For Copilot's coding agent, in plain text."]
        }
    }
}

pub(super) struct Secrets {
    account: u64,
    repo: String,
    user: User,
    values: Values,
    tries: Tries,
}

impl Secrets {
    pub fn new(account: u64, repo: String, cx: &mut Context<Self>) -> Self {
        let user = User::Actions;
        let values = Values::of_repo(account, &repo, user);
        let mut this = Self { account, repo, user, values, tries: Tries::default() };
        start(&mut this, cx);
        this
    }

    fn pick(&mut self, user: User, cx: &mut Context<Self>) {
        self.user = user;
        self.values = Values::of_repo(self.account, &self.repo, user);
        self.tries.clear();
        self.values.reload(cx);
        super::ask_now(self, cx);
        cx.notify();
    }

    fn users(&self, cx: &Context<Self>) -> Div {
        let p = cx.palette();
        let all = User::ALL.map(|user| {
            let active = user == self.user;
            div()
                .id(name(user))
                .role(Role::Tab)
                .aria_label(name(user))
                .aria_selected(active)
                .px(px(12.))
                .py(px(4.))
                .rounded(px(6.))
                .cursor_pointer()
                .map(|d| match active {
                    true => d.bg(color(p.control_transparent_bg_selected)).font_weight(FontWeight::SEMIBOLD),
                    false => d.hover(|s| s.bg(color(p.control_transparent_bg_hover))),
                })
                .child(name(user))
                .on_click(cx.listener(move |this, _, _, cx| this.pick(user, cx)))
        });
        hstack(4.).flex_wrap().children(all)
    }
}

impl Part for Secrets {
    fn account(&self) -> u64 {
        self.account
    }

    fn fresh(&self) -> u64 {
        super::FRESH
    }

    fn wants(&self, _: &App) -> Vec<Want> {
        self.values.wants()
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.values.reload(cx);
        cx.notify();
    }

    fn tries(&mut self) -> &mut Tries {
        &mut self.tries
    }
}

impl Render for Secrets {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lists = self.values.shown(self, about(self.user), cx);
        scrolled("secrets-settings", vstack(16.).child(self.users(cx)).child(lists))
    }
}
