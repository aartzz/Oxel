//! Account billing usage: wants, month math, grouping by product/model, and number formatting.
//!
//! Read-only. Missing amounts or quantities stay `None` and are never shown as 0 or free.

use std::collections::BTreeMap;

use github::usage::{UsageAnswer, UsageItem};

use crate::{PageState, Want, wants};

/// OAuth scope required for billing usage endpoints.
pub const SCOPE: &str = "user";

/// Refresh interval for the running month (10 minutes).
pub const CURRENT_MONTH_MAX_AGE: u64 = 10 * 60;

/// Refresh interval for a past month (once a day).
pub const PAST_MONTH_MAX_AGE: u64 = 24 * 60 * 60;

/// Maximum number of months selectable (running month plus 11 earlier months).
pub const MAX_MONTHS: usize = 12;

/// Summary of metered usage for one month (`GET /users/{username}/settings/billing/usage/summary`).
pub fn summary(username: &str, year: i32, month: u32) -> Want {
    Want::One(format!("/users/{}/settings/billing/usage/summary?year={year}&month={month}", wants::encode(username)))
}

/// Copilot premium request usage for one month (`GET /users/{username}/settings/billing/premium_request/usage`).
pub fn premium_requests(username: &str, year: i32, month: u32) -> Want {
    Want::One(format!(
        "/users/{}/settings/billing/premium_request/usage?year={year}&month={month}",
        wants::encode(username)
    ))
}

/// A calendar month (`month` in `1..=12`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct YearMonth {
    pub year: i32,
    pub month: u32,
}

impl YearMonth {
    pub fn new(year: i32, month: u32) -> Self {
        Self { year, month: month.clamp(1, 12) }
    }

    pub fn prev(self) -> Self {
        if self.month <= 1 {
            Self { year: self.year - 1, month: 12 }
        } else {
            Self { year: self.year, month: self.month - 1 }
        }
    }

    pub fn next(self) -> Self {
        if self.month >= 12 {
            Self { year: self.year + 1, month: 1 }
        } else {
            Self { year: self.year, month: self.month + 1 }
        }
    }

    /// How many months `self` is behind `other` (`0` if equal, negative if `self` is later).
    pub fn months_before(self, other: Self) -> i32 {
        (other.year - self.year) * 12 + (other.month as i32 - self.month as i32)
    }

    pub fn is_past(self, current: Self) -> bool {
        self < current
    }

    /// Cache lifetime: 10 minutes for the current month, 24 hours for past months.
    pub fn max_age(self, current: Self) -> u64 {
        if self.is_past(current) { PAST_MONTH_MAX_AGE } else { CURRENT_MONTH_MAX_AGE }
    }

    pub fn can_go_back(self, current: Self) -> bool {
        let diff = self.months_before(current);
        diff >= 0 && (diff as usize) + 1 < MAX_MONTHS
    }

    /// Never allows navigating into the future.
    pub fn can_go_forward(self, current: Self) -> bool {
        self < current
    }
}

/// Up to `count` months starting at `current` and going backward, never into the future.
pub fn recent_months(current: YearMonth, count: usize) -> Vec<YearMonth> {
    let mut out = Vec::with_capacity(count);
    let mut m = current;
    for _ in 0..count {
        out.push(m);
        m = m.prev();
    }
    out
}

/// True when GitHub answered 404 or 403 (account not on the enhanced billing platform).
pub fn is_unavailable(state: &PageState) -> bool {
    if state.needs_scope {
        return false;
    }
    let Some(err) = state.error.as_deref() else {
        return false;
    };
    err.contains("not found, or you have no access") || err.starts_with("GitHub answered 403:")
}

/// One grouped row shown on the Usage page.
#[derive(Debug, Clone, PartialEq)]
pub struct UsageRow {
    pub label: String,
    pub unit_type: Option<String>,
    pub gross_quantity: Option<f64>,
    pub discount_quantity: Option<f64>,
    pub gross_amount: Option<f64>,
    pub discount_amount: Option<f64>,
    pub net_amount: Option<f64>,
    /// Share of usage covered by included allowance (`0.0..=1.0`), or `None` if unknown.
    pub included_share: Option<f32>,
}

/// Grouped usage report for one month.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct UsageReport {
    pub products: Vec<UsageRow>,
    pub copilot_models: Vec<UsageRow>,
    /// Sum of `net_amount`, or `None` without a summary or if any amount is missing.
    pub total_net_amount: Option<f64>,
    /// Premium requests couldn't be read, and the summary doesn't have them either.
    pub total_lacks_premium: bool,
}

impl UsageReport {
    pub fn is_empty(&self) -> bool {
        self.products.is_empty() && self.copilot_models.is_empty()
    }
}

/// Builds a grouped report from the summary and Copilot premium request responses.
pub fn summarize(summary: Option<&UsageAnswer>, premium: Option<&UsageAnswer>) -> UsageReport {
    let copilot_models = premium.map(|ans| group_copilot_models(&ans.usage_items)).unwrap_or_default();
    let has_copilot_models = !copilot_models.is_empty();
    let products = summary.map(|ans| group_products(&ans.usage_items, has_copilot_models)).unwrap_or_default();

    // Without the summary a sum would leave most out. Premium requests may be in it or not: they are counted once.
    let in_summary = summary.is_some_and(|ans| ans.usage_items.iter().any(is_premium_requests));
    let extra = premium.filter(|_| !in_summary).map(|ans| ans.usage_items.as_slice()).unwrap_or_default();
    let total_net_amount =
        summary.and_then(|ans| sum_known(ans.usage_items.iter().chain(extra).map(|item| item.net_amount)));
    let total_lacks_premium = premium.is_none() && !in_summary;
    UsageReport { products, copilot_models, total_net_amount, total_lacks_premium }
}

fn product_bucket(item: &UsageItem) -> (u8, String) {
    let raw = item.product.as_deref().map(str::trim).unwrap_or_default();
    let lower = raw.to_ascii_lowercase();
    let sku_lower = item.sku.as_deref().unwrap_or_default().to_ascii_lowercase();
    let unit_lower = item.unit_type.as_deref().unwrap_or_default().to_ascii_lowercase();

    match lower.as_str() {
        "actions" => {
            if sku_lower.contains("storage") || unit_lower.contains("gigabyte") || unit_lower.contains("gb") {
                (1, "Actions storage".into())
            } else {
                (0, "Actions minutes".into())
            }
        }
        "packages" => (2, "Packages".into()),
        "codespaces" => (3, "Codespaces".into()),
        "git_lfs" | "git lfs" | "lfs" => (4, "Git LFS".into()),
        "" => (9, "Other".into()),
        _ => (5, raw.to_owned()),
    }
}

/// The part of Copilot that is also listed by model. Whatever else it costs has to stay.
fn is_premium_requests(item: &UsageItem) -> bool {
    item.product.as_deref().is_some_and(|p| p.trim().eq_ignore_ascii_case("copilot"))
        && item.sku.as_deref().is_some_and(|sku| sku.to_ascii_lowercase().contains("premium"))
}

fn group_products(items: &[UsageItem], by_model: bool) -> Vec<UsageRow> {
    let mut grouped: BTreeMap<(u8, String), Vec<&UsageItem>> = BTreeMap::new();
    for item in items {
        if by_model && is_premium_requests(item) {
            continue;
        }
        grouped.entry(product_bucket(item)).or_default().push(item);
    }
    grouped.into_iter().map(|((_, label), group)| aggregate_row(label, &group)).collect()
}

fn group_copilot_models(items: &[UsageItem]) -> Vec<UsageRow> {
    let mut grouped: BTreeMap<String, Vec<&UsageItem>> = BTreeMap::new();
    for item in items {
        let model = item
            .model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| item.sku.as_deref().map(str::trim).filter(|s| !s.is_empty()))
            .unwrap_or("Copilot premium requests")
            .to_owned();
        grouped.entry(model).or_default().push(item);
    }
    grouped.into_iter().map(|(label, group)| aggregate_row(label, &group)).collect()
}

fn aggregate_row(label: String, items: &[&UsageItem]) -> UsageRow {
    // Only combine quantities when every item in the group shares the same unit type.
    let first_unit = items.iter().find_map(|i| i.unit_type.as_deref().map(str::trim).filter(|s| !s.is_empty()));
    let same_unit = first_unit.is_some()
        && items.iter().all(|i| {
            i.unit_type
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .is_none_or(|u| u.eq_ignore_ascii_case(first_unit.unwrap_or_default()))
        });
    let unit_type = same_unit.then(|| first_unit.unwrap_or_default().to_owned());

    let gross_quantity = if same_unit { sum_known(items.iter().map(|i| i.gross_quantity)) } else { None };
    let discount_quantity = if same_unit { sum_known(items.iter().map(|i| i.discount_quantity)) } else { None };
    let gross_amount = sum_known(items.iter().map(|i| i.gross_amount));
    let discount_amount = sum_known(items.iter().map(|i| i.discount_amount));
    let net_amount = sum_known(items.iter().map(|i| i.net_amount));
    let included_share =
        included_share(gross_quantity, discount_quantity).or_else(|| included_share(gross_amount, discount_amount));

    UsageRow {
        label,
        unit_type,
        gross_quantity,
        discount_quantity,
        gross_amount,
        discount_amount,
        net_amount,
        included_share,
    }
}

/// Sums finite values, returning `None` if empty or if any value is missing/non-finite so a
/// missing value is never silently treated as zero.
fn sum_known(mut values: impl Iterator<Item = Option<f64>>) -> Option<f64> {
    let first = values.next()?;
    let mut total = first.filter(|v| v.is_finite())?;
    for v in values {
        total += v.filter(|x| x.is_finite())?;
    }
    Some(total)
}

/// Fraction of usage covered by included allowance (`discount / gross`), clamped to `0.0..=1.0`.
/// Returns `None` when either number is missing or `gross <= 0`.
pub fn included_share(gross: Option<f64>, discount: Option<f64>) -> Option<f32> {
    let g = gross.filter(|v| v.is_finite() && *v > 0.0)?;
    let d = discount.filter(|v| v.is_finite() && *v >= 0.0)?;
    Some((d / g).clamp(0.0, 1.0) as f32)
}

/// Formats a US dollar amount with two decimals and `$`, or `< $0.01` for tiny positive amounts.
/// Returns `—` when missing (never `$0.00` or `Free`).
pub fn format_money(amount: Option<f64>) -> String {
    let Some(v) = amount.filter(|v| v.is_finite()) else {
        return "—".into();
    };
    if v > 0.0 && v < 0.01 {
        return "< $0.01".into();
    }
    if v < 0.0 && v > -0.01 {
        return "-< $0.01".into();
    }
    if v < 0.0 {
        return format!("-${:.2}", -v);
    }
    format!("${v:.2}")
}

/// Formats a quantity without needless trailing decimals, plus its unit if present.
/// Returns `—` when missing (never `0`).
pub fn format_quantity(quantity: Option<f64>, unit: Option<&str>) -> String {
    let Some(v) = quantity.filter(|v| v.is_finite()) else {
        return "—".into();
    };
    let num = if (v - v.round()).abs() < 1e-6 {
        let rounded = v.round();
        let clean = if rounded == 0.0 { 0.0 } else { rounded };
        format!("{clean:.0}")
    } else {
        let s = format!("{v:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    };
    match unit.map(str::trim).filter(|u| !u.is_empty()) {
        Some(u) => format!("{num} {u}"),
        None => num,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_formatting_handles_missing_small_zero_and_normal() {
        assert_eq!(format_money(None), "—");
        assert_eq!(format_money(Some(f64::NAN)), "—");
        assert_eq!(format_money(Some(0.0)), "$0.00");
        assert_eq!(format_money(Some(0.004)), "< $0.01");
        assert_eq!(format_money(Some(0.0099)), "< $0.01");
        assert_eq!(format_money(Some(0.01)), "$0.01");
        assert_eq!(format_money(Some(12.5)), "$12.50");
        assert_eq!(format_money(Some(123.456)), "$123.46");
    }

    #[test]
    fn quantity_formatting_drops_needless_decimals_and_preserves_missing() {
        assert_eq!(format_quantity(None, Some("minutes")), "—");
        assert_eq!(format_quantity(Some(0.0), Some("minutes")), "0 minutes");
        assert_eq!(format_quantity(Some(450.0), Some("minutes")), "450 minutes");
        assert_eq!(format_quantity(Some(1.50), Some("GB-hours")), "1.5 GB-hours");
        assert_eq!(format_quantity(Some(2.25), Some("GB")), "2.25 GB");
        assert_eq!(format_quantity(Some(12.0), None), "12");
    }

    #[test]
    fn months_cross_year_boundaries_and_never_go_into_future() {
        let jan = YearMonth::new(2026, 1);
        assert_eq!(jan.prev(), YearMonth::new(2025, 12));
        assert_eq!(YearMonth::new(2025, 12).next(), jan);

        let list = recent_months(YearMonth::new(2026, 3), MAX_MONTHS);
        assert_eq!(list.len(), 12);
        assert_eq!(list[0], YearMonth::new(2026, 3));
        assert_eq!(list[2], YearMonth::new(2026, 1));
        assert_eq!(list[3], YearMonth::new(2025, 12));
        assert_eq!(list[11], YearMonth::new(2025, 4));

        assert!(!list[0].can_go_forward(list[0]));
        assert!(list[0].can_go_back(list[0]));
        assert!(list[11].can_go_forward(list[0]));
        assert!(!list[11].can_go_back(list[0]));

        assert_eq!(list[0].max_age(list[0]), CURRENT_MONTH_MAX_AGE);
        assert_eq!(list[1].max_age(list[0]), PAST_MONTH_MAX_AGE);
    }

    fn costs(product: &str, sku: &str, net_amount: f64) -> UsageItem {
        UsageItem {
            product: Some(product.into()),
            sku: Some(sku.into()),
            net_amount: Some(net_amount),
            ..Default::default()
        }
    }

    #[test]
    fn the_total_counts_everything_once() {
        let premium =
            UsageAnswer { usage_items: vec![costs("copilot", "Copilot Premium Request", 1.2)], ..Default::default() };
        let without = UsageAnswer { usage_items: vec![costs("actions", "linux", 2.0)], ..Default::default() };
        let with = UsageAnswer {
            usage_items: vec![
                costs("actions", "linux", 2.0),
                costs("copilot", "Copilot Premium Request", 1.2),
                costs("copilot", "Copilot Pro", 10.0),
            ],
            ..Default::default()
        };
        let total = |s, p| format_money(summarize(s, p).total_net_amount);
        assert_eq!(total(Some(&without), Some(&premium)), "$3.20");
        assert_eq!(total(Some(&with), Some(&premium)), "$13.20");
        // Other costs of Copilot stay in the list when the models are listed on their own.
        assert!(summarize(Some(&with), Some(&premium)).products.iter().any(|row| row.net_amount == Some(10.0)));
        // Half an answer is no total, and a total without something says so.
        assert_eq!(total(None, Some(&premium)), "—");
        assert!(summarize(Some(&without), None).total_lacks_premium);
        assert!(!summarize(Some(&with), None).total_lacks_premium);
    }

    #[test]
    fn missing_amount_or_quantity_is_never_turned_into_zero() {
        let ans = UsageAnswer {
            usage_items: vec![UsageItem {
                product: Some("actions".into()),
                sku: Some("Actions Linux".into()),
                unit_type: Some("minutes".into()),
                gross_quantity: None,
                discount_quantity: None,
                gross_amount: None,
                discount_amount: None,
                net_quantity: None,
                net_amount: None,
                ..Default::default()
            }],
            ..Default::default()
        };
        let report = summarize(Some(&ans), None);
        assert_eq!(report.products.len(), 1);
        let row = &report.products[0];
        assert_eq!(row.label, "Actions minutes");
        assert_eq!(row.gross_quantity, None);
        assert_eq!(row.net_amount, None);
        assert_eq!(row.included_share, None);
        assert_eq!(report.total_net_amount, None);
        assert_eq!(format_money(row.net_amount), "—");
        assert_eq!(format_quantity(row.gross_quantity, row.unit_type.as_deref()), "—");
    }

    #[test]
    fn included_share_handles_missing_and_clamps() {
        assert_eq!(included_share(None, Some(5.0)), None);
        assert_eq!(included_share(Some(10.0), None), None);
        assert_eq!(included_share(Some(0.0), Some(0.0)), None);
        assert_eq!(included_share(Some(100.0), Some(75.0)), Some(0.75));
        assert_eq!(included_share(Some(100.0), Some(150.0)), Some(1.0));
    }
}
