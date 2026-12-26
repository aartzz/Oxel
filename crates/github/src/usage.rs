//! Billing usage models from GitHub's REST API:
//! `GET /users/{username}/settings/billing/usage/summary` and
//! `GET /users/{username}/settings/billing/premium_request/usage`.
//!
//! Accepts both camelCase and snake_case keys, and keeps every amount and quantity as `Option`
//! so a missing or null value is never conflated with zero or free.

use serde::{Deserialize, Deserializer, Serialize};

fn or_default<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(from: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(from)?.unwrap_or_default())
}

/// Reporting period returned by GitHub's billing usage endpoints.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TimePeriod {
    pub year: Option<i32>,
    pub month: Option<u32>,
    pub day: Option<u32>,
}

/// Response from `/users/{username}/settings/billing/usage/summary` and
/// `/users/{username}/settings/billing/premium_request/usage`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UsageAnswer {
    #[serde(alias = "timePeriod")]
    pub time_period: Option<TimePeriod>,
    pub user: Option<String>,
    #[serde(alias = "usageItems", deserialize_with = "or_default")]
    pub usage_items: Vec<UsageItem>,
}

/// One usage line item. Amounts are in US dollars. Every field may be absent or null.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UsageItem {
    pub product: Option<String>,
    pub sku: Option<String>,
    pub model: Option<String>,
    #[serde(alias = "unitType")]
    pub unit_type: Option<String>,
    #[serde(alias = "pricePerUnit")]
    pub price_per_unit: Option<f64>,
    #[serde(alias = "grossQuantity")]
    pub gross_quantity: Option<f64>,
    #[serde(alias = "grossAmount")]
    pub gross_amount: Option<f64>,
    #[serde(alias = "discountQuantity")]
    pub discount_quantity: Option<f64>,
    #[serde(alias = "discountAmount")]
    pub discount_amount: Option<f64>,
    #[serde(alias = "netQuantity")]
    pub net_quantity: Option<f64>,
    #[serde(alias = "netAmount")]
    pub net_amount: Option<f64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_both_camel_case_and_snake_case_keys() {
        let camel = r#"{
            "timePeriod": {"year": 2026, "month": 12},
            "user": "mona-dev",
            "usageItems": [{
                "product": "actions",
                "sku": "Actions Linux",
                "unitType": "minutes",
                "pricePerUnit": 0.008,
                "grossQuantity": 450,
                "grossAmount": 3.6,
                "discountQuantity": 450,
                "discountAmount": 3.6,
                "netQuantity": 0,
                "netAmount": 0.0
            }]
        }"#;
        let parsed: UsageAnswer = serde_json::from_str(camel).unwrap();
        assert_eq!(parsed.time_period.as_ref().and_then(|p| p.year), Some(2026));
        assert_eq!(parsed.time_period.as_ref().and_then(|p| p.month), Some(12));
        assert_eq!(parsed.usage_items.len(), 1);
        assert_eq!(parsed.usage_items[0].gross_quantity, Some(450.0));
        assert_eq!(parsed.usage_items[0].discount_amount, Some(3.6));
        assert_eq!(parsed.usage_items[0].net_amount, Some(0.0));

        let snake = r#"{
            "time_period": {"year": 2026, "month": 11},
            "user": "mona-dev",
            "usage_items": [{
                "product": "copilot",
                "sku": "Copilot Premium Request",
                "model": "Claude Sonnet 4",
                "unit_type": "requests",
                "price_per_unit": 0.04,
                "gross_quantity": 25,
                "gross_amount": 1.0,
                "discount_quantity": 20,
                "discount_amount": 0.8,
                "net_quantity": 5,
                "net_amount": 0.2
            }]
        }"#;
        let parsed2: UsageAnswer = serde_json::from_str(snake).unwrap();
        assert_eq!(parsed2.time_period.as_ref().and_then(|p| p.month), Some(11));
        assert_eq!(parsed2.usage_items[0].model.as_deref(), Some("Claude Sonnet 4"));
        assert_eq!(parsed2.usage_items[0].unit_type.as_deref(), Some("requests"));
        assert_eq!(parsed2.usage_items[0].net_amount, Some(0.2));
    }

    #[test]
    fn missing_and_null_fields_stay_none_not_zero() {
        let partial = r#"{
            "usageItems": [
                {"product": "actions"},
                {"product": null, "grossQuantity": null, "netAmount": null}
            ]
        }"#;
        let parsed: UsageAnswer = serde_json::from_str(partial).unwrap();
        assert_eq!(parsed.usage_items.len(), 2);
        assert_eq!(parsed.usage_items[0].gross_quantity, None);
        assert_eq!(parsed.usage_items[0].net_amount, None);
        assert_eq!(parsed.usage_items[1].gross_quantity, None);
        assert_eq!(parsed.usage_items[1].net_amount, None);

        let empty_null: UsageAnswer = serde_json::from_str(r#"{"usageItems": null}"#).unwrap();
        assert!(empty_null.usage_items.is_empty());
    }
}
