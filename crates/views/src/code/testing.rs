//! A cache and an engine that reach nothing, for tests of pages.

use std::sync::Arc;

use gpui_kit::*;

pub fn install(dir: &std::path::Path, cx: &mut TestAppContext) {
    let store = Arc::new(store::Store::open(&dir.join("oxel.db")).unwrap());
    let ana = github::models::User { id: 1, login: "ana".into(), ..Default::default() };
    store.save_account(&ana).unwrap();
    start(store, dir, cx);
}

/// The same with a store that a test filled.
pub fn start(store: Arc<store::Store>, dir: &std::path::Path, cx: &mut TestAppContext) {
    // The engine wakes the page from its own threads: when it polls the inbox, or a fetch fails. Without this
    // a test fails now and then with "Detected activity on thread".
    cx.executor().allow_parking();
    let mut config = sync::Config::new(dir.into());
    (config.web, config.api) = ("http://127.0.0.1:1".into(), "http://127.0.0.1:1".into());
    config.gh = Some("/nowhere/gh".into());
    let vault = Arc::new(github::vault::MemoryVault::default());
    let engine = Arc::new(sync::Engine::start(store.clone(), vault, config));
    cx.update(|cx| {
        gpui_kit::init(cx);
        ui::theme::apply(ui::Look::default(), WindowAppearance::Light, cx);
        crate::Hub::install(store, engine, settings::SettingsFile::open(dir.join("settings.toml")), cx);
    });
}
