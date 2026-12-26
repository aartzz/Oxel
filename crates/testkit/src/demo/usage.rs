//! Demo GitHub REST handlers for account billing usage: two months of content (running month and
//! previous month) across Actions, Packages, Codespaces, Git LFS and Copilot premium requests.

use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

fn current_utc_year_month() -> (i32, u32) {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year as i32, month as u32)
}

fn prev_month((year, month): (i32, u32)) -> (i32, u32) {
    if month <= 1 { (year - 1, 12) } else { (year, month - 1) }
}

fn query_int(query: &str, name: &str) -> Option<i32> {
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k == name).then(|| v.parse().ok()).flatten()
    })
}

pub(crate) fn handle(method: &str, segs: &[&str], query: &str) -> Option<(u16, Value)> {
    if method != "GET" {
        return None;
    }
    let (username, is_premium) = match segs {
        ["users", username, "settings", "billing", "usage", "summary"] => (*username, false),
        ["users", username, "settings", "billing", "premium_request", "usage"] => (*username, true),
        _ => return None,
    };

    if username.eq_ignore_ascii_case("legacy-user") {
        return Some((404, json!({ "message": "Not Found" })));
    }

    let now = current_utc_year_month();
    let prev = prev_month(now);
    let year = query_int(query, "year").unwrap_or(now.0);
    let month = query_int(query, "month").and_then(|m| u32::try_from(m).ok()).unwrap_or(now.1);
    let asked = (year, month);

    if is_premium {
        let items = if asked == now {
            json!([
                {
                    "product": "copilot",
                    "sku": "Copilot Premium Request",
                    "model": "Claude Sonnet 4",
                    "unitType": "requests",
                    "pricePerUnit": 0.04,
                    "grossQuantity": 180,
                    "grossAmount": 7.20,
                    "discountQuantity": 150,
                    "discountAmount": 6.00,
                    "netQuantity": 30,
                    "netAmount": 1.20
                },
                {
                    "product": "copilot",
                    "sku": "Copilot Premium Request",
                    "model": "GPT-4.1",
                    "unitType": "requests",
                    "pricePerUnit": 0.04,
                    "grossQuantity": 45,
                    "grossAmount": 1.80,
                    "discountQuantity": 45,
                    "discountAmount": 1.80,
                    "netQuantity": 0,
                    "netAmount": 0.0
                }
            ])
        } else if asked == prev {
            json!([
                {
                    "product": "copilot",
                    "sku": "Copilot Premium Request",
                    "model": "Claude Sonnet 4",
                    "unit_type": "requests",
                    "price_per_unit": 0.04,
                    "gross_quantity": 95,
                    "gross_amount": 3.80,
                    "discount_quantity": 95,
                    "discount_amount": 3.80,
                    "net_quantity": 0,
                    "net_amount": 0.0
                },
                {
                    "product": "copilot",
                    "sku": "Copilot Premium Request",
                    "model": "o3-mini",
                    "unit_type": "requests",
                    "price_per_unit": 0.04,
                    "gross_quantity": 12,
                    "gross_amount": 0.48,
                    "discount_quantity": 10,
                    "discount_amount": 0.40,
                    "net_quantity": 2,
                    "net_amount": 0.08
                }
            ])
        } else {
            json!([])
        };
        return Some((
            200,
            json!({
                "timePeriod": { "year": year, "month": month },
                "user": username,
                "usageItems": items,
            }),
        ));
    }

    let items = if asked == now {
        json!([
            {
                "product": "actions",
                "sku": "Actions Linux",
                "unitType": "minutes",
                "pricePerUnit": 0.008,
                "grossQuantity": 1420,
                "grossAmount": 11.36,
                "discountQuantity": 1420,
                "discountAmount": 11.36,
                "netQuantity": 0,
                "netAmount": 0.0
            },
            {
                "product": "actions",
                "sku": "Actions Storage",
                "unitType": "GB-hours",
                "pricePerUnit": 0.00033,
                "grossQuantity": 180.5,
                "grossAmount": 0.06,
                "discountQuantity": 150.0,
                "discountAmount": 0.05,
                "netQuantity": 30.5,
                "netAmount": 0.01
            },
            {
                "product": "packages",
                "sku": "Packages storage",
                "unitType": "GB",
                "pricePerUnit": 0.25,
                "grossQuantity": 1.2,
                "grossAmount": 0.30,
                "discountQuantity": 1.2,
                "discountAmount": 0.30,
                "netQuantity": 0,
                "netAmount": 0.0
            },
            {
                "product": "codespaces",
                "sku": "Codespaces Linux 4-core",
                "unitType": "hours",
                "pricePerUnit": 0.36,
                "grossQuantity": 18.5,
                "grossAmount": 6.66,
                "discountQuantity": 12.0,
                "discountAmount": 4.32,
                "netQuantity": 6.5,
                "netAmount": 2.34
            },
            {
                "product": "git_lfs",
                "sku": "Git LFS bandwidth",
                "unitType": "GB",
                "pricePerUnit": 0.0875,
                "grossQuantity": 0.5,
                "grossAmount": 0.04,
                "discountQuantity": 0.5,
                "discountAmount": 0.04,
                "netQuantity": 0,
                "netAmount": 0.0
            }
        ])
    } else if asked == prev {
        json!([
            {
                "product": "actions",
                "sku": "Actions Linux",
                "unit_type": "minutes",
                "price_per_unit": 0.008,
                "gross_quantity": 860,
                "gross_amount": 6.88,
                "discount_quantity": 860,
                "discount_amount": 6.88,
                "net_quantity": 0,
                "net_amount": 0.0
            },
            {
                "product": "actions",
                "sku": "Actions Storage",
                "unit_type": "GB-hours",
                "price_per_unit": 0.00033,
                "gross_quantity": 12,
                "gross_amount": 0.004,
                "discount_quantity": 0,
                "discount_amount": 0.0,
                "net_quantity": 12,
                "net_amount": 0.004
            },
            {
                "product": "codespaces",
                "sku": "Codespaces Linux 2-core",
                "unit_type": "hours",
                "price_per_unit": 0.18,
                "gross_quantity": 8,
                "gross_amount": 1.44,
                "discount_quantity": 8,
                "discount_amount": 1.44,
                "net_quantity": 0,
                "net_amount": 0.0
            }
        ])
    } else {
        json!([])
    };

    Some((
        200,
        json!({
            "timePeriod": { "year": year, "month": month },
            "user": username,
            "usageItems": items,
        }),
    ))
}
