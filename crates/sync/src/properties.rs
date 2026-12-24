use github::{
    ApiError, Client, Method,
    properties::{PropertyValue, Value},
};
use serde_json::json;

use crate::Want;

fn path(repo: &str) -> String {
    format!("/repos/{repo}/properties/values")
}

pub fn values(repo: &str) -> Want {
    Want::One(path(repo))
}

pub fn schema(org: &str) -> Want {
    Want::One(format!("/orgs/{org}/properties/schema"))
}

#[derive(Debug, Clone, PartialEq)]
pub struct PropertyChange {
    pub changes: Vec<(String, Value, Value)>,
}

impl PropertyChange {
    pub(crate) fn send(&self, client: &Client, repo: &str) -> Result<(), ApiError> {
        let path = path(repo);
        let current: Vec<PropertyValue> = client.get(&path)?;
        let properties = self.checked(&current)?;
        if !properties.is_empty() {
            client.write(Method::PATCH, &path, Some(&json!({"properties":properties})))?;
        }
        Ok(())
    }

    fn checked(&self, current: &[PropertyValue]) -> Result<Vec<PropertyValue>, ApiError> {
        let mut properties = Vec::new();
        for (name, before, after) in &self.changes {
            if before.same(after) {
                continue;
            }
            let now = current.iter().find(|p| p.property_name == *name).map_or(&Value::None, |p| &p.value);
            if !before.same(now) {
                let message = format!("somebody changed {name} meanwhile, so nothing was saved");
                return Err(ApiError::Status { status: 0, message });
            }
            properties.push(PropertyValue { property_name: name.clone(), value: after.clone() });
        }
        Ok(properties)
    }

    pub(crate) fn touches(&self, repo: &str) -> Vec<Want> {
        vec![values(repo)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_only_the_touched_values_before_writing() {
        let old = Value::Many(vec!["Mac".into(), "Linux".into()]);
        let reversed = Value::Many(vec!["Linux".into(), "Mac".into()]);
        let current = [PropertyValue { property_name: "platforms".into(), value: reversed.clone() }];
        let change = PropertyChange {
            changes: vec![("platforms".into(), old.clone(), Value::None), ("other".into(), old, reversed)],
        };
        let patch = change.checked(&current).unwrap();
        assert_eq!(json!(patch), json!([{"property_name":"platforms","value":null}]));
        assert!(matches!(change.checked(&[]), Err(ApiError::Status { status: 0, .. })));
    }
}
