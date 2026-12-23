//! What every page shares: the store, the sync engine, and a way to open other pages.

use std::sync::Arc;

use gpui_kit::{prelude::*, *};
use settings::{Settings, SettingsFile};
use store::{Account, Change, Store};
use sync::Engine;
use ui::{ActiveLook, color};

use crate::route::{Place, Route};

pub struct Hub {
    pub store: Arc<Store>,
    pub engine: Arc<Engine>,
    pub settings: Settings,
    /// What is wrong with the settings file, in words for the user.
    pub settings_problems: Vec<String>,
    pub settings_file: SettingsFile,
    /// Signed-in accounts, in the user's order.
    pub accounts: Vec<Account>,
    /// The account whose inbox shows. `None` shows all of them.
    pub scope: Option<u64>,
}

/// Something wants another page.
#[derive(Debug, Clone)]
pub struct Open {
    pub place: Place,
    /// Cmd-click: open the tab, but stay here.
    pub background: bool,
}

/// The settings file changed, here or in an editor.
pub struct SettingsChanged;

impl EventEmitter<SettingsChanged> for Hub {}
impl EventEmitter<Change> for Hub {}
impl EventEmitter<Open> for Hub {}

struct Shared(Entity<Hub>);
impl Global for Shared {}

pub fn hub(cx: &App) -> &Entity<Hub> {
    &cx.global::<Shared>().0
}

impl Hub {
    pub fn install(store: Arc<Store>, engine: Arc<Engine>, settings_file: SettingsFile, cx: &mut App) -> Entity<Self> {
        let accounts = store.accounts().unwrap_or_default();
        let changes = store.changes();
        let hub = cx.new(|_| {
            let mut hub = Self {
                store,
                engine,
                settings: Settings::default(),
                settings_problems: vec![],
                settings_file,
                accounts,
                scope: None,
            };
            hub.reload_settings();
            hub
        });
        cx.set_global(Shared(hub.clone()));
        cx.spawn({
            let hub = hub.downgrade();
            async move |cx| {
                while let Ok(first) = changes.recv().await {
                    // Sync writes in bursts. Handle what piled up in one go, each change once.
                    let mut batch = vec![first];
                    while let Ok(more) = changes.try_recv() {
                        if !batch.contains(&more) {
                            batch.push(more);
                        }
                    }
                    let alive = hub.update(cx, |hub, cx| {
                        for change in batch {
                            if change == Change::Accounts {
                                hub.reload_accounts();
                            }
                            cx.emit(change);
                        }
                        cx.notify();
                    });
                    if alive.is_err() {
                        return;
                    }
                }
            }
        })
        .detach();
        hub
    }

    pub fn reload_settings(&mut self) {
        let (settings, problems) = self.settings_file.current();
        self.settings = settings;
        self.settings_problems = problems.iter().map(|p| format!("Line {}: {}", p.line, p.message)).collect();
    }

    /// Changes one value in the settings file. Everything follows from the file, so an edit
    /// made here and one made in an editor work the same.
    pub fn set(&mut self, key: &[&str], value: impl Into<settings::Value>, cx: &mut Context<Self>) {
        match self.settings_file.edit(key, value) {
            Ok(()) => self.reload_settings(),
            Err(e) => self.settings_problems = vec![e.to_string()],
        }
        cx.emit(SettingsChanged);
        cx.notify();
    }

    fn reload_accounts(&mut self) {
        self.accounts = self.store.accounts().unwrap_or_default();
        if self.scope.is_some_and(|s| !self.accounts.iter().any(|a| a.id == s)) {
            self.scope = None;
        }
    }

    /// The account to act as where only one makes sense.
    pub fn main_account(&self) -> Option<&Account> {
        self.accounts.iter().find(|a| Some(a.id) == self.scope).or(self.accounts.first())
    }

    pub fn account(&self, id: u64) -> Option<&Account> {
        self.accounts.iter().find(|a| a.id == id)
    }

    pub fn open(&self, account: u64, route: Route, background: bool, cx: &mut Context<Self>) {
        cx.emit(Open { place: Place { account, route }, background });
    }
}

/// Opens a link from a comment: here if Oxel has a page for it, else in the browser.
pub fn open_link(account: u64, url: &str, background: bool, cx: &mut App) {
    if let Some(route) = Route::from_url(url) {
        hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, background, cx));
    } else if ["https://", "http://", "mailto:"].iter().any(|scheme| url.starts_with(scheme)) {
        cx.open_url(url);
    }
}

/// A round picture of someone. A plain circle until it has loaded.
pub fn avatar(account: u64, url: &str, size: f32, cx: &App) -> AnyElement {
    let base = div().size(px(size)).flex_none().rounded_full().overflow_hidden();
    let p = cx.palette();
    let placeholder = |d: Div| d.bg(color(p.bg_neutral_muted)).into_any_element();
    if url.is_empty() {
        return placeholder(base);
    }
    // Twice the size, for sharp edges on a Retina display.
    let url = format!("{url}{}s={}", if url.contains('?') { '&' } else { '?' }, (size * 2.) as u32);
    match hub(cx).read(cx).engine.image(account, &url) {
        Some(picture) => base.child(img(picture.file).size_full().rounded_full()).into_any_element(),
        None => placeholder(base),
    }
}
