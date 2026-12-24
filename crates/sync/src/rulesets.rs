//! Rulesets, and the older branch protection: what the rules are called, what a change means, and
//! how it's sent.
//!
//! A ruleset stays the JSON that GitHub sent. Only what somebody changes is written into it, because
//! GitHub replaces the whole ruleset, and a rule that Oxel doesn't know would be lost otherwise.

use github::{ApiError, Client, Method};
use serde_json::{Map, Value, json};

use crate::Want;

pub fn rulesets(repo: &str) -> Want {
    Want::rest(format!("/repos/{repo}/rulesets?includes_parents=true&per_page=100"))
}

pub fn ruleset(repo: &str, id: u64) -> Want {
    Want::One(format!("/repos/{repo}/rulesets/{id}"))
}

pub fn versions(repo: &str, id: u64) -> Want {
    Want::One(format!("/repos/{repo}/rulesets/{id}/history?per_page=50"))
}

pub fn version(repo: &str, id: u64, version: u64) -> Want {
    Want::One(format!("/repos/{repo}/rulesets/{id}/history/{version}"))
}

/// What GitHub checked in the last week.
pub fn suites(repo: &str) -> Want {
    Want::One(format!("/repos/{repo}/rulesets/rule-suites?time_period=week&per_page=50"))
}

/// The rules that hold for a branch. Everyone who can read the repository may ask.
pub fn branch_rules(repo: &str, branch: &str) -> Want {
    Want::rest(format!("/repos/{repo}/rules/branches/{}?per_page=100", encoded(branch)))
}

fn encoded(name: &str) -> String {
    let mut out = String::new();
    for byte in name.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

const PROTECTIONS: &str = "query($owner: String!, $name: String!) { repository(owner: $owner, name: $name) { \
    branchProtectionRules(first: 100) { nodes { id pattern matchingRefs(first: 20) { totalCount nodes { name } } \
    requiresApprovingReviews requiredApprovingReviewCount dismissesStaleReviews requiresCodeOwnerReviews \
    requireLastPushApproval requiresConversationResolution requiresStatusChecks requiresStrictStatusChecks \
    requiredStatusCheckContexts requiresCommitSignatures requiresLinearHistory requiresDeployments \
    requiredDeploymentEnvironments lockBranch lockAllowsFetchAndMerge isAdminEnforced restrictsPushes blocksCreations \
    allowsForcePushes allowsDeletions } } } }";

/// The older rules, with their patterns.
pub fn protections(repo: &str) -> Want {
    let (owner, name) = repo.split_once('/').unwrap_or_default();
    Want::Graph {
        name: "branch-protections".into(),
        query: PROTECTIONS.into(),
        variables: json!({ "owner": owner, "name": name }).to_string(),
    }
}

const UPDATE_RULE: &str = "query($owner: String!, $name: String!, $ref: String!) { \
    repository(owner: $owner, name: $name) { ref(qualifiedName: $ref) { refUpdateRule { \
    pattern viewerCanPush allowsForcePushes allowsDeletions blocksCreations \
    requiredApprovingReviewCount requiresCodeOwnerReviews requiresConversationResolution \
    requiresLinearHistory requiresSignatures requiredStatusCheckContexts } } } }";

/// What the older kind of protection asks of a branch, as everyone may see it.
pub fn update_rule(repo: &str, branch: &str) -> Want {
    let (owner, name) = repo.split_once('/').unwrap_or_default();
    Want::Graph {
        name: "ref-update-rule".into(),
        query: UPDATE_RULE.into(),
        variables: json!({ "owner": owner, "name": name, "ref": format!("refs/heads/{branch}") }).to_string(),
    }
}

// ---- The rules ----

/// What a bigger value, or a switch that is on, does to a rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum More {
    Stricter,
    Looser,
    Neither,
}

type Words = &'static [(&'static str, &'static str)];

/// How a field is filled in.
#[derive(Debug, Clone, Copy)]
pub enum Kind {
    Switch,
    Number(u64, u64),
    Pick(Words),
    /// Several of these.
    Some(Words),
    Text,
    /// A list of texts.
    Names,
    /// A list of objects that are told apart by this key. New ones start as the JSON beside it.
    Keyed(&'static str, &'static str),
}

pub struct Field {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: Kind,
    pub more: More,
}

pub struct RuleKind {
    pub id: &'static str,
    pub name: &'static str,
    /// What it means for somebody who pushes.
    pub says: &'static str,
    /// "branch", "tag" or "push": the rulesets that can have it.
    pub targets: &'static [&'static str],
    pub fields: &'static [Field],
    /// The parameters of a new one, as JSON. Empty if it has none.
    pub fresh: &'static str,
}

const fn field(id: &'static str, name: &'static str, kind: Kind, more: More) -> Field {
    Field { id, name, kind, more }
}

const REFS: &[&str] = &["branch", "tag"];
const BRANCH: &[&str] = &["branch"];
const PUSH: &[&str] = &["push"];
const METHODS: Words = &[("merge", "Merge commit"), ("squash", "Squash"), ("rebase", "Rebase")];
const QUEUE_METHODS: Words = &[("MERGE", "Merge commit"), ("SQUASH", "Squash"), ("REBASE", "Rebase")];
const GROUPING: Words =
    &[("ALLGREEN", "Every pull request has to pass"), ("HEADGREEN", "Only the last of a group has to pass")];
const OPERATORS: Words = &[
    ("starts_with", "Starts with"),
    ("ends_with", "Ends with"),
    ("contains", "Contains"),
    ("regex", "Matches the regular expression"),
];
const PATTERN: &[Field] = &[
    field("operator", "How to compare", Kind::Pick(OPERATORS), More::Neither),
    field("pattern", "Pattern", Kind::Text, More::Neither),
    field("negate", "Refuse what matches, instead of requiring it", Kind::Switch, More::Neither),
];
const FRESH_PATTERN: &str = r#"{"operator":"starts_with","pattern":"","negate":false,"name":""}"#;
const FRESH_TOOL: &str = r#"{"tool":"","alerts_threshold":"errors","security_alerts_threshold":"high_or_higher"}"#;

const fn plain(id: &'static str, name: &'static str, says: &'static str, targets: &'static [&'static str]) -> RuleKind {
    RuleKind { id, name, says, targets, fields: &[], fresh: "" }
}

const fn pattern(
    id: &'static str,
    name: &'static str,
    says: &'static str,
    targets: &'static [&'static str],
) -> RuleKind {
    RuleKind { id, name, says, targets, fields: PATTERN, fresh: FRESH_PATTERN }
}

pub const RULES: &[RuleKind] = &[
    plain("creation", "Restrict creations", "Only people who may bypass can create it.", REFS),
    RuleKind {
        id: "update",
        name: "Restrict updates",
        says: "Only people who may bypass can push to it.",
        targets: REFS,
        fields: &[field(
            "update_allows_fetch_and_merge",
            "A fork may still be brought up to date",
            Kind::Switch,
            More::Looser,
        )],
        fresh: r#"{"update_allows_fetch_and_merge":false}"#,
    },
    plain("deletion", "Restrict deletions", "Only people who may bypass can delete it.", REFS),
    plain("non_fast_forward", "Block force pushes", "Force pushes are refused.", REFS),
    plain("required_linear_history", "Require a linear history", "Merge commits are refused.", REFS),
    plain("required_signatures", "Require signed commits", "Every commit needs a verified signature.", REFS),
    RuleKind {
        id: "pull_request",
        name: "Require a pull request before merging",
        says: "Changes get in only through a pull request.",
        targets: BRANCH,
        fields: &[
            field("required_approving_review_count", "Approvals needed", Kind::Number(0, 10), More::Stricter),
            field("dismiss_stale_reviews_on_push", "New commits end approvals", Kind::Switch, More::Stricter),
            field("require_code_owner_review", "Code owners have to approve", Kind::Switch, More::Stricter),
            field(
                "require_last_push_approval",
                "Someone other than the last pusher has to approve",
                Kind::Switch,
                More::Stricter,
            ),
            field(
                "required_review_thread_resolution",
                "All conversations have to be resolved",
                Kind::Switch,
                More::Stricter,
            ),
            field("allowed_merge_methods", "Ways to merge", Kind::Some(METHODS), More::Looser),
        ],
        fresh: r#"{"required_approving_review_count":1,"dismiss_stale_reviews_on_push":false,
            "require_code_owner_review":false,"require_last_push_approval":false,
            "required_review_thread_resolution":false,"allowed_merge_methods":["merge","squash","rebase"]}"#,
    },
    RuleKind {
        id: "required_status_checks",
        name: "Require status checks to pass",
        says: "Commits get in only after their checks passed.",
        targets: BRANCH,
        fields: &[
            field("required_status_checks", "Checks", Kind::Keyed("context", r#"{"context":""}"#), More::Stricter),
            field(
                "strict_required_status_checks_policy",
                "Branches have to be up to date before merging",
                Kind::Switch,
                More::Stricter,
            ),
            field("do_not_enforce_on_create", "New branches don't need the checks", Kind::Switch, More::Looser),
        ],
        fresh: r#"{"required_status_checks":[],"strict_required_status_checks_policy":false,
            "do_not_enforce_on_create":false}"#,
    },
    RuleKind {
        id: "required_deployments",
        name: "Require deployments to succeed",
        says: "Commits get in only after they were deployed.",
        targets: BRANCH,
        fields: &[field("required_deployment_environments", "Environments", Kind::Names, More::Stricter)],
        fresh: r#"{"required_deployment_environments":[]}"#,
    },
    RuleKind {
        id: "merge_queue",
        name: "Require a merge queue",
        says: "Pull requests are merged through a queue.",
        targets: BRANCH,
        fields: &[
            field("merge_method", "Way to merge", Kind::Pick(QUEUE_METHODS), More::Neither),
            field("grouping_strategy", "What has to pass", Kind::Pick(GROUPING), More::Neither),
            field("max_entries_to_build", "Most to build at once", Kind::Number(0, 100), More::Neither),
            field("min_entries_to_merge", "Fewest to merge at once", Kind::Number(0, 100), More::Neither),
            field("max_entries_to_merge", "Most to merge at once", Kind::Number(0, 100), More::Neither),
            field(
                "min_entries_to_merge_wait_minutes",
                "Minutes to wait for the fewest",
                Kind::Number(0, 360),
                More::Neither,
            ),
            field(
                "check_response_timeout_minutes",
                "Minutes until a check counts as failed",
                Kind::Number(1, 360),
                More::Neither,
            ),
        ],
        fresh: r#"{"merge_method":"MERGE","grouping_strategy":"ALLGREEN","max_entries_to_build":5,
            "min_entries_to_merge":1,"max_entries_to_merge":5,"min_entries_to_merge_wait_minutes":5,
            "check_response_timeout_minutes":60}"#,
    },
    RuleKind {
        id: "code_scanning",
        name: "Require code scanning results",
        says: "Commits get in only after code scanning, without serious alerts.",
        targets: BRANCH,
        fields: &[field("code_scanning_tools", "Tools", Kind::Keyed("tool", FRESH_TOOL), More::Stricter)],
        fresh: r#"{"code_scanning_tools":[]}"#,
    },
    RuleKind {
        id: "copilot_code_review",
        name: "Ask Copilot for a review",
        says: "Copilot reviews new pull requests.",
        targets: BRANCH,
        fields: &[
            field("review_on_push", "Review each push again", Kind::Switch, More::Neither),
            field("review_draft_pull_requests", "Review drafts too", Kind::Switch, More::Neither),
        ],
        fresh: r#"{"review_on_push":false,"review_draft_pull_requests":false}"#,
    },
    pattern("commit_message_pattern", "Restrict commit messages", "Commit messages have to follow a pattern.", REFS),
    pattern(
        "commit_author_email_pattern",
        "Restrict author emails",
        "The email of a commit's author has to follow a pattern.",
        REFS,
    ),
    pattern(
        "committer_email_pattern",
        "Restrict committer emails",
        "The email of whoever commits has to follow a pattern.",
        REFS,
    ),
    pattern("branch_name_pattern", "Restrict branch names", "Its name has to follow a pattern.", BRANCH),
    pattern("tag_name_pattern", "Restrict tag names", "Its name has to follow a pattern.", &["tag"]),
    RuleKind {
        id: "file_path_restriction",
        name: "Restrict file paths",
        says: "Pushes that change some paths are refused.",
        targets: PUSH,
        fields: &[field("restricted_file_paths", "Paths", Kind::Names, More::Stricter)],
        fresh: r#"{"restricted_file_paths":[]}"#,
    },
    RuleKind {
        id: "max_file_path_length",
        name: "Restrict the length of paths",
        says: "Pushes with very long paths are refused.",
        targets: PUSH,
        fields: &[field("max_file_path_length", "Most characters", Kind::Number(1, 32767), More::Looser)],
        fresh: r#"{"max_file_path_length":255}"#,
    },
    RuleKind {
        id: "file_extension_restriction",
        name: "Restrict file extensions",
        says: "Pushes with some kinds of files are refused.",
        targets: PUSH,
        fields: &[field("restricted_file_extensions", "Extensions", Kind::Names, More::Stricter)],
        fresh: r#"{"restricted_file_extensions":[]}"#,
    },
    RuleKind {
        id: "max_file_size",
        name: "Restrict file size",
        says: "Pushes with big files are refused.",
        targets: PUSH,
        fields: &[field("max_file_size", "Most megabytes", Kind::Number(1, 100), More::Looser)],
        fresh: r#"{"max_file_size":100}"#,
    },
];

pub fn rule_kind(id: &str) -> Option<&'static RuleKind> {
    RULES.iter().find(|rule| rule.id == id)
}

fn rule_id(rule: &Value) -> &str {
    rule["type"].as_str().unwrap_or_default()
}

/// The rule's name, or GitHub's own word for one that Oxel doesn't know.
pub fn rule_name(id: &str) -> String {
    rule_kind(id).map_or_else(|| format!("“{id}”, which Oxel doesn't know"), |kind| kind.name.into())
}

pub fn fresh_rule(kind: &RuleKind) -> Value {
    let mut rule = json!({ "type": kind.id });
    if let Ok(parameters) = serde_json::from_str::<Value>(kind.fresh) {
        rule["parameters"] = parameters;
    }
    rule
}

impl Field {
    /// The entries of a list, by name.
    pub fn names(&self, value: &Value) -> Vec<String> {
        let entries = value.as_array().map(Vec::as_slice).unwrap_or_default();
        let name = |entry: &Value| match self.kind {
            Kind::Keyed(key, _) => entry[key].as_str().map(String::from),
            _ => entry.as_str().map(String::from),
        };
        entries.iter().filter_map(name).collect()
    }

    /// A list with these names. Entries that were there stay as they are.
    pub fn with_names(&self, old: &Value, names: &[String]) -> Value {
        let Kind::Keyed(key, fresh) = self.kind else { return json!(names) };
        let entries = old.as_array().map(Vec::as_slice).unwrap_or_default();
        let entry = |name: &String| {
            let same = entries.iter().filter(|e| e[key].as_str() == Some(name));
            let same: Vec<_> = same.cloned().collect();
            if !same.is_empty() {
                return same;
            }
            let mut new: Value = serde_json::from_str(fresh).unwrap_or_default();
            new[key] = json!(name);
            vec![new]
        };
        let mut seen: Vec<&String> = vec![];
        names
            .iter()
            .filter(|n| {
                !seen.contains(n) && {
                    seen.push(n);
                    true
                }
            })
            .flat_map(entry)
            .collect()
    }

    /// The value in words. `None` for a switch that is off or a list without entries.
    fn words(&self, value: &Value) -> Option<String> {
        let called = |words: Words, id: &str| words.iter().find(|w| w.0 == id).map_or(id, |w| w.1).to_string();
        let value = match self.kind {
            Kind::Switch => return (value.as_bool() == Some(true)).then(|| self.name.into()),
            Kind::Number(..) => value.as_u64()?.to_string(),
            Kind::Pick(words) => called(words, value.as_str()?),
            Kind::Text => format!("“{}”", value.as_str().filter(|text| !text.is_empty())?),
            Kind::Some(words) => self.names(value).iter().map(|id| called(words, id)).collect::<Vec<_>>().join(", "),
            Kind::Names | Kind::Keyed(..) => self.names(value).join(", "),
        };
        (!value.is_empty()).then(|| format!("{}: {value}", self.name))
    }
}

/// What a rule asks for: a sentence, then its details.
pub fn rule_words(rule: &Value) -> (String, Vec<String>) {
    let id = rule_id(rule);
    let Some(kind) = rule_kind(id) else {
        return (format!("GitHub has a rule “{id}” here, which Oxel doesn't know."), vec![]);
    };
    let details = kind.fields.iter().filter_map(|field| field.words(&rule["parameters"][field.id]));
    (kind.says.into(), details.collect())
}

/// Without the rules that several rulesets of the same place repeat word by word.
pub fn without_repeats(rules: &[Value]) -> Vec<&Value> {
    let mut kept: Vec<&Value> = vec![];
    for rule in rules {
        let same =
            |other: &&Value| ["type", "parameters", "ruleset_source"].iter().all(|key| other.get(key) == rule.get(key));
        if !kept.iter().any(same) {
            kept.push(rule);
        }
    }
    kept
}

/// The older rules of a branch, in the words of the rulesets: the kind of rule, a sentence, its details.
pub fn update_rule_words(rule: &Value) -> Vec<(&'static str, String, Vec<String>)> {
    if !rule.is_object() {
        return vec![];
    }
    let mut out = vec![];
    let mut push = |id: &'static str, parameters: Value| {
        let (says, details) = rule_words(&json!({ "type": id, "parameters": parameters }));
        out.push((id, says, details));
    };
    let approvals = rule["requiredApprovingReviewCount"].as_u64();
    let conversations = rule["requiresConversationResolution"].as_bool() == Some(true);
    if approvals.is_some() {
        let parameters = json!({
            "required_approving_review_count": approvals,
            "require_code_owner_review": rule["requiresCodeOwnerReviews"] == true,
            "required_review_thread_resolution": conversations,
        });
        push("pull_request", parameters);
    }
    let checks: Vec<Value> = list(rule, "requiredStatusCheckContexts")
        .iter()
        .filter_map(Value::as_str)
        .map(|context| json!({ "context": context }))
        .collect();
    if !checks.is_empty() {
        push("required_status_checks", json!({ "required_status_checks": checks }));
    }
    let plain = [
        ("requiresLinearHistory", true, "required_linear_history"),
        ("requiresSignatures", true, "required_signatures"),
        ("allowsForcePushes", false, "non_fast_forward"),
        ("allowsDeletions", false, "deletion"),
        ("blocksCreations", true, "creation"),
    ];
    for (field, when, id) in plain {
        if rule[field] == when {
            push(id, Value::Null);
        }
    }
    if approvals.is_none() && conversations {
        // By itself it doesn't ask for a pull request.
        let says = "Conversations of a pull request have to be resolved before it's merged.";
        out.push(("conversations", says.into(), vec![]));
    }
    out
}

// ---- What a change means ----

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Difference {
    pub words: String,
    /// Whether something is allowed now that wasn't before.
    pub loosens: bool,
}

pub fn target_words(target: &str) -> &'static str {
    match target {
        "tag" => "Tags",
        "push" => "Pushes",
        _ => "Branches",
    }
}

pub fn state_words(enforcement: &str) -> &'static str {
    match enforcement {
        "active" => "Active",
        "evaluate" => "Evaluate",
        _ => "Disabled",
    }
}

/// "refs/heads/release/*" as people say it.
pub fn pattern_words(pattern: &str) -> String {
    match pattern {
        "~DEFAULT_BRANCH" => "the default branch".into(),
        "~ALL" => "everything".into(),
        other => other.trim_start_matches("refs/heads/").trim_start_matches("refs/tags/").into(),
    }
}

pub fn patterns(ruleset: &Value, part: &str) -> Vec<String> {
    let list = ruleset["conditions"]["ref_name"][part].as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter().filter_map(|p| p.as_str().map(String::from)).collect()
}

pub fn bypass_words(actor: &Value) -> String {
    let id = actor["actor_id"].as_u64().unwrap_or(0);
    let who = match (actor["actor_type"].as_str().unwrap_or_default(), id) {
        ("OrganizationAdmin", _) => "Owners of the organization".into(),
        ("EnterpriseOwner", _) => "Owners of the enterprise".into(),
        ("DeployKey", _) => "Deploy keys".into(),
        ("RepositoryRole", 5) => "Repository admins".into(),
        ("RepositoryRole", 4) => "People who can write".into(),
        ("RepositoryRole", 2) => "People who maintain".into(),
        ("RepositoryRole", id) => format!("Repository role {id}"),
        ("Integration", id) => format!("App {id}"),
        (kind, id) => format!("{kind} {id}"),
    };
    match actor["bypass_mode"].as_str() {
        Some("pull_request") => format!("{who}, only in pull requests"),
        Some("exempt") => format!("{who}, without a note"),
        _ => who,
    }
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value[key].as_array().map(Vec::as_slice).unwrap_or_default()
}

/// Everything that is another in `new`, in words. Later parts of Oxel ask before what loosens.
pub fn differences(old: &Value, new: &Value) -> Vec<Difference> {
    let mut all = vec![];
    let mut say = |words: String, loosens: bool| all.push(Difference { words, loosens });
    let text = |of: &Value, key: &str| of[key].as_str().unwrap_or_default().to_string();

    if old["name"] != new["name"] {
        say(format!("The name “{}” becomes “{}”.", text(old, "name"), text(new, "name")), false);
    }
    let (was, is) = (text(old, "enforcement"), text(new, "enforcement"));
    if was != is {
        let words = format!("The state “{}” becomes “{}”.", state_words(&was), state_words(&is));
        say(words, was == "active");
    }

    for part in ["include", "exclude"] {
        let (was, is) = (patterns(old, part), patterns(new, part));
        let includes = part == "include";
        for gone in was.iter().filter(|p| !is.contains(p)) {
            let words = pattern_words(gone);
            let says = if includes { "no longer covered" } else { "no longer left out" };
            say(format!("{words}: {says}."), includes);
        }
        for more in is.iter().filter(|p| !was.contains(p)) {
            let words = pattern_words(more);
            say(format!("{words}: {}.", if includes { "covered now" } else { "left out now" }), !includes);
        }
    }
    let mut rest = (old["conditions"].clone(), new["conditions"].clone());
    for conditions in [&mut rest.0, &mut rest.1] {
        if let Some(conditions) = conditions.as_object_mut() {
            conditions.remove("ref_name");
        }
    }
    if rest.0 != rest.1 && !(is_empty(&rest.0) && is_empty(&rest.1)) {
        say("Other conditions, which Oxel doesn't know, change.".into(), true);
    }

    let (was, is) = (list(old, "bypass_actors"), list(new, "bypass_actors"));
    for gone in was.iter().filter(|actor| !is.contains(actor)) {
        say(format!("{}: can't bypass any more.", bypass_words(gone)), false);
    }
    for more in is.iter().filter(|actor| !was.contains(actor)) {
        say(format!("{}: can bypass.", bypass_words(more)), true);
    }

    let (was, is) = (list(old, "rules"), list(new, "rules"));
    // GitHub has some kinds more than once, so they are told apart by place among their own.
    let nth = |rules: &[Value], i: usize| rules[..i].iter().filter(|r| rule_id(r) == rule_id(&rules[i])).count();
    let find = |rules: &[Value], id: &str, n: usize| rules.iter().filter(|r| rule_id(r) == id).nth(n).cloned();
    for (i, rule) in was.iter().enumerate() {
        let id = rule_id(rule);
        match find(is, id, nth(was, i)) {
            None => say(format!("{}: taken away.", rule_name(id)), true),
            Some(now) if now != *rule => rule_differences(rule, &now, &mut say),
            Some(_) => {}
        }
    }
    for (i, rule) in is.iter().enumerate() {
        if find(was, rule_id(rule), nth(is, i)).is_none() {
            say(format!("{}: added.", rule_name(rule_id(rule))), false);
        }
    }
    all
}

fn is_empty(value: &Value) -> bool {
    value.is_null() || value.as_object().is_some_and(Map::is_empty)
}

fn rule_differences(old: &Value, new: &Value, say: &mut impl FnMut(String, bool)) {
    let id = rule_id(old);
    let name = rule_name(id);
    let fields = rule_kind(id).map(|kind| kind.fields).unwrap_or_default();
    let mut rest = (old.clone(), new.clone());
    for field in fields {
        let (was, is) = (&old["parameters"][field.id], &new["parameters"][field.id]);
        for rule in [&mut rest.0, &mut rest.1] {
            if let Some(parameters) = rule["parameters"].as_object_mut() {
                parameters.remove(field.id);
            }
        }
        if was == is {
            continue;
        }
        // A pattern that is another can let through what the old one refused.
        let unsure = matches!(field.id, "operator" | "pattern" | "negate");
        let looser = |less: bool, more: bool| match field.more {
            More::Stricter => less,
            More::Looser => more,
            More::Neither => unsure,
        };
        let (words, loosens) = match field.kind {
            Kind::Switch => {
                let on = is.as_bool() == Some(true);
                (format!("{}: {}", field.name, if on { "on" } else { "off" }), looser(!on, on))
            }
            Kind::Some(_) | Kind::Names | Kind::Keyed(..) => {
                let (a, b) = (field.names(was), field.names(is));
                let gone = a.iter().any(|n| !b.contains(n)) || a == b;
                let more = b.iter().any(|n| !a.contains(n)) || a == b;
                (field.words(is).unwrap_or_else(|| format!("{}: none", field.name)), looser(gone, more))
            }
            _ => {
                let (a, b) = (was.as_u64(), is.as_u64());
                let words = |v: &Value| field.words(v).unwrap_or_else(|| format!("{}: nothing", field.name));
                let before = words(was);
                let before = before.split_once(": ").map_or("", |w| w.1);
                (format!("{}, before {before}", words(is)), looser(b < a, b > a))
            }
        };
        say(format!("{name}. {words}."), loosens);
    }
    if rest.0 != rest.1 {
        say(format!("{name}: parts that Oxel doesn't know change."), true);
    }
}

/// Whether nobody could get in any more, not even who writes the rule.
pub fn shuts_everyone_out(ruleset: &Value) -> bool {
    let blocks = |rule: &Value| matches!(rule_id(rule), "update" | "creation");
    ruleset["enforcement"] == "active"
        && ruleset["target"] != "push"
        && list(ruleset, "rules").iter().any(blocks)
        && list(ruleset, "bypass_actors").is_empty()
}

// ---- Which branches ----

/// Whether `pattern` catches `name`, as `File.fnmatch` with `FNM_PATHNAME` does it, which GitHub uses:
/// `*` stops at a slash, and `**/` stands for any folders.
pub fn matches(pattern: &str, name: &str) -> bool {
    let (pattern, name): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    // Whether the rest of the pattern catches the rest of the name, row by row from the end, so that
    // a pattern with many stars doesn't take forever.
    let (rows, columns) = (pattern.len(), name.len());
    let mut fits = vec![vec![false; columns + 1]; rows + 1];
    fits[rows][columns] = true;
    for p in (0..rows).rev() {
        let folders = pattern[p..].starts_with(&['*', '*', '/']) && (p == 0 || pattern[p - 1] == '/');
        for n in (0..=columns).rev() {
            let here = name.get(n).copied();
            fits[p][n] = match pattern[p] {
                '*' if folders => {
                    let starts = n == 0 || name[n - 1] == '/';
                    starts && (fits[p + 3][n] || (n..columns).any(|i| name[i] == '/' && fits[p + 3][i + 1]))
                }
                '*' => fits[p + 1][n] || (here.is_some_and(|c| c != '/') && fits[p][n + 1]),
                '?' => here.is_some_and(|c| c != '/') && fits[p + 1][n + 1],
                '[' => match set(&pattern[p..]) {
                    Some((length, holds)) => here.is_some_and(|c| c != '/' && holds(c)) && fits[p + length][n + 1],
                    None => here == Some('[') && fits[p + 1][n + 1],
                },
                c => here == Some(c) && fits[p + 1][n + 1],
            };
        }
    }
    fits[0][0]
}

/// The set "[a-z]" at the start: how long it is and what is in it.
fn set(pattern: &[char]) -> Option<(usize, impl Fn(char) -> bool)> {
    let negated = matches!(pattern.get(1), Some('!' | '^'));
    let from = if negated { 2 } else { 1 };
    let end = from + pattern.get(from..)?.iter().position(|c| *c == ']')?;
    let inside = pattern[from..end].to_vec();
    (!inside.is_empty()).then_some((end + 1, move |c: char| {
        let mut i = 0;
        let mut found = false;
        while i < inside.len() {
            if inside.get(i + 1) == Some(&'-') && i + 2 < inside.len() {
                found |= (inside[i]..=inside[i + 2]).contains(&c);
                i += 3;
            } else {
                found |= inside[i] == c;
                i += 1;
            }
        }
        found != negated
    }))
}

/// Whether a ruleset covers a branch or tag, by its short name.
pub fn covers(ruleset: &Value, name: &str, default_branch: &str) -> bool {
    let tag = ruleset["target"] == "tag";
    let full = format!("refs/{}/{name}", if tag { "tags" } else { "heads" });
    let hit = |pattern: &String| match pattern.as_str() {
        "~ALL" => true,
        "~DEFAULT_BRANCH" => !tag && name == default_branch,
        pattern => matches(pattern, &full),
    };
    patterns(ruleset, "include").iter().any(hit) && !patterns(ruleset, "exclude").iter().any(hit)
}

/// What somebody typed, as GitHub wants it.
pub fn full_pattern(typed: &str, target: &str) -> Option<String> {
    let typed = typed.trim();
    if typed.is_empty() || typed.starts_with('~') || typed.starts_with("refs/") {
        return (!typed.is_empty()).then(|| typed.into());
    }
    Some(format!("refs/{}/{typed}", if target == "tag" { "tags" } else { "heads" }))
}

// ---- Sending ----

/// What only GitHub writes. Everything else goes back as it came, known or not.
const READ_ONLY: [&str; 9] = [
    "id",
    "node_id",
    "source",
    "source_type",
    "_links",
    "created_at",
    "updated_at",
    "current_user_can_bypass",
    "version_id",
];

/// A ruleset as it can be sent, or saved to a file.
pub fn sendable(ruleset: &Value) -> Value {
    let mut body = ruleset.clone();
    if let Some(body) = body.as_object_mut() {
        body.retain(|key, _| !READ_ONLY.contains(&key.as_str()));
    }
    body
}

/// A ruleset from a file. The error is for people.
pub fn imported(text: &str) -> Result<Value, String> {
    let ruleset: Value = serde_json::from_str(text).map_err(|e| format!("This isn't JSON: {e}."))?;
    let fine = ruleset["name"].is_string() && ruleset["rules"].is_array();
    if !fine {
        return Err("This file has no ruleset: a name and rules are missing.".into());
    }
    let mut body = sendable(&ruleset);
    for (key, usual) in [("target", "branch"), ("enforcement", "disabled")] {
        if !body[key].is_string() {
            body[key] = json!(usual);
        }
    }
    Ok(body)
}

pub fn fresh_ruleset() -> Value {
    json!({
        "name": "", "target": "branch", "enforcement": "disabled", "bypass_actors": [],
        "conditions": { "ref_name": { "include": ["~DEFAULT_BRANCH"], "exclude": [] } },
        "rules": [{ "type": "deletion" }, { "type": "non_fast_forward" }]
    })
}

/// GitHub's answer when a ruleset was changed by somebody else in the meantime.
pub const CHANGED: &str = "Somebody else changed this ruleset in the meantime, so nothing was sent.";

fn same(a: &Value, b: &Value) -> bool {
    match (a["updated_at"].as_str(), b["updated_at"].as_str()) {
        (Some(a), Some(b)) => a == b,
        _ => sendable(a) == sendable(b),
    }
}

/// Makes a ruleset, or puts `body` in the place of `before`, if that is still what GitHub has.
pub(crate) fn save(client: &Client, repo: &str, before: Option<&Value>, body: &Value) -> Result<(), ApiError> {
    let body = sendable(body);
    let Some(before) = before else {
        return client.write(Method::POST, &format!("/repos/{repo}/rulesets"), Some(&body)).map(drop);
    };
    let path = ruleset(repo, before["id"].as_u64().unwrap_or_default()).key();
    let now: Value = client.get(&path)?;
    // Sent before, but the answer got lost.
    if sendable(&now) == body {
        return Ok(());
    }
    if !same(&now, before) {
        return Err(ApiError::Status { status: 0, message: CHANGED.into() });
    }
    client.write(Method::PUT, &path, Some(&body)).map(drop)
}

// ---- The older protection ----

/// A switch or value of the older kind: GitHub's name, ours, and what more of it does.
pub const PROTECTION: &[Field] = &[
    field("requiresApprovingReviews", "Require a pull request before merging", Kind::Switch, More::Stricter),
    field("requiredApprovingReviewCount", "Approvals needed", Kind::Number(0, 6), More::Stricter),
    field("dismissesStaleReviews", "New commits end approvals", Kind::Switch, More::Stricter),
    field("requiresCodeOwnerReviews", "Code owners have to approve", Kind::Switch, More::Stricter),
    field("requireLastPushApproval", "Someone other than the last pusher has to approve", Kind::Switch, More::Stricter),
    field("requiresStatusChecks", "Require status checks to pass", Kind::Switch, More::Stricter),
    field("requiredStatusCheckContexts", "Checks", Kind::Names, More::Stricter),
    field("requiresStrictStatusChecks", "Branches have to be up to date before merging", Kind::Switch, More::Stricter),
    field("requiresConversationResolution", "All conversations have to be resolved", Kind::Switch, More::Stricter),
    field("requiresCommitSignatures", "Require signed commits", Kind::Switch, More::Stricter),
    field("requiresLinearHistory", "Require a linear history", Kind::Switch, More::Stricter),
    field("requiresDeployments", "Require deployments to succeed", Kind::Switch, More::Stricter),
    field("requiredDeploymentEnvironments", "Environments", Kind::Names, More::Stricter),
    field("lockBranch", "Lock the branch, so that nobody can push", Kind::Switch, More::Stricter),
    field("lockAllowsFetchAndMerge", "A locked fork may still be brought up to date", Kind::Switch, More::Looser),
    field("isAdminEnforced", "Admins can't bypass these rules", Kind::Switch, More::Stricter),
    field("restrictsPushes", "Restrict who can push", Kind::Switch, More::Stricter),
    field("blocksCreations", "Restrict who can create matching branches", Kind::Switch, More::Stricter),
    field("allowsForcePushes", "Allow force pushes", Kind::Switch, More::Looser),
    field("allowsDeletions", "Allow deletions", Kind::Switch, More::Looser),
];

/// Whether giving `field` the value `to` allows more than before.
pub fn protection_loosens(field: &Field, from: &Value, to: &Value) -> bool {
    let (less, more) = match field.kind {
        Kind::Switch => (to != &json!(true), to == &json!(true)),
        Kind::Number(..) => (to.as_u64() < from.as_u64(), to.as_u64() > from.as_u64()),
        _ => {
            let (a, b) = (field.names(from), field.names(to));
            (a.iter().any(|n| !b.contains(n)), b.iter().any(|n| !a.contains(n)))
        }
    };
    match field.more {
        More::Stricter => less,
        More::Looser => more,
        More::Neither => false,
    }
}

/// An older rule as a ruleset, and what couldn't be taken over.
pub fn as_ruleset(old: &Value) -> (Value, Vec<&'static str>) {
    let on = |key: &str| old[key].as_bool() == Some(true);
    let mut rules = vec![];
    let mut add = |id: &str, parameters: Option<Value>| {
        let mut rule = json!({ "type": id });
        if let Some(parameters) = parameters {
            rule["parameters"] = parameters;
        }
        rules.push(rule);
    };
    if on("lockBranch") || on("restrictsPushes") {
        add("update", Some(json!({ "update_allows_fetch_and_merge": on("lockAllowsFetchAndMerge") })));
    }
    if on("restrictsPushes") && on("blocksCreations") {
        add("creation", None);
    }
    if !on("allowsDeletions") {
        add("deletion", None);
    }
    if !on("allowsForcePushes") {
        add("non_fast_forward", None);
    }
    if on("requiresLinearHistory") {
        add("required_linear_history", None);
    }
    if on("requiresCommitSignatures") {
        add("required_signatures", None);
    }
    // The older kind can ask for resolved conversations without asking for approvals.
    if on("requiresApprovingReviews") || on("requiresConversationResolution") {
        let approvals =
            if on("requiresApprovingReviews") { old["requiredApprovingReviewCount"].as_u64() } else { None };
        add(
            "pull_request",
            Some(json!({
                "required_approving_review_count": approvals.unwrap_or(0),
                "dismiss_stale_reviews_on_push": on("dismissesStaleReviews"),
                "require_code_owner_review": on("requiresCodeOwnerReviews"),
                "require_last_push_approval": on("requireLastPushApproval"),
                "required_review_thread_resolution": on("requiresConversationResolution"),
                "allowed_merge_methods": ["merge", "squash", "rebase"],
            })),
        );
    }
    if on("requiresStatusChecks") {
        let checks = list(old, "requiredStatusCheckContexts").iter().map(|c| json!({ "context": c }));
        add(
            "required_status_checks",
            Some(json!({
                "required_status_checks": checks.collect::<Vec<_>>(),
                "strict_required_status_checks_policy": on("requiresStrictStatusChecks"),
                "do_not_enforce_on_create": false,
            })),
        );
    }
    if on("requiresDeployments") {
        let places = &old["requiredDeploymentEnvironments"];
        add("required_deployments", Some(json!({ "required_deployment_environments": places })));
    }
    let mut left = vec![];
    if on("restrictsPushes") {
        left.push("Who may push isn't taken over. Add them to those who may bypass.");
    }
    if !on("isAdminEnforced") {
        left.push("Admins weren't bound by the old rule. In the ruleset they may bypass.");
    }
    let admins = json!({ "actor_id": 5, "actor_type": "RepositoryRole", "bypass_mode": "always" });
    let bypass = if on("isAdminEnforced") { vec![] } else { vec![admins] };
    let pattern = old["pattern"].as_str().unwrap_or_default();
    let ruleset = json!({
        "name": pattern, "target": "branch", "enforcement": "disabled", "bypass_actors": bypass,
        "conditions": { "ref_name": { "include": [format!("refs/heads/{pattern}")], "exclude": [] } },
        "rules": rules,
    });
    (ruleset, left)
}

const UPDATE_OLD: &str = "mutation($input: UpdateBranchProtectionRuleInput!) { updateBranchProtectionRule(input: \
                          $input) { branchProtectionRule { id } } }";
const DELETE_OLD: &str = "mutation($input: DeleteBranchProtectionRuleInput!) { deleteBranchProtectionRule(input: \
                          $input) { clientMutationId } }";

/// Changes one field of an older rule, or without one deletes it. GitHub keeps the other fields.
pub(crate) fn save_old(client: &Client, id: &str, field: Option<(&str, &Value)>) -> Result<(), ApiError> {
    let mut input = json!({ "branchProtectionRuleId": id });
    let query = match field {
        Some((name, value)) => {
            input[name] = value.clone();
            UPDATE_OLD
        }
        None => DELETE_OLD,
    };
    client.graphql::<Value>(query, json!({ "input": input })).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ruleset() -> Value {
        let mut all = fresh_ruleset();
        all["name"] = json!("main");
        all["enforcement"] = json!("active");
        all["rules"] = json!([
            { "type": "deletion" },
            { "type": "moon_phase", "parameters": { "phase": "full" } },
            { "type": "pull_request", "parameters": { "required_approving_review_count": 2,
              "require_code_owner_review": true, "allowed_merge_methods": ["squash"], "new_thing": [1] } },
        ]);
        all
    }

    fn said(old: &Value, new: &Value) -> Vec<(String, bool)> {
        differences(old, new).into_iter().map(|d| (d.words, d.loosens)).collect()
    }

    #[test]
    fn githubs_own_examples_catch_what_the_docs_say() {
        // From "Managing a branch protection rule" and the documentation of File.fnmatch.
        for (pattern, yes, no) in [
            ("qa/*", vec!["qa/one"], vec!["qa/one/two", "qa"]),
            ("qa/**/*", vec!["qa/one", "qa/foo/bar", "qa/foo/bar/foobar/hello-world"], vec!["qa"]),
            ("*", vec!["main"], vec!["release/1"]),
            ("**/*", vec!["main", "a/b/c"], vec![]),
            ("*release*", vec!["release", "prerelease-2"], vec!["beta/release"]),
            ("*[ab]?", vec!["xa1", "b2"], vec!["c1", "a"]),
            ("v[0-9].[!0]", vec!["v1.2"], vec!["v1.0", "va.1"]),
            ("**/foo", vec!["foo", "a/b/foo"], vec!["afoo"]),
            ("a[b", vec!["a[b"], vec!["ab"]),
        ] {
            for name in yes {
                assert!(matches(pattern, name), "{pattern} should catch {name}");
            }
            for name in no {
                assert!(!matches(pattern, name), "{pattern} shouldn't catch {name}");
            }
        }
        assert!(!matches(&"*a".repeat(40), &"a".repeat(39)));
    }

    #[test]
    fn a_ruleset_covers_what_its_patterns_say() {
        let mut all = ruleset();
        assert!(covers(&all, "main", "main") && !covers(&all, "dev", "main"));
        all["conditions"]["ref_name"] = json!({ "include": ["~ALL"], "exclude": ["refs/heads/tmp/**/*"] });
        assert!(covers(&all, "dev", "main") && !covers(&all, "tmp/a/b", "main"));
        assert_eq!(full_pattern(" rel/* ", "branch").as_deref(), Some("refs/heads/rel/*"));
        assert_eq!(full_pattern("~ALL", "tag").as_deref(), Some("~ALL"));
        assert_eq!(full_pattern(" ", "tag"), None);
    }

    #[test]
    fn what_oxel_doesnt_know_goes_back_as_it_came() {
        let mut came = ruleset();
        came["id"] = json!(7);
        came["updated_at"] = json!("2026-12-24T00:00:00Z");
        came["shiny"] = json!({ "a": 1 });
        let body = sendable(&came);
        assert_eq!((&body["shiny"], &body["rules"]), (&came["shiny"], &came["rules"]));
        assert!(body.get("id").is_none() && body.get("updated_at").is_none());
        let checks = &rule_kind("required_status_checks").unwrap().fields[0];
        let old = json!([{ "context": "ci", "integration_id": 9 }, { "context": "gone" }]);
        let new = checks.with_names(&old, &["ci".into(), "lint".into(), "ci".into()]);
        assert_eq!(new, json!([{ "context": "ci", "integration_id": 9 }, { "context": "lint" }]));
    }

    #[test]
    fn what_loosens_is_told_apart() {
        let old = ruleset();
        assert_eq!(said(&old, &old), []);
        let mut new = old.clone();
        new["enforcement"] = json!("evaluate");
        new["bypass_actors"] = json!([{ "actor_id": 5, "actor_type": "RepositoryRole", "bypass_mode": "always" }]);
        new["rules"][2]["parameters"]["required_approving_review_count"] = json!(1);
        new["rules"][2]["parameters"]["allowed_merge_methods"] = json!(["squash", "merge"]);
        new["rules"].as_array_mut().unwrap().remove(1);
        let loosened = said(&old, &new);
        assert_eq!(loosened.len(), 5);
        assert!(loosened.iter().all(|d| d.1), "{loosened:?}");
        assert!(loosened.iter().any(|d| d.0.contains("moon_phase")));
        // The way back only tightens.
        let back = said(&new, &old);
        assert!(back.len() == 5 && back.iter().all(|d| !d.1), "{back:?}");
        let mut odd = old.clone();
        odd["rules"][2]["parameters"]["new_thing"] = json!([]);
        assert_eq!(said(&old, &odd).iter().filter(|d| d.1).count(), 1);
    }

    #[test]
    fn rules_can_be_read_aloud() {
        let all = ruleset();
        let (says, details) = rule_words(&all["rules"][2]);
        assert_eq!(says, "Changes get in only through a pull request.");
        assert_eq!(details, ["Approvals needed: 2", "Code owners have to approve", "Ways to merge: Squash"]);
        assert!(rule_words(&all["rules"][1]).0.contains("moon_phase"));
        for kind in RULES {
            let rule = fresh_rule(kind);
            assert_eq!(rule["parameters"].is_object(), !kind.fields.is_empty(), "{}", kind.id);
            for field in kind.fields {
                assert!(rule["parameters"].get(field.id).is_some(), "{} {}", kind.id, field.id);
            }
        }
    }

    #[test]
    fn a_rule_without_a_way_around_shuts_everyone_out() {
        let mut all = ruleset();
        assert!(!shuts_everyone_out(&all));
        all["rules"][0] = json!({ "type": "update" });
        assert!(shuts_everyone_out(&all));
        all["bypass_actors"] = json!([{ "actor_type": "OrganizationAdmin", "bypass_mode": "always" }]);
        assert!(!shuts_everyone_out(&all));
    }

    #[test]
    fn an_older_rule_becomes_a_ruleset_that_is_off() {
        let old = json!({ "pattern": "release/*", "requiresApprovingReviews": true, "requiredApprovingReviewCount": 2,
            "requiresStatusChecks": true, "requiredStatusCheckContexts": ["ci"], "allowsForcePushes": true,
            "isAdminEnforced": false });
        let (new, left) = as_ruleset(&old);
        let ids: Vec<_> = list(&new, "rules").iter().map(rule_id).collect();
        assert_eq!(ids, ["deletion", "pull_request", "required_status_checks"]);
        assert_eq!((&new["enforcement"], left.len()), (&json!("disabled"), 1));
        assert!(covers(&new, "release/1", "main"));
    }

    #[test]
    fn a_file_without_rules_is_refused() {
        assert!(imported("{").is_err() && imported("{\"name\":\"a\"}").is_err());
        let new = imported(r#"{"id":4,"name":"a","rules":[{"type":"odd","x":1}]}"#).unwrap();
        assert_eq!(
            new,
            json!({ "name": "a", "target": "branch", "enforcement": "disabled",
            "rules": [{ "type": "odd", "x": 1 }] })
        );
    }

    #[test]
    fn a_rule_that_two_rulesets_repeat_shows_once() {
        // As rust-lang/rust has it.
        let rule = |kind: &str, id: u64, from: &str| json!({ "type": kind, "ruleset_id": id, "ruleset_source": from });
        let mut stricter = rule("deletion", 4, "a/b");
        stricter["parameters"] = json!({ "x": 1 });
        let all = [rule("deletion", 1, "a/b"), rule("deletion", 2, "a/b"), rule("deletion", 3, "a"), stricter];
        assert_eq!(without_repeats(&all), [&all[0], &all[2], &all[3]]);
    }

    #[test]
    fn an_exported_file_comes_back_as_it_was() {
        let kept = json!({ "name": "Main", "target": "branch", "enforcement": "active",
            "conditions": { "ref_name": { "include": ["~ALL"], "exclude": [] } }, "bypass_actors": [],
            "rules": [{ "type": "deletion" }, { "type": "launch_window", "parameters": { "opens": "06:00" } }] });
        let mut known = kept.clone();
        known["id"] = json!(4);
        known["updated_at"] = json!("2026-12-24T08:00:00Z");
        let file = serde_json::to_string_pretty(&sendable(&known)).unwrap();
        assert_eq!(sendable(&imported(&file).unwrap()), kept);
    }

    #[test]
    fn update_rule_reads_older_protections_in_ruleset_words() {
        assert!(update_rule_words(&Value::Null).is_empty());

        let only_force = json!({ "allowsForcePushes": false });
        assert_eq!(
            update_rule_words(&only_force),
            vec![("non_fast_forward", "Force pushes are refused.".into(), vec![])]
        );

        let full = json!({
            "pattern": "main",
            "viewerCanPush": true,
            "allowsForcePushes": false,
            "allowsDeletions": false,
            "blocksCreations": true,
            "requiredApprovingReviewCount": 2,
            "requiresCodeOwnerReviews": true,
            "requiresConversationResolution": true,
            "requiresLinearHistory": true,
            "requiresSignatures": true,
            "requiredStatusCheckContexts": ["ci/test", "lint"],
        });
        assert_eq!(
            update_rule_words(&full),
            vec![
                (
                    "pull_request",
                    "Changes get in only through a pull request.".into(),
                    vec![
                        "Approvals needed: 2".into(),
                        "Code owners have to approve".into(),
                        "All conversations have to be resolved".into(),
                    ],
                ),
                (
                    "required_status_checks",
                    "Commits get in only after their checks passed.".into(),
                    vec!["Checks: ci/test, lint".into()],
                ),
                ("required_linear_history", "Merge commits are refused.".into(), vec![]),
                ("required_signatures", "Every commit needs a verified signature.".into(), vec![]),
                ("non_fast_forward", "Force pushes are refused.".into(), vec![]),
                ("deletion", "Only people who may bypass can delete it.".into(), vec![]),
                ("creation", "Only people who may bypass can create it.".into(), vec![]),
            ]
        );

        let zero_approvals = json!({ "requiredApprovingReviewCount": 0 });
        assert_eq!(
            update_rule_words(&zero_approvals),
            vec![(
                "pull_request",
                "Changes get in only through a pull request.".into(),
                vec!["Approvals needed: 0".into()]
            )]
        );

        let conv_only = json!({ "requiredApprovingReviewCount": null, "requiresConversationResolution": true });
        assert_eq!(
            update_rule_words(&conv_only),
            vec![(
                "conversations",
                "Conversations of a pull request have to be resolved before it's merged.".into(),
                vec![],
            )]
        );
    }
}
