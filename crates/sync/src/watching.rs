use serde::Deserialize;

use crate::Want;

pub fn mine() -> Want {
    Want::rest("/user/subscriptions?per_page=100")
}

#[derive(Deserialize, Clone, Debug)]
pub struct Watched {
    pub full_name: String,
    #[serde(default)]
    pub private: bool,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub fork: bool,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub owner: Owner,
}

#[derive(Default, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Owner {
    pub login: String,
    pub avatar_url: String,
}
