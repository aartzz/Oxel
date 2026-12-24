use crate::models::null_default;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum Value {
    One(String),
    Many(Vec<String>),
    #[default]
    None,
}

impl Value {
    pub fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Many(a), Self::Many(b)) => {
                let (mut a, mut b) = (a.clone(), b.clone());
                a.sort_unstable();
                b.sort_unstable();
                a == b
            }
            _ => self == other,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Property {
    #[serde(deserialize_with = "null_default")]
    pub property_name: String,
    #[serde(deserialize_with = "null_default")]
    pub value_type: String,
    #[serde(deserialize_with = "null_default")]
    pub required: bool,
    pub default_value: Value,
    pub description: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub allowed_values: Vec<String>,
    pub values_editable_by: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct PropertyValue {
    #[serde(deserialize_with = "null_default")]
    pub property_name: String,
    pub value: Value,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_and_nullable_fields() {
        let p: Property = serde_json::from_str(
            r#"{"property_name":null,"required":null,"value_type":"future",
            "description":null,"default_value":null,"allowed_values":null,"values_editable_by":null}"#,
        )
        .unwrap();
        assert_eq!(p, Property { value_type: "future".into(), ..Default::default() });
        for input in ["{}", r#"{"property_name":null,"value":null}"#] {
            assert_eq!(serde_json::from_str::<PropertyValue>(input).unwrap(), PropertyValue::default());
        }
    }

    #[test]
    fn wire_values() {
        for input in [r#""true""#, r#"["a","b"]"#, "null"] {
            let value: Value = serde_json::from_str(input).unwrap();
            assert_eq!(serde_json::to_string(&value).unwrap(), input);
        }
    }
}
