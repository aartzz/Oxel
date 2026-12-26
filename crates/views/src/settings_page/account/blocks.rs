//! Blocked people section of the Account settings page.

use github::account::BlockedUser;
use gpui_kit::{prelude::*, *};
use sync::account::{self, AccountChange, SCOPE_USER};
use ui::{ActiveLook, Button, ButtonVariants, Disableable, Input, Octicon, color, octicon};

use super::{Account, scope_prompt, section_status};
use crate::{
    bits::{hstack, strong, vstack},
    settings_page::rows::group,
};

impl Account {
    pub(super) fn blocks_section(&mut self, cx: &mut Context<Self>) -> Div {
        let g = group("Blocked people", cx);
        if !self.has_scope(SCOPE_USER, cx) || self.blocks_state.needs_scope {
            return g.child(scope_prompt("blocks-scope", self.account, SCOPE_USER, cx));
        }

        let Some(blocks) = self.blocks.clone() else {
            return g.child(section_status("retry-blocks", &self.blocks_state, account::blocks(), cx));
        };

        let p = cx.palette();
        let mut content = vstack(12.);

        if blocks.is_empty() {
            content = content.child(div().text_color(color(p.fg_muted)).child("No blocked people."));
        } else {
            let rows = blocks.iter().enumerate().map(|(i, user)| self.blocked_row(i, user, cx));
            content = content.child(
                div()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(color(p.border_default))
                    .overflow_hidden()
                    .child(vstack(0.).mb(px(-1.)).children(rows)),
            );
        }

        content = content.child(self.block_form(cx));
        g.child(content)
    }

    fn blocked_row(&self, index: usize, user: &BlockedUser, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let login = user.login.clone();
        let unblock = Button::new(("unblock-user", index))
            .small()
            .label("Unblock")
            .accessibility_label(format!("Unblock {}", user.login))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.act(AccountChange::UnblockUser { login: login.clone() }, cx);
            }));

        hstack(12.)
            .px(px(12.))
            .py(px(10.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .justify_between()
            .child(
                hstack(8.)
                    .flex_1()
                    .min_w_0()
                    .child(octicon(Octicon::Person, p.fg_muted).flex_none())
                    .child(strong(format!("@{}", user.login))),
            )
            .child(unblock)
    }

    fn block_form(&self, cx: &mut Context<Self>) -> Div {
        let typed = self.block_input.read(cx).value().trim().trim_start_matches('@').to_string();
        let block_btn = Button::new("block-user").primary().label("Block").disabled(typed.is_empty()).on_click(
            cx.listener(|this, _, window, cx| {
                let login = this.block_input.read(cx).value().trim().trim_start_matches('@').to_string();
                if login.is_empty() {
                    return;
                }
                this.act(AccountChange::BlockUser { login }, cx);
                this.block_input.update(cx, |input, cx| input.set_value(String::new(), window, cx));
            }),
        );

        hstack(8.)
            .child(div().flex_1().min_w_0().child(Input::new(&self.block_input).aria_label("Username to block")))
            .child(block_btn)
    }
}
