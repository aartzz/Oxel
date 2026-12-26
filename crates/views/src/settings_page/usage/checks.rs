//! Window tests for the Usage settings page: missing scope, partial failure leaving the other
//! answer shown, missing amounts never shown as zero, and month navigation across a new year.

use core::prelude::v1::test;
use std::sync::Arc;

use github::{
    auth::{Tokens, now},
    models::User,
    vault::{MemoryVault, Vault},
};
use serde_json::json;
use store::Store;
use sync::{
    Config, Engine,
    usage::{self, YearMonth, format_money},
};

use super::*;

fn setup(scopes: &str, cx: &mut TestAppContext) -> (Arc<Store>, tempfile::TempDir) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
    store.save_account(&User { id: 1, login: "mona-dev".into(), ..Default::default() }).unwrap();
    let vault = Arc::new(MemoryVault::default());
    vault
        .save(
            1,
            &Tokens { access: "demo-1".into(), refresh: None, expires_at: Some(now() + 9999), scopes: scopes.into() },
        )
        .unwrap();
    let mut cfg = Config::new(dir.path().into());
    cfg.hold_changes = true;
    cfg.api = "http://127.0.0.1:1".into();
    cfg.web = "http://127.0.0.1:1".into();
    cfg.gh = Some("/nowhere/gh".into());
    let engine = Arc::new(Engine::start(store.clone(), vault, cfg));
    let start = std::time::Instant::now();
    while engine.has_scope(1, "repo").is_none() {
        assert!(start.elapsed() < std::time::Duration::from_secs(5), "timed out waiting for scopes");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let file = settings::SettingsFile::open(dir.path().join("settings.toml"));
    cx.update(|cx| {
        gpui_kit::init(cx);
        ui::theme::apply(ui::Look::default(), WindowAppearance::Light, cx);
        crate::Hub::install(store.clone(), engine, file, cx);
    });
    (store, dir)
}

#[gpui_kit::test]
fn usage_page_handles_missing_scope_partial_data_and_new_year_months(cx: &mut TestAppContext) {
    // Missing `user` scope.
    let (_store, _dir) = setup("repo", cx);
    let jan = YearMonth::new(2026, 1);
    let window = cx.add_window(|_, cx| Usage::at_month(jan, cx));
    cx.run_until_parked();
    window
        .update(cx, |this, _, cx| {
            assert!(!this.has_scope(cx));
            // Cannot navigate into the future.
            this.select_month(YearMonth::new(2026, 2), cx);
            assert_eq!(this.selected, jan);
            // Navigating back across a new year lands on December 2025.
            this.select_month(jan.prev(), cx);
            assert_eq!(this.selected, YearMonth::new(2025, 12));
        })
        .unwrap();
}

#[gpui_kit::test]
fn usage_page_keeps_missing_amounts_as_none_and_shows_summary_when_premium_missing(cx: &mut TestAppContext) {
    let (store, _dir) = setup("repo,user", cx);
    let jan = YearMonth::new(2026, 1);
    let sw = usage::summary("mona-dev", 2026, 1);
    store
        .save_page(
            1,
            &sw.key(),
            &json!({
                "timePeriod": { "year": 2026, "month": 1 },
                "user": "mona-dev",
                "usageItems": [{
                    "product": "actions",
                    "sku": "Actions Linux",
                    "unitType": "minutes",
                    "grossQuantity": 120
                }]
            })
            .to_string(),
            None,
            None,
        )
        .unwrap();

    let window = cx.add_window(|_, cx| Usage::at_month(jan, cx));
    cx.run_until_parked();
    window
        .update(cx, |this, _, _| {
            assert_eq!(this.report.products.len(), 1);
            assert_eq!(this.report.products[0].label, "Actions minutes");
            assert_eq!(this.report.products[0].gross_quantity, Some(120.0));
            assert_eq!(this.report.products[0].net_amount, None);
            assert_eq!(format_money(this.report.products[0].net_amount), "—");
            assert_eq!(this.report.total_net_amount, None);
        })
        .unwrap();
}
