//! Catalog-independent sign meanings. Keep qualifiers with the rule they
//! constrain, so a wet-weather limit never becomes an unconditional limit.
use super::*;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SignRule {
    Speed {
        class: Option<String>,
        value: Option<f64>,
        unit: Option<String>,
    },
    Lane {
        class: Option<String>,
    },
    Priority {
        class: Option<String>,
    },
    Prohibited {
        users: Vec<SignUser>,
    },
    Warning,
    Routing,
    StreetName,
    Parking,
    Tourist,
    Time {
        class: Option<String>,
        value: Option<f64>,
    },
    Allows {
        users: Vec<SignUser>,
    },
    Prohibits {
        users: Vec<SignUser>,
    },
    Distance {
        class: Option<String>,
        value: Option<f64>,
        unit: Option<String>,
    },
    Environment {
        class: Option<String>,
    },
    Explanatory,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignUser {
    Animal,
    Person(String),
    Vehicle(String),
}
