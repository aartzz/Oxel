//! SSH keys, SSH signing keys, GPG keys and "Add this Mac's key" sections of Account settings.

use github::account::GpgKey;
use gpui_kit::{prelude::*, *};
use sync::{
    account::{self, AccountChange, SCOPE_GPG, SCOPE_SIGNING, SCOPE_SSH},
    ssh_keys::{LocalPubKey, parse_public_key},
};
use ui::{ActiveLook, Button, ButtonVariants, Disableable, Input, Octicon, Spinner, Textarea, color, octicon, time};

use super::{Account, ConfirmPrompt, ShownSshKey, last_used_words, scope_prompt, section_status};
use crate::{
    bits::{hstack, strong, tag, vstack},
    settings_page::rows::{card, group},
};

impl Account {
    pub(super) fn ssh_keys_section(&mut self, cx: &mut Context<Self>) -> Div {
        let g = group("SSH keys", cx);
        if !self.has_scope(SCOPE_SSH, cx) || self.ssh_state.needs_scope {
            return g.child(scope_prompt("ssh-scope", self.account, SCOPE_SSH, cx));
        }

        let Some(keys) = self.ssh_keys.as_ref() else {
            return g.child(section_status("retry-ssh", &self.ssh_state, account::ssh_keys(), cx));
        };

        let p = cx.palette();
        let mut content = vstack(12.);

        if keys.is_empty() {
            content = content.child(div().text_color(color(p.fg_muted)).child("No SSH keys yet."));
        } else {
            let rows: Vec<Div> = keys.iter().map(|k| self.ssh_key_row(k, false, cx)).collect();
            content = content.child(
                div()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(color(p.border_default))
                    .overflow_hidden()
                    .child(vstack(0.).mb(px(-1.)).children(rows)),
            );
        }

        content = content.child(self.local_mac_keys_box(cx));
        content = content.child(self.add_ssh_key_form(false, cx));
        g.child(content)
    }

    pub(super) fn signing_keys_section(&mut self, cx: &mut Context<Self>) -> Div {
        let g = group("SSH signing keys", cx);
        if !self.has_scope(SCOPE_SIGNING, cx) || self.signing_state.needs_scope {
            return g.child(scope_prompt("signing-scope", self.account, SCOPE_SIGNING, cx));
        }

        let Some(keys) = self.signing_keys.as_ref() else {
            return g.child(section_status("retry-signing", &self.signing_state, account::signing_keys(), cx));
        };

        let p = cx.palette();
        let mut content = vstack(12.);

        if keys.is_empty() {
            content = content.child(div().text_color(color(p.fg_muted)).child("No SSH signing keys yet."));
        } else {
            let rows: Vec<Div> = keys.iter().map(|k| self.ssh_key_row(k, true, cx)).collect();
            content = content.child(
                div()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(color(p.border_default))
                    .overflow_hidden()
                    .child(vstack(0.).mb(px(-1.)).children(rows)),
            );
        }

        content = content.child(self.add_ssh_key_form(true, cx));
        g.child(content)
    }

    pub(super) fn gpg_keys_section(&mut self, cx: &mut Context<Self>) -> Div {
        let g = group("GPG keys", cx);
        if !self.has_scope(SCOPE_GPG, cx) || self.gpg_state.needs_scope {
            return g.child(scope_prompt("gpg-scope", self.account, SCOPE_GPG, cx));
        }

        let Some(keys) = self.gpg_keys.as_ref() else {
            return g.child(section_status("retry-gpg", &self.gpg_state, account::gpg_keys(), cx));
        };

        let p = cx.palette();
        let mut content = vstack(12.);

        if keys.is_empty() {
            content = content.child(div().text_color(color(p.fg_muted)).child("No GPG keys yet."));
        } else {
            let rows: Vec<Div> = keys.iter().map(|k| self.gpg_key_row(k, cx)).collect();
            content = content.child(
                div()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(color(p.border_default))
                    .overflow_hidden()
                    .child(vstack(0.).mb(px(-1.)).children(rows)),
            );
        }

        content = content.child(self.add_gpg_key_form(cx));
        g.child(content)
    }

    fn ssh_key_row(&self, shown: &ShownSshKey, signing: bool, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let now = time::now();
        let added = if shown.key.created_at.is_empty() {
            String::new()
        } else {
            format!("Added {}", time::ago(&shown.key.created_at, now))
        };
        let used = last_used_words(shown.key.last_used.as_deref());
        let meta = if added.is_empty() { used.clone() } else { format!("{added} · {used}") };
        let fp = shown.fingerprint.as_deref().unwrap_or(shown.key.key.as_str()).to_owned();

        let id = shown.key.id;
        let title = shown.key.title.clone();
        let last_used = shown.key.last_used.clone();
        let btn_id = if signing { ("del-signing", id) } else { ("del-ssh", id) };
        let delete = Button::new(btn_id)
            .ghost()
            .small()
            .icon(Octicon::Trash)
            .accessibility_label(format!("Delete {}", shown.key.title))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.confirm_delete_ssh_key(id, title.clone(), last_used.as_deref(), signing, window, cx);
            }));

        hstack(12.)
            .px(px(12.))
            .py(px(10.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .justify_between()
            .child(octicon(Octicon::Key, p.fg_muted).flex_none())
            .child(
                vstack(2.)
                    .flex_1()
                    .min_w_0()
                    .child(strong(shown.key.title.clone()))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_family(cx.look().code_font.clone())
                            .text_color(color(p.fg_muted))
                            .truncate()
                            .child(fp),
                    )
                    .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(meta)),
            )
            .child(delete)
    }

    fn gpg_key_row(&self, key: &GpgKey, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let now = time::now();
        let title = key.shown_name().to_owned();
        let mut parts = Vec::new();
        if !key.created_at.is_empty() {
            parts.push(format!("Added {}", time::ago(&key.created_at, now)));
        }
        if let Some(exp) = key.expires_at.as_deref().filter(|s| !s.is_empty()) {
            parts.push(format!("Expires {exp}"));
        }
        let meta = parts.join(" · ");
        let id = key.id;
        let title_for_del = title.clone();
        let expires = key.expires_at.clone();

        let delete = Button::new(("del-gpg", id))
            .ghost()
            .small()
            .icon(Octicon::Trash)
            .accessibility_label(format!("Delete {title}"))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.confirm_delete_gpg_key(id, title_for_del.clone(), expires.as_deref(), window, cx);
            }));

        hstack(12.)
            .px(px(12.))
            .py(px(10.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .justify_between()
            .child(octicon(Octicon::Key, p.fg_muted).flex_none())
            .child(
                vstack(2.)
                    .flex_1()
                    .min_w_0()
                    .child(
                        hstack(6.)
                            .child(strong(title))
                            .when(key.revoked, |d| d.child(tag("Revoked", p.fg_danger, p.fg_danger))),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_family(cx.look().code_font.clone())
                            .text_color(color(p.fg_muted))
                            .child(format!("Key ID {}", key.key_id)),
                    )
                    .when(!meta.is_empty(), |d| {
                        d.child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(meta))
                    }),
            )
            .child(delete)
    }

    fn local_mac_keys_box(&self, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let header = hstack(8.)
            .justify_between()
            .child(
                vstack(2.).child(strong(ui::mac!("Add this Mac's key"))).child(
                    div()
                        .text_size(px(12.))
                        .text_color(color(p.fg_muted))
                        .child("Public .pub files in ~/.ssh. Only the public key line is sent to GitHub."),
                ),
            )
            .child(
                Button::new("refresh-local-keys")
                    .small()
                    .icon(Octicon::Sync)
                    .label("Refresh")
                    .on_click(cx.listener(|this, _, _, cx| this.refresh_local_keys(cx))),
            );

        let mut box_div = card(12., p.bg_muted, p.border_default, vstack(10.)).child(header);
        if self.local_loading {
            return box_div.child(hstack(8.).child(Spinner::new()).child("Looking for public keys…"));
        }
        if self.local_keys.is_empty() {
            return box_div.child(div().text_color(color(p.fg_muted)).child("No public .pub keys found in ~/.ssh."));
        }

        let can_signing = self.has_scope(SCOPE_SIGNING, cx);
        let rows: Vec<Div> = self
            .local_keys
            .iter()
            .enumerate()
            .map(|(i, local)| self.local_key_row(i, local, can_signing, cx))
            .collect();
        box_div = box_div.children(rows);
        box_div
    }

    fn local_key_row(&self, index: usize, local: &LocalPubKey, can_signing: bool, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let on_ssh = self
            .ssh_keys
            .as_ref()
            .is_some_and(|list| list.iter().any(|k| k.fingerprint.as_deref() == Some(local.fingerprint.as_str())));
        let on_signing = self
            .signing_keys
            .as_ref()
            .is_some_and(|list| list.iter().any(|k| k.fingerprint.as_deref() == Some(local.fingerprint.as_str())));

        let title = if local.comment.is_empty() {
            local.file_name.trim_end_matches(".pub").to_owned()
        } else {
            local.comment.clone()
        };

        let mut actions = hstack(6.).flex_none();
        if on_ssh {
            actions = actions.child(tag("On GitHub", p.fg_success, p.fg_success));
        } else {
            let (t, c) = (title.clone(), local.content.clone());
            actions = actions.child(
                Button::new(("add-local-ssh", index))
                    .small()
                    .label("Add SSH key")
                    .accessibility_label(format!("Add {} as SSH key", local.file_name))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.add_local_pub_key(t.clone(), c.clone(), false, cx);
                    })),
            );
        }
        if can_signing {
            if on_signing {
                actions = actions.child(tag("Signing", p.fg_accent, p.fg_accent));
            } else {
                let (t, c) = (title, local.content.clone());
                actions = actions.child(
                    Button::new(("add-local-signing", index))
                        .small()
                        .label("Add signing key")
                        .accessibility_label(format!("Add {} as signing key", local.file_name))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.add_local_pub_key(t.clone(), c.clone(), true, cx);
                        })),
                );
            }
        }

        let subtitle = if local.comment.is_empty() {
            local.fingerprint.clone()
        } else {
            format!("{} · {}", local.comment, local.fingerprint)
        };

        hstack(12.)
            .pt(px(8.))
            .border_t_1()
            .border_color(color(p.border_muted))
            .justify_between()
            .child(
                vstack(2.).flex_1().min_w_0().child(strong(local.file_name.clone())).child(
                    div()
                        .text_size(px(12.))
                        .font_family(cx.look().code_font.clone())
                        .text_color(color(p.fg_muted))
                        .truncate()
                        .child(subtitle),
                ),
            )
            .child(actions)
    }

    fn add_ssh_key_form(&self, signing: bool, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let (title_input, key_input, btn_id, btn_label) = if signing {
            (&self.signing_title, &self.signing_key, "add-signing-key", "Add signing key")
        } else {
            (&self.ssh_title, &self.ssh_key, "add-ssh-key", "Add SSH key")
        };
        let title_val = title_input.read(cx).value().trim().to_string();
        let key_val = key_input.read(cx).value().to_string();
        let key_trimmed = key_val.trim();
        let invalid_note = if key_trimmed.is_empty() {
            None
        } else if key_trimmed.to_ascii_uppercase().contains("PRIVATE KEY") {
            Some("Private keys cannot be uploaded. Paste only the public .pub line.")
        } else if parse_public_key(key_trimmed).is_none() {
            Some("Enter a single valid OpenSSH public key line.")
        } else {
            None
        };
        let can_add = !title_val.is_empty() && !key_trimmed.is_empty() && invalid_note.is_none();

        let add = Button::new(btn_id).primary().small().label(btn_label).disabled(!can_add).on_click(cx.listener(
            move |this, _, window, cx| {
                let (t_in, k_in) =
                    if signing { (&this.signing_title, &this.signing_key) } else { (&this.ssh_title, &this.ssh_key) };
                let title = t_in.read(cx).value().trim().to_string();
                let raw = k_in.read(cx).value().to_string();
                let Some(parsed) = parse_public_key(&raw) else {
                    return;
                };
                if title.is_empty() {
                    return;
                }
                let change = if signing {
                    AccountChange::AddSigningKey { title, key: parsed.line }
                } else {
                    AccountChange::AddSshKey { title, key: parsed.line }
                };
                this.act(change, cx);
                t_in.update(cx, |i, cx| i.set_value(String::new(), window, cx));
                k_in.update(cx, |i, cx| i.set_value(String::new(), window, cx));
            },
        ));

        vstack(8.)
            .child(Input::new(title_input).aria_label(if signing { "Signing key title" } else { "SSH key title" }))
            .child(Input::new(key_input).aria_label(if signing { "Signing public key" } else { "SSH public key" }))
            .children(invalid_note.map(|msg| div().text_size(px(12.)).text_color(color(p.fg_danger)).child(msg)))
            .child(hstack(8.).child(add))
    }

    fn add_gpg_key_form(&self, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let armored = self.gpg_key.read(cx).value().to_string();
        let trimmed = armored.trim();
        let invalid_note = if trimmed.is_empty() {
            None
        } else if trimmed.to_ascii_uppercase().contains("PRIVATE KEY") {
            Some("Private keys cannot be uploaded. Paste only the public GPG key block.")
        } else if !trimmed.contains("BEGIN PGP PUBLIC KEY BLOCK") {
            Some("Paste an ASCII-armored PGP public key block.")
        } else {
            None
        };
        let can_add = !trimmed.is_empty() && invalid_note.is_none();

        let add = Button::new("add-gpg-key").primary().small().label("Add GPG key").disabled(!can_add).on_click(
            cx.listener(|this, _, window, cx| {
                let name = this.gpg_name.read(cx).value().trim().to_string();
                let armored = this.gpg_key.read(cx).value().trim().to_string();
                if armored.is_empty()
                    || armored.to_ascii_uppercase().contains("PRIVATE KEY")
                    || !armored.contains("BEGIN PGP PUBLIC KEY BLOCK")
                {
                    return;
                }
                this.act(AccountChange::AddGpgKey { name, armored_public_key: armored }, cx);
                this.gpg_name.update(cx, |i, cx| i.set_value(String::new(), window, cx));
                this.gpg_key.update(cx, |i, cx| i.set_value(String::new(), window, cx));
            }),
        );

        vstack(8.)
            .child(Input::new(&self.gpg_name).aria_label("GPG key name"))
            .child(Textarea::new(&self.gpg_key).aria_label("GPG public key"))
            .children(invalid_note.map(|msg| div().text_size(px(12.)).text_color(color(p.fg_danger)).child(msg)))
            .child(hstack(8.).child(add))
    }

    /// Re-validates the public key line before sending so a private key can never be sent.
    pub(super) fn add_local_pub_key(&self, title: String, content: String, signing: bool, cx: &App) {
        let Some(parsed) = parse_public_key(&content) else {
            return;
        };
        let change = if signing {
            AccountChange::AddSigningKey { title, key: parsed.line }
        } else {
            AccountChange::AddSshKey { title, key: parsed.line }
        };
        self.act(change, cx);
    }

    pub(super) fn confirm_delete_ssh_key(
        &mut self,
        id: u64,
        title: String,
        last_used: Option<&str>,
        signing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let used = last_used_words(last_used);
        let kind = if signing { "signing key" } else { "SSH key" };
        let prompt = ConfirmPrompt {
            title: format!("Delete {title}?"),
            body: format!("Delete the {kind} \"{title}\"? {used}. This cannot be undone."),
            action_label: "Delete",
        };
        let change = if signing { AccountChange::DeleteSigningKey { id } } else { AccountChange::DeleteSshKey { id } };
        self.ask_confirm(prompt, change, window, cx);
    }

    pub(super) fn confirm_delete_gpg_key(
        &mut self,
        id: u64,
        title: String,
        expires_at: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let detail = match expires_at {
            Some(exp) if !exp.is_empty() => format!("Expires {exp}."),
            _ => "No last-use date reported by GitHub.".into(),
        };
        let prompt = ConfirmPrompt {
            title: format!("Delete {title}?"),
            body: format!("Delete the GPG key \"{title}\"? {detail} This cannot be undone."),
            action_label: "Delete",
        };
        self.ask_confirm(prompt, AccountChange::DeleteGpgKey { id }, window, cx);
    }
}
