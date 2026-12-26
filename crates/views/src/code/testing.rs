//! A cache and an engine that reach nothing, for tests of pages.

use std::sync::Arc;

use gpui_kit::*;

pub fn install(dir: &std::path::Path, cx: &mut TestAppContext) {
    let store = Arc::new(store::Store::open(&dir.join("oxel.db")).unwrap());
    let ana = github::models::User { id: 1, login: "ana".into(), ..Default::default() };
    store.save_account(&ana).unwrap();
    start(store, dir, cx);
}

/// The same with a store that a test filled. Changes stay in the outbox as they are queued: an attempt that can't
/// reach GitHub sets the entry back to waiting, at a moment that a test can't know.
pub fn start(store: Arc<store::Store>, dir: &std::path::Path, cx: &mut TestAppContext) {
    start_at(None, store, dir, cx);
}

/// Signed in to the demo GitHub as `mona-dev`, for tests of what a page sends.
pub fn demo(dir: &std::path::Path, cx: &mut TestAppContext) -> testkit::FakeGitHub {
    let github = testkit::FakeGitHub::start();
    testkit::demo::install(&github);
    let store = Arc::new(store::Store::open(&dir.join("oxel.db")).unwrap());
    let mona = github::models::User { id: 1, login: "mona-dev".into(), ..Default::default() };
    store.save_account(&mona).unwrap();
    start_at(Some(github.url()), store, dir, cx);
    github
}

/// Lets the page and the engine's threads work until `done`.
pub fn until(cx: &mut TestAppContext, what: &str, mut done: impl FnMut(&mut TestAppContext) -> bool) {
    for _ in 0..500 {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("waited too long for {what}");
}

fn start_at(github: Option<String>, store: Arc<store::Store>, dir: &std::path::Path, cx: &mut TestAppContext) {
    // The engine wakes the page from its own threads: when it polls the inbox, or a fetch fails. Without this
    // a test fails now and then with "Detected activity on thread".
    cx.executor().allow_parking();
    let mut config = sync::Config::new(dir.into());
    config.hold_changes = github.is_none();
    let address = github.unwrap_or("http://127.0.0.1:1".into());
    (config.web, config.api) = (address.clone(), address);
    config.gh = Some("/nowhere/gh".into());
    let vault = Arc::new(github::vault::MemoryVault::default());
    let expires_at = Some(github::auth::now() + 9999);
    let token = github::auth::Tokens { access: "demo-1".into(), refresh: None, expires_at, scopes: String::new() };
    if store.accounts().unwrap().iter().any(|account| account.login == "mona-dev") {
        github::vault::Vault::save(&*vault, 1, &token).unwrap();
    }
    let engine = Arc::new(sync::Engine::start(store.clone(), vault, config));
    cx.update(|cx| {
        gpui_kit::init(cx);
        ui::theme::apply(ui::Look::default(), WindowAppearance::Light, cx);
        crate::Hub::install(store, engine, settings::SettingsFile::open(dir.join("settings.toml")), cx);
    });
}

/// A page in a window that can show dialogs and notifications, as in the app.
pub struct Opened<V> {
    window: AnyWindowHandle,
    page: Entity<V>,
}

impl<V: Render> Opened<V> {
    pub fn new(cx: &mut TestAppContext, build: impl FnOnce(&mut Window, &mut Context<V>) -> V + 'static) -> Self {
        let opening = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| cx.new(|cx| build(window, cx)))
        });
        let opened = cx.foreground_executor().block_test(opening);
        let (window, page) = opened.unwrap();
        Self { window, page }
    }

    pub fn update<R>(
        &self,
        cx: &mut TestAppContext,
        change: impl FnOnce(&mut V, &mut Window, &mut Context<V>) -> R,
    ) -> R {
        self.window.update(cx, |_, window, cx| self.page.update(cx, |page, cx| change(page, window, cx))).unwrap()
    }

    /// Does something that updates the page by itself.
    pub fn run(&self, cx: &mut TestAppContext, action: &crate::PageAction) {
        self.window.update(cx, |_, window, cx| (action.run)(window, cx)).unwrap();
        cx.run_until_parked();
    }

    /// Whether a dialog is open.
    pub fn asks(&self, cx: &mut TestAppContext) -> bool {
        self.window.update(cx, |_, window, cx| ui::WindowExt::has_active_dialog(window, cx)).unwrap()
    }

    /// Presses keys, one after the other, as `simulate_keystrokes` takes them.
    pub fn keys(&self, cx: &mut TestAppContext, keys: &'static str) {
        for key in keys.split(' ') {
            cx.simulate_keystrokes(self.window, key);
            // A button is only pressed once the key comes up again.
            let keystroke = Keystroke::parse(key).unwrap();
            VisualTestContext::from_window(self.window, cx).simulate_event(KeyUpEvent { keystroke });
            cx.executor().advance_clock(std::time::Duration::from_millis(500));
            cx.run_until_parked();
        }
    }
}
