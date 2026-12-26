//! Changes to the signed-in person's own account: status today, profile fields, lists and keys later.

use github::{ApiError, Client, Method, profile::SocialAccount};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use store::Store;

use crate::{Want, account::AccountChange, cards, patch::Pages, profile, star_lists::StarListChange};

/// OAuth scope GitHub requires for changing status and other account fields.
pub const SCOPE: &str = "user";

/// GitHub's limit for the status message text.
pub const MAX_MESSAGE_LEN: usize = 80;

/// GitHub's limit for a user's bio text.
pub const MAX_BIO_LEN: usize = 160;

/// GitHub allows at most 4 social links on a profile.
pub const MAX_SOCIAL_ACCOUNTS: usize = 4;

/// Social links of the signed-in user (`GET /user/social_accounts`).
pub fn social_accounts() -> Want {
    Want::One("/user/social_accounts".into())
}

/// Normalizes a website link: empty clears it, a bare host gets `https://`, and non-http(s) schemes are refused.
pub fn normalize_website(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.chars().any(char::is_whitespace) || trimmed.starts_with("//") {
        return Err("Enter a valid http:// or https:// link.");
    }
    if has_scheme(trimmed) {
        return normalize_http_url(trimmed);
    }
    Ok(format!("https://{trimmed}"))
}

/// Validates a social account link: empty is ignored, otherwise it must be `http://` or `https://`.
pub fn normalize_social_url(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.chars().any(char::is_whitespace) {
        return Err("Enter a valid http:// or https:// link.");
    }
    normalize_http_url(trimmed)
}

fn has_scheme(s: &str) -> bool {
    let head = s.split(['/', '?', '#']).next().unwrap_or("");
    let Some((scheme, rest)) = head.split_once(':') else {
        return false;
    };
    if scheme.is_empty() || !scheme.as_bytes()[0].is_ascii_alphabetic() {
        return false;
    }
    if !scheme.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')) {
        return false;
    }
    // `example.com:8080` is host:port, not a scheme.
    !(scheme.contains('.') && !rest.starts_with("//"))
}

fn normalize_http_url(s: &str) -> Result<String, &'static str> {
    let rest = s.strip_prefix("https://").or_else(|| s.strip_prefix("http://")).or_else(|| {
        let lower = s.to_ascii_lowercase();
        (lower.starts_with("https://") || lower.starts_with("http://")).then(|| {
            let idx = s.find("://").unwrap_or(0) + 3;
            &s[idx..]
        })
    });
    let Some(rest) = rest else {
        return Err("Only http:// and https:// links are allowed.");
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() {
        return Err("Enter a valid http:// or https:// link.");
    }
    Ok(s.to_string())
}

/// Changes to the signed-in person's profile fields and social links.
/// Only `Some(...)` fields are sent in `PATCH /user` (an empty string clears the field).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ProfileEdit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bio: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub company: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    /// Website URL, sent to GitHub REST API as `"blog"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blog: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub add_socials: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remove_socials: Vec<String>,
}

impl ProfileEdit {
    pub fn is_empty(&self) -> bool {
        self.name.is_none()
            && self.bio.is_none()
            && self.company.is_none()
            && self.location.is_none()
            && self.blog.is_none()
            && self.add_socials.is_empty()
            && self.remove_socials.is_empty()
    }

    /// Builds the `PATCH /user` JSON object containing only fields that changed.
    pub fn patch_body(&self) -> Map<String, Value> {
        let mut obj = Map::new();
        if let Some(v) = &self.name {
            obj.insert("name".into(), json!(v));
        }
        if let Some(v) = &self.bio {
            obj.insert("bio".into(), json!(v));
        }
        if let Some(v) = &self.company {
            obj.insert("company".into(), json!(v));
        }
        if let Some(v) = &self.location {
            obj.insert("location".into(), json!(v));
        }
        if let Some(v) = &self.blog {
            obj.insert("blog".into(), json!(v));
        }
        obj
    }

    /// Brings the links on GitHub to what was asked, or leaves them as they were. What is there
    /// already or gone already is left out, so that sending this twice does no harm.
    fn send_socials(&self, client: &Client) -> Result<(), ApiError> {
        if self.add_socials.is_empty() && self.remove_socials.is_empty() {
            return Ok(());
        }
        const PATH: &str = "/user/social_accounts";
        let there: Vec<SocialAccount> = client.get(PATH)?;
        let there = |url: &&String| there.iter().any(|a| a.url == **url);
        let gone: Vec<&String> = self.remove_socials.iter().filter(there).collect();
        let new: Vec<&String> = self.add_socials.iter().filter(|url| !there(url)).collect();
        // Removing first, because GitHub allows four.
        if !gone.is_empty() {
            client.write(Method::DELETE, PATH, Some(&json!({ "account_urls": gone })))?;
        }
        if !new.is_empty()
            && let Err(refused) = client.write(Method::POST, PATH, Some(&json!({ "account_urls": new })))
        {
            if !gone.is_empty() {
                // Best effort: the refusal is what the person has to hear about.
                let _ = client.write(Method::POST, PATH, Some(&json!({ "account_urls": gone })));
            }
            return Err(refused);
        }
        Ok(())
    }

    /// Combines an earlier waiting edit (`self`) with a newer edit (`newer`) so untouched fields
    /// from the earlier edit are never lost.
    pub fn merged_with(&self, newer: &Self) -> Self {
        let mut add = self.add_socials.clone();
        let mut remove = self.remove_socials.clone();
        for url in &newer.remove_socials {
            if let Some(pos) = add.iter().position(|u| u == url) {
                add.remove(pos);
            } else if !remove.contains(url) {
                remove.push(url.clone());
            }
        }
        for url in &newer.add_socials {
            if let Some(pos) = remove.iter().position(|u| u == url) {
                remove.remove(pos);
            } else if !add.contains(url) {
                add.push(url.clone());
            }
        }
        Self {
            name: newer.name.clone().or_else(|| self.name.clone()),
            bio: newer.bio.clone().or_else(|| self.bio.clone()),
            company: newer.company.clone().or_else(|| self.company.clone()),
            location: newer.location.clone().or_else(|| self.location.clone()),
            blog: newer.blog.clone().or_else(|| self.blog.clone()),
            add_socials: add,
            remove_socials: remove,
        }
    }

    fn apply_fields(&self, owner: &mut Value, include_blog_and_socials: bool) {
        let set_opt = |owner: &mut Value, key: &str, val: &Option<String>| {
            if let Some(v) = val {
                owner[key] = if v.is_empty() { Value::Null } else { json!(v) };
            }
        };
        set_opt(owner, "name", &self.name);
        set_opt(owner, "bio", &self.bio);
        set_opt(owner, "company", &self.company);
        set_opt(owner, "location", &self.location);
        if include_blog_and_socials {
            set_opt(owner, "websiteUrl", &self.blog);
            if !self.remove_socials.is_empty() || !self.add_socials.is_empty() {
                if !owner["socialAccounts"].is_object() {
                    owner["socialAccounts"] = json!({ "nodes": [] });
                }
                if let Some(nodes) = owner["socialAccounts"]["nodes"].as_array_mut() {
                    nodes.retain(|n| {
                        n.get("url").and_then(Value::as_str).is_none_or(|u| !self.remove_socials.iter().any(|r| r == u))
                    });
                    for url in &self.add_socials {
                        let exists = nodes.iter().any(|n| n.get("url").and_then(Value::as_str) == Some(url.as_str()));
                        if !exists {
                            let short =
                                url.trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/');
                            nodes.push(json!({
                                "provider": "GENERIC",
                                "displayName": short,
                                "url": url,
                            }));
                        }
                    }
                }
            }
        }
    }
}

const CHANGE_STATUS: &str = "\
mutation ChangeUserStatus($input: ChangeUserStatusInput!) {
  changeUserStatus(input: $input) {
    status {
      emoji
      emojiHTML
      message
      indicatesLimitedAvailability
      expiresAt
      organization { id login name }
    }
  }
}";

/// A change to the signed-in person's own account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum MeChange {
    Status(StatusInput),
    Profile(ProfileEdit),
    StarList(StarListChange),
    Account(AccountChange),
}

/// Payload for setting or clearing the viewer's status.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct StatusInput {
    /// Shortcode such as `:rocket:` or the emoji character itself.
    pub emoji: Option<String>,
    /// Rendered emoji character for immediate optimistic display (not sent to GitHub).
    #[serde(default)]
    pub emoji_glyph: Option<String>,
    pub message: Option<String>,
    #[serde(default)]
    pub limited_availability: bool,
    /// ISO-8601 UTC timestamp when the status expires, or `None` for never.
    pub expires_at: Option<String>,
    /// GraphQL node id of the organization to limit visibility to, if any.
    pub organization_id: Option<String>,
    /// Organization login for immediate optimistic display (not sent to GitHub).
    #[serde(default)]
    pub organization_login: Option<String>,
    /// Organization display name for immediate optimistic display (not sent to GitHub).
    #[serde(default)]
    pub organization_name: Option<String>,
}

impl StatusInput {
    /// Clears the viewer's status (leaves out `emoji` and `message`).
    pub fn clear() -> Self {
        Self::default()
    }

    /// True when neither emoji nor message nor busy is set.
    pub fn is_clear(&self) -> bool {
        let no_emoji = self.emoji.as_deref().is_none_or(|e| e.trim().is_empty());
        let no_message = self.message.as_deref().is_none_or(|m| m.trim().is_empty());
        no_emoji && no_message && !self.limited_availability
    }

    /// Builds the GraphQL `ChangeUserStatusInput` object.
    /// Leaving out `emoji` and `message` clears the status on GitHub.
    pub fn mutation_input(&self) -> Value {
        let mut obj = Map::new();
        if self.is_clear() {
            return Value::Object(obj);
        }
        if let Some(emoji) = self.emoji.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            obj.insert("emoji".into(), json!(emoji));
        }
        if let Some(message) = self.message.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            obj.insert("message".into(), json!(message));
        }
        obj.insert("limitedAvailability".into(), json!(self.limited_availability));
        if let Some(expires_at) = self.expires_at.as_deref().filter(|s| !s.is_empty()) {
            obj.insert("expiresAt".into(), json!(expires_at));
        }
        if let Some(org_id) = self.organization_id.as_deref().filter(|s| !s.is_empty()) {
            obj.insert("organizationId".into(), json!(org_id));
        }
        Value::Object(obj)
    }

    fn optimistic_json(&self) -> Value {
        if self.is_clear() {
            return Value::Null;
        }
        let glyph = self.emoji_glyph.as_deref().filter(|s| !s.is_empty()).or_else(|| {
            self.emoji.as_deref().map(str::trim).filter(|s| !s.is_empty() && !(s.starts_with(':') && s.ends_with(':')))
        });
        let emoji_html = glyph.map(|g| format!("<div><g-emoji>{g}</g-emoji></div>"));
        let organization = self.organization_id.as_ref().map(|id| {
            json!({
                "id": id,
                "login": self.organization_login.as_deref().unwrap_or_default(),
                "name": self.organization_name,
            })
        });
        json!({
            "emoji": self.emoji,
            "emojiHTML": emoji_html,
            "message": self.message.as_deref().map(str::trim).filter(|s| !s.is_empty()),
            "indicatesLimitedAvailability": self.limited_availability,
            "expiresAt": self.expires_at,
            "organization": organization,
        })
    }
}

/// When GitHub should clear the status automatically.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Expiry {
    #[default]
    Never,
    Minutes30,
    Hour1,
    Hours4,
    Today,
    ThisWeek,
}

impl Expiry {
    pub const ALL: [Self; 6] = [Self::Never, Self::Minutes30, Self::Hour1, Self::Hours4, Self::Today, Self::ThisWeek];

    pub fn label(self) -> &'static str {
        match self {
            Self::Never => "Never",
            Self::Minutes30 => "in 30 minutes",
            Self::Hour1 => "in 1 hour",
            Self::Hours4 => "in 4 hours",
            Self::Today => "today",
            Self::ThisWeek => "this week",
        }
    }
}

/// Formats Unix seconds as an ISO-8601 UTC timestamp (`YYYY-MM-DDTHH:MM:SSZ`).
pub fn format_iso_utc(unix: i64) -> String {
    let day_secs = unix.rem_euclid(86_400);
    let h = day_secs / 3600;
    let m = (day_secs % 3600) / 60;
    let s = day_secs % 60;
    let z = unix.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let day = doy - (153 * mp + 2) / 5 + 1;
    format!("{year:04}-{month:02}-{day:02}T{h:02}:{m:02}:{s:02}Z")
}

/// Computes the UTC `expiresAt` timestamp for `expiry`, given `now_unix` and a function returning
/// the local UTC offset in seconds at any given Unix timestamp (accounting for clock changes).
///
/// `Today` ends at the upcoming local midnight (00:00 of tomorrow).
/// `ThisWeek` ends at the local midnight after Sunday (00:00 of next Monday).
pub fn expires_at(expiry: Expiry, now_unix: i64, offset_at: impl Fn(i64) -> i64) -> Option<String> {
    let target = match expiry {
        Expiry::Never => return None,
        Expiry::Minutes30 => now_unix + 30 * 60,
        Expiry::Hour1 => now_unix + 3600,
        Expiry::Hours4 => now_unix + 4 * 3600,
        Expiry::Today | Expiry::ThisWeek => {
            let off_now = offset_at(now_unix);
            let local_day = (now_unix + off_now).div_euclid(86_400);
            // Day 0 (1970-01-01) was Thursday: `(day + 3) % 7` is 0 for Monday .. 6 for Sunday.
            let days = if matches!(expiry, Expiry::Today) { 1 } else { 7 - (local_day + 3).rem_euclid(7) };
            let target_local_midnight = (local_day + days) * 86_400;
            // Refine with the offset at the target midnight so DST transitions don't shift it by an hour.
            let guess = target_local_midnight - off_now;
            let off_target = offset_at(guess);
            let refined = target_local_midnight - off_target;
            let off_refined = offset_at(refined);
            target_local_midnight - off_refined
        }
    };
    Some(format_iso_utc(target))
}

/// Local UTC offset in seconds at `unix`, using the system time zone.
#[cfg(unix)]
pub fn local_offset_at(unix: i64) -> i64 {
    // SAFETY: `localtime_r` writes only to the caller-owned `tm` struct.
    unsafe {
        let mut parts: libc::tm = std::mem::zeroed();
        let t = unix as libc::time_t;
        libc::localtime_r(&raw const t, &raw mut parts);
        parts.tm_gmtoff as i64
    }
}

#[cfg(windows)]
pub fn local_offset_at(unix: i64) -> i64 {
    let Ok(at) = jiff::Timestamp::from_second(unix) else { return 0 };
    i64::from(jiff::tz::TimeZone::system().to_offset(at).seconds())
}

/// Computes `expiresAt` in UTC for the current local time and system time zone.
pub fn expires_at_local(expiry: Expiry) -> Option<String> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    expires_at(expiry, now, local_offset_at)
}

fn account_login(account: u64, store: &Store) -> Option<String> {
    store.accounts().ok()?.into_iter().find(|a| a.id == account).map(|a| a.login)
}

impl MeChange {
    pub(crate) fn apply(&self, pages: &mut Pages) -> store::Result<()> {
        let Some(login) = account_login(pages.account, pages.store) else {
            return Ok(());
        };
        match self {
            Self::Status(input) => {
                let status = input.optimistic_json();
                pages.patch(&profile::profile(&login), |doc| {
                    if let Some(owner) = doc.get_mut("repositoryOwner").filter(|v| v.is_object()) {
                        owner["status"] = status.clone();
                    }
                })?;
                pages.patch(&cards::card(&cards::Subject::Person { login }), |doc| {
                    if let Some(owner) = doc.get_mut("repositoryOwner").filter(|v| v.is_object()) {
                        owner["status"] = status.clone();
                    }
                })
            }
            Self::Profile(edit) => {
                pages.patch(&profile::profile(&login), |doc| {
                    if let Some(owner) = doc.get_mut("repositoryOwner").filter(|v| v.is_object()) {
                        edit.apply_fields(owner, true);
                    }
                })?;
                pages.patch(&cards::card(&cards::Subject::Person { login }), |doc| {
                    if let Some(owner) = doc.get_mut("repositoryOwner").filter(|v| v.is_object()) {
                        edit.apply_fields(owner, false);
                    }
                })?;
                if !edit.add_socials.is_empty() || !edit.remove_socials.is_empty() {
                    pages.patch(&social_accounts(), |doc| {
                        if let Some(arr) = doc.as_array_mut() {
                            arr.retain(|item| {
                                item.get("url")
                                    .and_then(Value::as_str)
                                    .is_none_or(|u| !edit.remove_socials.iter().any(|r| r == u))
                            });
                            for url in &edit.add_socials {
                                let exists = arr
                                    .iter()
                                    .any(|item| item.get("url").and_then(Value::as_str) == Some(url.as_str()));
                                if !exists {
                                    arr.push(json!({ "provider": "generic", "url": url }));
                                }
                            }
                        }
                    })?;
                }
                Ok(())
            }
            Self::StarList(change) => change.apply(pages),
            Self::Account(change) => change.apply(pages),
        }
    }

    pub(crate) fn send(&self, client: &Client) -> Result<(), ApiError> {
        match self {
            Self::Status(input) => {
                client.graphql::<Value>(CHANGE_STATUS, json!({ "input": input.mutation_input() })).map(drop)
            }
            Self::Profile(edit) => {
                // The links come first: they are what GitHub refuses most, and then nothing else has changed.
                edit.send_socials(client)?;
                let body = edit.patch_body();
                if !body.is_empty() {
                    client.write(Method::PATCH, "/user", Some(&Value::Object(body)))?;
                }
                Ok(())
            }
            Self::StarList(change) => change.send(client),
            Self::Account(change) => change.send(client),
        }
    }

    pub(crate) fn touches_in(&self, account: u64, store: &Store) -> Vec<Want> {
        match self {
            Self::StarList(change) => change.touches_in(account, store),
            Self::Account(change) => change.touches(),
            Self::Status(_) => account_login(account, store)
                .map(|login| vec![profile::profile(&login), cards::card(&cards::Subject::Person { login })])
                .unwrap_or_default(),
            Self::Profile(_) => account_login(account, store)
                .map(|login| {
                    vec![profile::profile(&login), cards::card(&cards::Subject::Person { login }), social_accounts()]
                })
                .unwrap_or_default(),
        }
    }

    pub(crate) fn repeatable(&self) -> bool {
        match self {
            Self::Status(_) | Self::Profile(_) => true,
            Self::StarList(change) => change.repeatable(),
            Self::Account(change) => change.repeatable(),
        }
    }

    pub(crate) fn fine_if_gone(&self) -> bool {
        match self {
            Self::Status(_) | Self::Profile(_) => false,
            Self::StarList(change) => change.fine_if_gone(),
            Self::Account(change) => change.fine_if_gone(),
        }
    }

    /// Merges `self` into an earlier waiting `older` change so waiting edits coalesce without
    /// losing untouched fields.
    pub(crate) fn merge_into(&self, older: &Self) -> Option<Self> {
        match (self, older) {
            (Self::Status(_), Self::Status(_)) => Some(self.clone()),
            (Self::Profile(newer), Self::Profile(prev)) => Some(Self::Profile(prev.merged_with(newer))),
            (Self::StarList(newer), Self::StarList(prev)) => newer.merge_into(prev).map(Self::StarList),
            (Self::Account(newer), Self::Account(prev)) => newer.merge_into(prev).map(Self::Account),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use github::profile::parse_iso_unix;

    #[test]
    fn expiry_durations_and_week_end() {
        // Wednesday 2026-12-23 14:30:00 UTC, at UTC+0.
        let wed = parse_iso_unix("2026-12-23T14:30:00Z").unwrap();
        assert_eq!(expires_at(Expiry::Never, wed, |_| 0), None);
        assert_eq!(expires_at(Expiry::Minutes30, wed, |_| 0).as_deref(), Some("2026-12-23T15:00:00Z"));
        assert_eq!(expires_at(Expiry::Hour1, wed, |_| 0).as_deref(), Some("2026-12-23T15:30:00Z"));
        assert_eq!(expires_at(Expiry::Hours4, wed, |_| 0).as_deref(), Some("2026-12-23T18:30:00Z"));
        assert_eq!(expires_at(Expiry::Today, wed, |_| 0).as_deref(), Some("2026-12-24T00:00:00Z"));
        // End of the week: Sunday night -> Monday 2026-12-28 00:00:00 UTC.
        assert_eq!(expires_at(Expiry::ThisWeek, wed, |_| 0).as_deref(), Some("2026-12-28T00:00:00Z"));

        // On Sunday, both Today and ThisWeek end at tonight's local midnight (Monday 00:00).
        let sun = parse_iso_unix("2026-12-27T10:00:00Z").unwrap();
        assert_eq!(expires_at(Expiry::Today, sun, |_| 0).as_deref(), Some("2026-12-28T00:00:00Z"));
        assert_eq!(expires_at(Expiry::ThisWeek, sun, |_| 0).as_deref(), Some("2026-12-28T00:00:00Z"));

        // On Monday, ThisWeek ends 7 days later at next Monday 00:00.
        let mon = parse_iso_unix("2026-12-28T00:05:00Z").unwrap();
        assert_eq!(expires_at(Expiry::ThisWeek, mon, |_| 0).as_deref(), Some("2027-01-04T00:00:00Z"));
    }

    #[test]
    fn expiry_handles_clock_change_days() {
        // Spring forward (23-hour day): Europe/Berlin moves from UTC+1 to UTC+2 at 2026-03-29T01:00:00Z.
        let spring_switch = parse_iso_unix("2026-03-29T01:00:00Z").unwrap();
        let berlin_spring = |t: i64| if t < spring_switch { 3600 } else { 7200 };
        // Local time is 2026-03-29 00:30 CET (2026-03-28 23:30 UTC).
        // Midnight at end of 2026-03-29 is 2026-03-30 00:00 CEST = 2026-03-29T22:00:00Z.
        let before_spring = parse_iso_unix("2026-03-28T23:30:00Z").unwrap();
        assert_eq!(expires_at(Expiry::Today, before_spring, berlin_spring).as_deref(), Some("2026-03-29T22:00:00Z"));

        // Fall back (25-hour day): Europe/Berlin moves from UTC+2 to UTC+1 at 2026-10-25T01:00:00Z.
        let fall_switch = parse_iso_unix("2026-10-25T01:00:00Z").unwrap();
        let berlin_fall = |t: i64| if t < fall_switch { 7200 } else { 3600 };
        // Local time is 2026-10-25 00:30 CEST (2026-10-24 22:30 UTC).
        // Midnight at end of 2026-10-25 is 2026-10-26 00:00 CET = 2026-10-25T23:00:00Z.
        let before_fall = parse_iso_unix("2026-10-24T22:30:00Z").unwrap();
        assert_eq!(expires_at(Expiry::Today, before_fall, berlin_fall).as_deref(), Some("2026-10-25T23:00:00Z"));
        // 2026-10-25 is a Sunday, so ThisWeek also ends at 2026-10-26 00:00 CET.
        assert_eq!(expires_at(Expiry::ThisWeek, before_fall, berlin_fall).as_deref(), Some("2026-10-25T23:00:00Z"));
    }

    #[test]
    fn mutation_input_omits_fields_when_clearing() {
        assert_eq!(StatusInput::clear().mutation_input(), json!({}));
        let set = StatusInput {
            emoji: Some(":rocket:".into()),
            message: Some("Launching".into()),
            limited_availability: true,
            expires_at: Some("2026-12-26T22:00:00Z".into()),
            organization_id: Some("O_acme".into()),
            ..Default::default()
        };
        assert_eq!(
            set.mutation_input(),
            json!({
                "emoji": ":rocket:",
                "message": "Launching",
                "limitedAvailability": true,
                "expiresAt": "2026-12-26T22:00:00Z",
                "organizationId": "O_acme",
            })
        );
    }

    #[test]
    fn website_and_social_url_normalization() {
        assert_eq!(normalize_website("").unwrap(), "");
        assert_eq!(normalize_website("  ").unwrap(), "");
        assert_eq!(normalize_website("mona.example").unwrap(), "https://mona.example");
        assert_eq!(normalize_website("mona.example/blog").unwrap(), "https://mona.example/blog");
        assert_eq!(normalize_website("http://mona.example").unwrap(), "http://mona.example");
        assert_eq!(normalize_website("https://mona.example").unwrap(), "https://mona.example");
        assert!(normalize_website("javascript:alert(1)").is_err());
        assert!(normalize_website("ftp://mona.example").is_err());
        assert!(normalize_website("mailto:mona@acme.example").is_err());
        assert!(normalize_website("https://mona.example with spaces").is_err());

        assert_eq!(normalize_social_url("").unwrap(), "");
        assert_eq!(normalize_social_url("https://space.example/@mona").unwrap(), "https://space.example/@mona");
        assert_eq!(normalize_social_url("http://space.example").unwrap(), "http://space.example");
        assert!(normalize_social_url("space.example").is_err());
        assert!(normalize_social_url("javascript:void(0)").is_err());
        assert!(normalize_social_url("ftp://space.example").is_err());
    }

    #[test]
    fn merging_profile_edits_keeps_untouched_fields() {
        let first = ProfileEdit {
            name: Some("Mona A".into()),
            add_socials: vec!["https://a.example".into()],
            remove_socials: vec!["https://old.example".into()],
            ..Default::default()
        };
        let second = ProfileEdit {
            location: Some("Mars".into()),
            add_socials: vec!["https://old.example".into()],
            remove_socials: vec!["https://a.example".into()],
            ..Default::default()
        };
        let merged = first.merged_with(&second);
        assert_eq!(merged.name.as_deref(), Some("Mona A"));
        assert_eq!(merged.location.as_deref(), Some("Mars"));
        assert!(merged.add_socials.is_empty());
        assert!(merged.remove_socials.is_empty());
    }
}
