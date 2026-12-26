//! Account settings section: emails, SSH keys, SSH signing keys, GPG keys and blocked people.
//!
//! Each section checks its own OAuth scope independently so missing one permission never blocks
//! the other sections. Emails are private and never appear in outbox labels or error text.

mod blocks;
#[cfg(test)]
mod checks;
mod emails;
mod keys;

use std::{collections::HashSet, path::PathBuf, rc::Rc};

use github::{
    account::{BlockedUser, Email, GpgKey, SshKey},
    scopes,
};
use gpui_kit::{prelude::*, *};
use store::{Change, OutboxEntry, OutboxState};
use sync::{
    Action, PageState, Priority, Want,
    account::{self, AccountChange, SCOPE_GPG, SCOPE_SIGNING, SCOPE_SSH, SCOPE_USER, redact_email_error},
    me::MeChange,
    ssh_keys::{LocalPubKey, default_ssh_dir, list_local_pub_keys, ssh_fingerprint},
};
use ui::{
    ActiveLook, Button, ButtonVariants, InputState, Octicon, Spinner, TextareaState, WindowExt, color, octicon, time,
};

use super::rows::{card, page};
use crate::{
    bits::{hstack, vstack},
    hub, refused,
    sign_in::SignInAgain,
};

/// Cached SSH or signing key with its precomputed SHA256 fingerprint (never computed in `render`).
pub(super) struct ShownSshKey {
    pub key: SshKey,
    pub fingerprint: Option<String>,
}

/// Pending confirmation details, exposed for window tests as well as the modal dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ConfirmPrompt {
    pub title: String,
    pub body: String,
    pub action_label: &'static str,
}

pub struct Account {
    pub(super) account: u64,
    keys_watched: HashSet<String>,
    ssh_dir: Option<PathBuf>,

    // Cached page data (populated in `reload`, never queried in `render`).
    pub(super) emails: Option<Vec<Email>>,
    pub(super) ssh_keys: Option<Vec<ShownSshKey>>,
    pub(super) signing_keys: Option<Vec<ShownSshKey>>,
    pub(super) gpg_keys: Option<Vec<GpgKey>>,
    pub(super) blocks: Option<Vec<BlockedUser>>,

    // Cached page fetch states.
    pub(super) emails_state: PageState,
    pub(super) ssh_state: PageState,
    pub(super) signing_state: PageState,
    pub(super) gpg_state: PageState,
    pub(super) blocks_state: PageState,

    // Local `~/.ssh/*.pub` keys loaded off the main thread.
    pub(super) local_keys: Vec<LocalPubKey>,
    pub(super) local_loading: bool,

    // Refused outbox entries for this account's AccountChange actions (with redacted error text).
    pub(super) failed: Vec<(OutboxEntry, String)>,

    // Form inputs.
    pub(super) email_input: Entity<InputState>,
    pub(super) ssh_title: Entity<InputState>,
    pub(super) ssh_key: Entity<InputState>,
    pub(super) signing_title: Entity<InputState>,
    pub(super) signing_key: Entity<InputState>,
    pub(super) gpg_name: Entity<InputState>,
    pub(super) gpg_key: Entity<TextareaState>,
    pub(super) block_input: Entity<InputState>,

    // Last confirmation prompt opened (used by tests to inspect the dialog wording).
    pub(super) last_prompt: Option<ConfirmPrompt>,
}

impl Account {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::with_ssh_dir(default_ssh_dir(), window, cx)
    }

    /// Creates the Account settings view using a specific SSH directory (tests pass a temp dir).
    pub fn with_ssh_dir(ssh_dir: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let account = hub(cx).read(cx).main_account().map_or(0, |a| a.id);
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| match change {
            Change::Accounts => {
                let accounts = &hub(cx).read(cx).accounts;
                if !accounts.iter().any(|a| a.id == this.account) {
                    this.account = accounts.first().map_or(0, |a| a.id);
                    this.ask_all(0, cx);
                }
                this.reload(cx);
            }
            Change::Page(acc, key) if *acc == this.account && this.keys_watched.contains(key) => {
                this.reload(cx);
            }
            Change::Outbox(acc) if *acc == this.account => {
                this.reload(cx);
            }
            _ => {}
        })
        .detach();

        let email_input = cx.new(|cx| InputState::new(window, cx).placeholder("name@domain.example"));
        let ssh_title = cx.new(|cx| InputState::new(window, cx).placeholder("Work MacBook"));
        let ssh_key = cx.new(|cx| InputState::new(window, cx).placeholder("ssh-ed25519 AAAA…"));
        let signing_title = cx.new(|cx| InputState::new(window, cx).placeholder("Work MacBook signing"));
        let signing_key = cx.new(|cx| InputState::new(window, cx).placeholder("ssh-ed25519 AAAA…"));
        let gpg_name = cx.new(|cx| InputState::new(window, cx).placeholder("Key name (optional)"));
        let gpg_key = cx.new(|cx| {
            TextareaState::new(window, cx).auto_grow(4, 10).placeholder("-----BEGIN PGP PUBLIC KEY BLOCK-----")
        });
        let block_input = cx.new(|cx| InputState::new(window, cx).placeholder("Username"));

        let mut this = Self {
            account,
            keys_watched: HashSet::new(),
            ssh_dir,
            emails: None,
            ssh_keys: None,
            signing_keys: None,
            gpg_keys: None,
            blocks: None,
            emails_state: PageState::default(),
            ssh_state: PageState::default(),
            signing_state: PageState::default(),
            gpg_state: PageState::default(),
            blocks_state: PageState::default(),
            local_keys: Vec::new(),
            local_loading: false,
            failed: Vec::new(),
            email_input,
            ssh_title,
            ssh_key,
            signing_title,
            signing_key,
            gpg_name,
            gpg_key,
            block_input,
            last_prompt: None,
        };
        this.reload(cx);
        this.ask_all(15, cx);
        this.refresh_local_keys(cx);
        this
    }

    pub(super) fn switch_account(&mut self, account: u64, cx: &mut Context<Self>) {
        if self.account == account {
            return;
        }
        self.account = account;
        self.reload(cx);
        self.ask_all(15, cx);
    }

    pub(super) fn has_scope(&self, scope: &str, cx: &App) -> bool {
        self.account != 0 && hub(cx).read(cx).engine.has_scope(self.account, scope) == Some(true)
    }

    pub(super) fn want(&mut self, want: Want, max_age: u64, cx: &App) {
        if self.account == 0 {
            return;
        }
        self.keys_watched.insert(want.key());
        hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
    }

    pub(super) fn ask_all(&mut self, max_age: u64, cx: &App) {
        if self.account == 0 {
            return;
        }
        if self.has_scope(SCOPE_USER, cx) {
            self.want(account::emails(), max_age, cx);
            self.want(account::blocks(), max_age, cx);
        }
        if self.has_scope(SCOPE_SSH, cx) {
            self.want(account::ssh_keys(), max_age, cx);
        }
        if self.has_scope(SCOPE_SIGNING, cx) {
            self.want(account::signing_keys(), max_age, cx);
        }
        if self.has_scope(SCOPE_GPG, cx) {
            self.want(account::gpg_keys(), max_age, cx);
        }
    }

    pub(super) fn refresh_local_keys(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = self.ssh_dir.clone() else {
            self.local_keys.clear();
            self.local_loading = false;
            return;
        };
        self.local_loading = true;
        let task = cx.background_spawn(async move { list_local_pub_keys(&dir) });
        cx.spawn(async move |this, cx| {
            let found = task.await;
            let _ = this.update(cx, |this, cx| {
                this.local_keys = found;
                this.local_loading = false;
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn act(&self, change: AccountChange, cx: &App) {
        if self.account == 0 {
            return;
        }
        let _ = hub(cx).read(cx).engine.act(self.account, Action::Me { change: MeChange::Account(change) });
    }

    pub(super) fn reload(&mut self, cx: &mut Context<Self>) {
        if self.account == 0 {
            self.emails = None;
            self.ssh_keys = None;
            self.signing_keys = None;
            self.gpg_keys = None;
            self.blocks = None;
            self.failed.clear();
            cx.notify();
            return;
        }
        let h = hub(cx).read(cx);
        let read_list = |want: &Want| -> Option<Vec<serde_json::Value>> {
            let key = want.key();
            h.store.list(self.account, &key).ok().flatten()
        };

        let emails_w = account::emails();
        self.emails_state = h.engine.page_state(self.account, &emails_w.key());
        self.emails =
            read_list(&emails_w).map(|rows| rows.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect());

        let ssh_w = account::ssh_keys();
        self.ssh_state = h.engine.page_state(self.account, &ssh_w.key());
        self.ssh_keys = read_list(&ssh_w).map(|rows| {
            rows.into_iter()
                .filter_map(|v| serde_json::from_value::<SshKey>(v).ok())
                .map(|key| {
                    let fingerprint = ssh_fingerprint(&key.key);
                    ShownSshKey { key, fingerprint }
                })
                .collect()
        });

        let signing_w = account::signing_keys();
        self.signing_state = h.engine.page_state(self.account, &signing_w.key());
        self.signing_keys = read_list(&signing_w).map(|rows| {
            rows.into_iter()
                .filter_map(|v| serde_json::from_value::<SshKey>(v).ok())
                .map(|key| {
                    let fingerprint = ssh_fingerprint(&key.key);
                    ShownSshKey { key, fingerprint }
                })
                .collect()
        });

        let gpg_w = account::gpg_keys();
        self.gpg_state = h.engine.page_state(self.account, &gpg_w.key());
        self.gpg_keys =
            read_list(&gpg_w).map(|rows| rows.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect());

        let blocks_w = account::blocks();
        self.blocks_state = h.engine.page_state(self.account, &blocks_w.key());
        self.blocks =
            read_list(&blocks_w).map(|rows| rows.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect());

        self.failed = h
            .store
            .outbox(Some(self.account))
            .unwrap_or_default()
            .into_iter()
            .filter(|entry| entry.state == OutboxState::Failed)
            .filter_map(|mut entry| {
                let Action::Me { change: MeChange::Account(change) } = serde_json::from_str(&entry.action).ok()? else {
                    return None;
                };
                let (label, redact_addr) = outbox_label(&change);
                if let Some(err) = entry.error.as_deref()
                    && matches!(
                        change,
                        AccountChange::AddEmail { .. }
                            | AccountChange::DeleteEmail { .. }
                            | AccountChange::SetEmailVisibility { .. }
                    )
                {
                    entry.error = Some(redact_email_error(err, redact_addr));
                }
                Some((entry, label))
            })
            .collect();

        cx.notify();
    }

    pub(super) fn ask_confirm(
        &mut self,
        prompt: ConfirmPrompt,
        change: AccountChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.last_prompt = Some(prompt.clone());
        let view = cx.weak_entity();
        let go = Rc::new(move |cx: &mut App| {
            let _ = view.update(cx, |this, cx| this.act(change.clone(), cx));
        });
        window.open_dialog(cx, move |dialog, _, _| {
            let go = go.clone();
            let confirm_btn = Button::new("account-confirm-yes").danger().label(prompt.action_label).on_click(
                move |_, window, cx| {
                    window.close_dialog(cx);
                    go(cx);
                },
            );
            let cancel_btn =
                Button::new("account-confirm-no").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx));
            let inner = vstack(16.)
                .py(px(8.))
                .child(div().child(prompt.body.clone()))
                .child(hstack(8.).justify_end().child(cancel_btn).child(confirm_btn));
            dialog.on_ok(|_, _, _| false).title(prompt.title.clone()).w(px(460.)).child(inner)
        });
    }

    fn account_chooser(&self, cx: &mut Context<Self>) -> Option<Div> {
        let accounts = hub(cx).read(cx).accounts.clone();
        if accounts.len() <= 1 {
            return None;
        }
        let p = cx.palette();
        let pills = card(2., p.bg_muted, p.border_default, hstack(2.)).children(accounts.iter().map(|acc| {
            let active = acc.id == self.account;
            let id = acc.id;
            let login = acc.login.clone();
            div()
                .id(("account-pick", id))
                .role(Role::Button)
                .aria_label(format!("Account {login}"))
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
                .on_click(cx.listener(move |this, _, _, cx| this.switch_account(id, cx)))
                .child(format!("@{login}"))
        }));
        Some(hstack(12.).items_center().child(div().text_color(color(p.fg_muted)).child("Account")).child(pills))
    }
}

/// Outbox display label. Never includes an email address.
fn outbox_label(change: &AccountChange) -> (String, Option<&str>) {
    match change {
        AccountChange::AddEmail { email } => ("Add email".into(), Some(email.as_str())),
        AccountChange::DeleteEmail { email } => ("Delete email".into(), Some(email.as_str())),
        AccountChange::SetEmailVisibility { .. } => ("Change primary email visibility".into(), None),
        AccountChange::AddSshKey { title, .. } => (format!("Add SSH key {title}"), None),
        AccountChange::DeleteSshKey { .. } => ("Delete SSH key".into(), None),
        AccountChange::AddSigningKey { title, .. } => (format!("Add signing key {title}"), None),
        AccountChange::DeleteSigningKey { .. } => ("Delete signing key".into(), None),
        AccountChange::AddGpgKey { .. } => ("Add GPG key".into(), None),
        AccountChange::DeleteGpgKey { .. } => ("Delete GPG key".into(), None),
        AccountChange::BlockUser { login } => (format!("Block @{login}"), None),
        AccountChange::UnblockUser { login } => (format!("Unblock @{login}"), None),
    }
}

/// One-sentence permission card shown inside a section whose scope is missing.
pub(super) fn scope_prompt(id: &'static str, account: u64, scope: &'static str, cx: &App) -> Div {
    let p = cx.palette();
    let sentence = format!("Sign in again so Oxel can {}.", scopes::meanings(&[scope]));
    let btn = Button::new(id).primary().small().label("Sign in again").on_click(move |_, window, cx| {
        window.dispatch_action(
            Box::new(SignInAgain { account: Some(account), add: vec![scope.into()], ..Default::default() }),
            cx,
        );
    });
    card(12., p.bg_muted, p.border_default, hstack(12.))
        .items_center()
        .justify_between()
        .child(
            hstack(8.)
                .flex_1()
                .min_w_0()
                .child(octicon(Octicon::Lock, p.fg_muted).flex_none())
                .child(div().flex_1().min_w_0().text_color(color(p.fg_default)).child(sentence)),
        )
        .child(btn)
}

/// Loading or failure placeholder when a section has no cached data yet.
pub(super) fn section_status(id: &'static str, state: &PageState, want: Want, cx: &mut Context<Account>) -> Div {
    let p = cx.palette();
    if state.loading {
        return hstack(8.)
            .py(px(8.))
            .child(Spinner::new())
            .child(div().text_color(color(p.fg_muted)).child("Loading…"));
    }
    if let Some(err) = &state.error {
        let retry = Button::new(id).small().label("Try again").on_click(cx.listener(move |this, _, _, cx| {
            this.want(want.clone(), 0, cx);
        }));
        return card(10., p.bg_danger_muted, p.border_danger_muted, hstack(12.))
            .justify_between()
            .child(div().flex_1().min_w_0().text_color(color(p.fg_danger)).child(refused::why(err)))
            .child(retry);
    }
    hstack(8.).py(px(8.)).child(Spinner::new()).child(div().text_color(color(p.fg_muted)).child("Loading…"))
}

/// Formats `last_used` for display and delete confirmations.
pub(super) fn last_used_words(last_used: Option<&str>) -> String {
    match last_used {
        Some(at) if !at.is_empty() => format!("Last used {}", time::ago(at, time::now())),
        // Not "never": on that somebody might delete a key that is in use.
        _ => "GitHub doesn't say when it was last used".into(),
    }
}

impl Render for Account {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.account == 0 {
            let p = cx.palette();
            let empty = card(
                16.,
                p.bg_muted,
                p.border_default,
                div().text_color(color(p.fg_muted)).child("Sign in to manage your GitHub account."),
            );
            return page("account-settings", [empty], cx);
        }

        let mut groups = Vec::new();
        if let Some(chooser) = self.account_chooser(cx) {
            groups.push(chooser);
        }
        if let Some(banners) = refused::banners(&self.failed, cx) {
            groups.push(banners);
        }
        groups.push(self.emails_section(cx));
        groups.push(self.ssh_keys_section(cx));
        groups.push(self.signing_keys_section(cx));
        groups.push(self.gpg_keys_section(cx));
        groups.push(self.blocks_section(cx));
        page("account-settings", groups, cx)
    }
}
