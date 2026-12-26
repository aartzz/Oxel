//! Integration tests for billing usage sync: camelCase and snake_case responses, two demo months,
//! missing fields, 404/403 unavailability, partial failure and months across a new year.

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use github::{
    auth::{Tokens, now},
    models::User,
    usage::UsageAnswer,
    vault::{MemoryVault, Vault},
};
use serde_json::json;
use store::Store;
use sync::{
    Config, Engine, Priority, Want,
    usage::{self, YearMonth, format_money, format_quantity, is_unavailable, recent_months, summarize},
};
use testkit::FakeGitHub;

struct World {
    engine: Engine,
    store: Arc<Store>,
    _github: FakeGitHub,
    _dir: tempfile::TempDir,
}

impl World {
    fn start(github: FakeGitHub, login: &str, scopes: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(MemoryVault::default());
        let tokens =
            Tokens { access: "demo-1".into(), refresh: None, expires_at: Some(now() + 9999), scopes: scopes.into() };
        vault.save(1, &tokens).unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: login.into(), ..Default::default() }).unwrap();
        let mut config = Config::new(dir.path().into());
        config.web = github.url();
        config.api = github.url();
        config.poll_every = Duration::from_millis(40);
        config.pause = Duration::from_millis(20);
        let engine = Engine::start(store.clone(), vault, config);
        Self { engine, store, _github: github, _dir: dir }
    }

    fn fetch_done(&self, want: &Want) {
        let key = want.key();
        self.engine.want(1, want.clone(), Priority::Now, 0);
        until("fetch settled", || {
            let st = self.engine.page_state(1, &key);
            !st.loading && (self.store.page(1, &key).unwrap().is_some() || st.error.is_some())
        });
    }
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10), "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

fn current_utc_month() -> YearMonth {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    YearMonth::new(year as i32, month as u32)
}

#[test]
fn demo_serves_two_months_in_both_key_spellings_and_empty_earlier_month() {
    let github = testkit::demo::start_on(0);
    let world = World::start(github, "mona-dev", "repo,user");

    let cur = current_utc_month();
    let prev = cur.prev();
    let older = prev.prev();

    // Current month (camelCase in demo).
    let sw = usage::summary("mona-dev", cur.year, cur.month);
    let pw = usage::premium_requests("mona-dev", cur.year, cur.month);
    world.fetch_done(&sw);
    world.fetch_done(&pw);
    let sum: UsageAnswer = world.store.page_as(1, &sw.key()).unwrap().unwrap();
    let prem: UsageAnswer = world.store.page_as(1, &pw.key()).unwrap().unwrap();
    let report = summarize(Some(&sum), Some(&prem));
    let labels: Vec<&str> = report.products.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(labels, vec!["Actions minutes", "Actions storage", "Packages", "Codespaces", "Git LFS"]);
    let models: Vec<&str> = report.copilot_models.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(models, vec!["Claude Sonnet 4", "GPT-4.1"]);
    assert_eq!(format_money(report.total_net_amount), "$3.55");

    // Previous month (snake_case in demo, including a < $0.01 amount).
    let sw_prev = usage::summary("mona-dev", prev.year, prev.month);
    let pw_prev = usage::premium_requests("mona-dev", prev.year, prev.month);
    world.fetch_done(&sw_prev);
    world.fetch_done(&pw_prev);
    let sum_prev: UsageAnswer = world.store.page_as(1, &sw_prev.key()).unwrap().unwrap();
    let prem_prev: UsageAnswer = world.store.page_as(1, &pw_prev.key()).unwrap().unwrap();
    let report_prev = summarize(Some(&sum_prev), Some(&prem_prev));
    let storage = report_prev.products.iter().find(|r| r.label == "Actions storage").unwrap();
    assert_eq!(format_money(storage.net_amount), "< $0.01");
    assert_eq!(format_quantity(storage.gross_quantity, storage.unit_type.as_deref()), "12 GB-hours");

    // Older month is empty.
    let sw_old = usage::summary("mona-dev", older.year, older.month);
    let pw_old = usage::premium_requests("mona-dev", older.year, older.month);
    world.fetch_done(&sw_old);
    world.fetch_done(&pw_old);
    let sum_old: UsageAnswer = world.store.page_as(1, &sw_old.key()).unwrap().unwrap();
    let prem_old: UsageAnswer = world.store.page_as(1, &pw_old.key()).unwrap().unwrap();
    let report_old = summarize(Some(&sum_old), Some(&prem_old));
    assert!(report_old.is_empty());
    assert_eq!(report_old.total_net_amount, None);
}

#[test]
fn not_available_on_404_and_403_and_partial_failure_leaves_other_answer() {
    // 404 from demo for legacy-user.
    let demo = testkit::demo::start_on(0);
    let legacy = World::start(demo, "legacy-user", "repo,user");
    let sw = usage::summary("legacy-user", 2026, 12);
    legacy.fetch_done(&sw);
    assert!(is_unavailable(&legacy.engine.page_state(1, &sw.key())));

    // FakeGitHub: 403 on summary -> unavailable; 500 on premium while summary succeeds -> partial.
    let gh = FakeGitHub::start();
    gh.add_user_with_token(1, "mona-dev", "demo-1");
    gh.set("/notifications", json!([]));
    gh.on_any(|rec| {
        if rec.path.starts_with("/users/mona-dev/settings/billing/usage/summary") {
            if rec.path.contains("month=11") {
                return Some((403, json!({ "message": "Forbidden" })));
            }
            return Some((
                200,
                json!({
                    "usage_items": [{
                        "product": "actions",
                        "sku": "Actions Linux",
                        "unit_type": "minutes",
                        "gross_quantity": 50
                        // net_amount and discount_quantity intentionally missing
                    }]
                }),
            ));
        }
        if rec.path.starts_with("/users/mona-dev/settings/billing/premium_request/usage") {
            return Some((500, json!({ "message": "Internal Server Error" })));
        }
        None
    });

    let world = World::start(gh, "mona-dev", "repo,user");
    let sw_403 = usage::summary("mona-dev", 2026, 11);
    world.fetch_done(&sw_403);
    assert!(is_unavailable(&world.engine.page_state(1, &sw_403.key())));

    // Partial: summary succeeds (with missing net_amount) while premium fails with 500.
    let sw_ok = usage::summary("mona-dev", 2026, 12);
    let pw_err = usage::premium_requests("mona-dev", 2026, 12);
    world.fetch_done(&sw_ok);
    world.fetch_done(&pw_err);
    assert!(world.engine.page_state(1, &pw_err.key()).error.is_some());
    let sum: UsageAnswer = world.store.page_as(1, &sw_ok.key()).unwrap().unwrap();
    let report = summarize(Some(&sum), None);
    assert_eq!(report.products.len(), 1);
    assert_eq!(report.products[0].gross_quantity, Some(50.0));
    assert_eq!(report.products[0].net_amount, None);
    assert_eq!(format_money(report.products[0].net_amount), "—");
    assert_eq!(report.total_net_amount, None);
}

#[test]
fn months_across_new_year_never_enter_future() {
    let jan = YearMonth::new(2026, 1);
    let months = recent_months(jan, 12);
    assert_eq!(months[0], YearMonth::new(2026, 1));
    assert_eq!(months[1], YearMonth::new(2025, 12));
    assert_eq!(months[11], YearMonth::new(2025, 2));
    assert!(!jan.can_go_forward(jan));
    assert!(months[1].can_go_forward(jan));
}
