//! GitHub API client, sign-in and token storage.

pub mod access;
pub mod account;
pub mod actions;
pub mod activity;
pub mod agents;
pub mod auth;
pub mod automation;
pub mod automations;
pub mod cards;
pub mod changes;
pub mod code;
pub mod codespaces;
pub mod discussions;
pub mod editing;
pub mod feed;
pub mod find;
pub mod gists;
pub mod graph;
pub mod hooks;
pub mod http;
pub mod insights;
pub mod issue_fields;
pub mod issue_suggestions;
pub mod labels;
pub mod lists;
pub mod merge_queue;
pub mod models;
pub mod orgs;
pub mod packages;
pub mod patches;
pub mod profile;
pub mod projects;
pub mod properties;
pub mod run_graph;
pub mod scopes;
pub mod security;
pub mod session;
pub mod site;
pub mod spaces;
pub mod stacks;
pub mod star_lists;
pub mod usage;
pub mod vault;
pub mod workflow_check;
pub mod workflow_words;

pub use http::{ApiError, Client, Fetched};
pub use ureq::{
    self,
    http::{HeaderMap, HeaderName, HeaderValue, Method},
};
