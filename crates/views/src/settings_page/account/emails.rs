//! Emails section of the Account settings page.
//!
//! Email addresses are private: confirmations and outbox banners never expose them in logs,
//! addresses or error text.

use github::account::Email;
use gpui_kit::{prelude::*, *};
use sync::account::{self, AccountChange, SCOPE_USER};
use ui::{ActiveLook, Button, ButtonVariants, Disableable, Input, Octicon, color};

use super::{Account, ConfirmPrompt, scope_prompt, section_status};
use crate::{
    bits::{hstack, strong, tag, vstack},
    settings_page::rows::{card, group},
};

impl Account {
    pub(super) fn emails_section(&mut self, cx: &mut Context<Self>) -> Div {
        let g = group("Emails", cx);
        if !self.has_scope(SCOPE_USER, cx) || self.emails_state.needs_scope {
            return g.child(scope_prompt("emails-scope", self.account, SCOPE_USER, cx));
        }

        let Some(emails) = self.emails.clone() else {
            return g.child(section_status("retry-emails", &self.emails_state, account::emails(), cx));
        };

        let p = cx.palette();
        let mut content = vstack(12.);

        if emails.is_empty() {
            content = content.child(div().text_color(color(p.fg_muted)).child("No email addresses."));
        } else {
            let rows = emails.iter().enumerate().map(|(i, item)| self.email_row(i, item, cx));
            content = content.child(
                div()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(color(p.border_default))
                    .overflow_hidden()
                    .child(vstack(0.).mb(px(-1.)).children(rows)),
            );
        }

        if let Some(primary) = emails.iter().find(|e| e.primary) {
            content = content.child(self.visibility_row(primary, cx));
        }

        content = content.child(self.add_email_form(cx));
        g.child(content)
    }

    fn email_row(&self, index: usize, item: &Email, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let mut badges = hstack(6.).flex_wrap();
        if item.primary {
            badges = badges.child(tag("Primary", p.fg_accent, p.fg_accent));
        }
        if item.verified {
            badges = badges.child(tag("Verified", p.fg_success, p.fg_success));
        } else {
            badges = badges.child(tag("Unverified", p.fg_attention, p.fg_attention));
        }
        if let Some(vis) = item.visibility.as_deref() {
            let label = if vis == "public" { "Public" } else { "Private" };
            badges = badges.child(tag(label, p.fg_muted, p.border_default));
        }

        let delete_btn = (!item.primary).then(|| {
            let addr = item.email.clone();
            Button::new(("delete-email", index))
                .ghost()
                .small()
                .icon(Octicon::Trash)
                .accessibility_label("Delete email address")
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.confirm_delete_email(addr.clone(), window, cx);
                }))
        });

        hstack(12.)
            .px(px(12.))
            .py(px(10.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .justify_between()
            .child(vstack(4.).flex_1().min_w_0().child(strong(item.email.clone())).child(badges))
            .children(delete_btn)
    }

    fn visibility_row(&self, primary: &Email, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let is_public = primary.visibility.as_deref() == Some("public");
        let choice = |id: &'static str, label: &'static str, value: &'static str, active: bool| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(format!("Primary email visibility: {label}"))
                .aria_selected(active)
                .px(px(10.))
                .py(px(4.))
                .rounded(px(4.))
                .cursor_pointer()
                .map(|d| match active {
                    true => d.bg(color(p.bg_default)).text_color(color(p.fg_default)).font_weight(FontWeight::SEMIBOLD),
                    false => d
                        .text_color(color(p.fg_muted))
                        .hover(|s| s.text_color(color(p.fg_default)).bg(color(p.control_transparent_bg_hover))),
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !active {
                        this.act(AccountChange::SetEmailVisibility { visibility: value.into() }, cx);
                    }
                }))
                .child(label)
        };
        let toggle = card(2., p.bg_muted, p.border_default, hstack(2.))
            .child(choice("email-vis-public", "Public", "public", is_public))
            .child(choice("email-vis-private", "Private", "private", !is_public));

        hstack(16.)
            .justify_between()
            .child(
                vstack(2.).flex_1().min_w_0().child(strong("Primary email visibility")).child(
                    div()
                        .text_color(color(p.fg_muted))
                        .child("Controls whether your primary email address is shown on your profile."),
                ),
            )
            .child(toggle)
    }

    fn add_email_form(&self, cx: &mut Context<Self>) -> Div {
        let typed = self.email_input.read(cx).value().trim().to_string();
        let valid = !typed.is_empty() && typed.contains('@');
        let add = Button::new("add-email").primary().label("Add email").disabled(!valid).on_click(cx.listener(
            |this, _, window, cx| {
                let addr = this.email_input.read(cx).value().trim().to_string();
                if addr.is_empty() || !addr.contains('@') {
                    return;
                }
                this.act(AccountChange::AddEmail { email: addr }, cx);
                this.email_input.update(cx, |input, cx| input.set_value(String::new(), window, cx));
            },
        ));
        hstack(8.)
            .child(div().flex_1().min_w_0().child(Input::new(&self.email_input).aria_label("Add email address")))
            .child(add)
    }

    pub(super) fn confirm_delete_email(&mut self, email: String, window: &mut Window, cx: &mut Context<Self>) {
        // Never allow deleting the primary email.
        if self
            .emails
            .as_ref()
            .is_some_and(|list| list.iter().any(|e| e.primary && e.email.eq_ignore_ascii_case(&email)))
        {
            return;
        }
        let prompt = ConfirmPrompt {
            title: "Delete email address?".into(),
            body: "Remove this email address from your GitHub account? Commits made with it will no longer be linked to your account.".into(),
            action_label: "Delete",
        };
        self.ask_confirm(prompt, AccountChange::DeleteEmail { email }, window, cx);
    }
}
