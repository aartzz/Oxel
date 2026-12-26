//! Search field completions (qualifiers, values, recent searches) and the "Search syntax" help popover.

use gpui_kit::{prelude::*, *};
use store::Store;
use sync::find::Kind;
use ui::{ActiveLook, Octicon, color, octicon};

use crate::{
    bits::{hstack, vstack},
    terms,
};

use super::words::{self, MORE_LANGUAGES};

const MAX_RECENT: usize = 10;

pub(super) fn recent_key(account: u64) -> String {
    format!("find_recent:{account}")
}

pub(super) fn load_recent(store: &Store, account: u64) -> Vec<String> {
    store.setting::<Vec<String>>(&recent_key(account)).ok().flatten().unwrap_or_default()
}

pub(super) fn record_recent(store: &Store, account: u64, query: &str) {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return;
    }
    let mut list = load_recent(store, account);
    list.retain(|q| !q.eq_ignore_ascii_case(trimmed));
    list.insert(0, trimmed.to_string());
    list.truncate(MAX_RECENT);
    let _ = store.set_account_setting(account, &recent_key(account), &list);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Suggestion {
    pub label: String,
    pub detail: String,
    pub insert: String,
    pub replace_from: usize,
    pub is_recent: bool,
}

/// Computes completion suggestions for the current input text and kind.
pub(super) fn complete(kind: Kind, text: &str, recent: &[String]) -> Vec<Suggestion> {
    if text.trim().is_empty() {
        return recent
            .iter()
            .take(MAX_RECENT)
            .map(|q| Suggestion {
                label: q.clone(),
                detail: "Recent search".into(),
                insert: q.clone(),
                replace_from: 0,
                is_recent: true,
            })
            .collect();
    }

    let (token_start, token) = last_token(text);
    // After a space nobody has asked for a qualifier yet.
    if token.is_empty() {
        return Vec::new();
    }

    if let Some((key, typed_val)) = token.split_once(':') {
        let Some(q) = words::qualifiers(kind).iter().find(|q| q.key.eq_ignore_ascii_case(key)) else {
            return Vec::new();
        };
        let pool: &[&str] = if q.key == "language" { MORE_LANGUAGES } else { q.values };
        let needle = typed_val.trim_matches('"').to_ascii_lowercase();
        let mut matched: Vec<&str> =
            pool.iter().copied().filter(|v| needle.is_empty() || v.to_ascii_lowercase().contains(&needle)).collect();
        matched.sort_by_key(|v| !v.to_ascii_lowercase().starts_with(&needle));
        return matched
            .into_iter()
            .take(10)
            .map(|val| {
                let term = terms::term(q.key, val);
                Suggestion {
                    label: term.clone(),
                    detail: q.summary.into(),
                    insert: format!("{term} "),
                    replace_from: token_start,
                    is_recent: false,
                }
            })
            .collect();
    }

    let needle = token.to_ascii_lowercase();
    words::qualifiers(kind)
        .iter()
        .filter(|q| q.key.starts_with(&needle))
        .map(|q| Suggestion {
            label: format!("{}:", q.key),
            detail: q.summary.into(),
            insert: format!("{}:", q.key),
            replace_from: token_start,
            is_recent: false,
        })
        .collect()
}

/// Applies a chosen suggestion to `text`, returning the new text.
pub(super) fn apply_suggestion(text: &str, item: &Suggestion) -> String {
    if item.is_recent {
        return item.insert.clone();
    }
    let at = item.replace_from.min(text.len());
    format!("{}{}", &text[..at], item.insert)
}

fn last_token(text: &str) -> (usize, &str) {
    let mut quoted = false;
    let mut start = 0;
    for (i, c) in text.char_indices() {
        if c == '"' {
            quoted = !quoted;
        } else if c.is_whitespace() && !quoted {
            start = i + c.len_utf8();
        }
    }
    (start, &text[start..])
}

#[derive(Default)]
pub(super) struct Suggest {
    pub open: bool,
    pub items: Vec<Suggestion>,
    /// `None` means nothing is chosen yet so Enter runs the search directly.
    pub cursor: Option<usize>,
    pub help_open: bool,
}

impl Suggest {
    pub(super) fn refresh(&mut self, kind: Kind, text: &str, recent: &[String]) {
        self.items = complete(kind, text, recent);
        self.cursor = None;
        self.open = !self.items.is_empty();
    }

    pub(super) fn close(&mut self) {
        self.open = false;
        self.cursor = None;
    }

    pub(super) fn step(&mut self, down: bool) -> bool {
        if !self.open || self.items.is_empty() {
            return false;
        }
        let last = self.items.len() - 1;
        self.cursor = match (self.cursor, down) {
            (None, true) => Some(0),
            (None, false) => Some(last),
            (Some(i), true) => Some(if i >= last { 0 } else { i + 1 }),
            (Some(0), false) => None,
            (Some(i), false) => Some(i - 1),
        };
        true
    }

    pub(super) fn chosen(&self) -> Option<Suggestion> {
        self.open.then(|| self.cursor.and_then(|i| self.items.get(i).cloned())).flatten()
    }

    pub(super) fn first_or_chosen(&self) -> Option<Suggestion> {
        if !self.open {
            return None;
        }
        self.cursor.or((!self.items.is_empty()).then_some(0)).and_then(|i| self.items.get(i).cloned())
    }

    pub(super) fn render_popup(
        &self,
        on_pick: impl Fn(Suggestion, &mut Window, &mut App) + Clone + 'static,
        cx: &App,
    ) -> Option<AnyElement> {
        if !self.open || self.items.is_empty() {
            return None;
        }
        let p = cx.palette();
        let rows = self.items.iter().enumerate().map(|(i, item)| {
            let active = self.cursor == Some(i);
            let picked = item.clone();
            let on_pick = on_pick.clone();
            hstack(10.)
                .id(("find-suggest-row", i))
                .role(Role::ListItem)
                .aria_label(format!("{} {}", item.label, item.detail))
                .aria_selected(active)
                .w_full()
                .h(px(30.))
                .px(px(10.))
                .rounded(px(4.))
                .cursor_pointer()
                .when(active, |d| d.bg(color(p.control_transparent_bg_selected)))
                .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                .child(octicon(if item.is_recent { Octicon::History } else { Octicon::Search }, p.fg_muted))
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(13.))
                        .text_color(color(p.fg_default))
                        .child(item.label.clone()),
                )
                .child(div().flex_1())
                .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(item.detail.clone()))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    on_pick(picked.clone(), window, cx);
                })
        });

        Some(
            deferred(
                anchored().snap_to_window_with_margin(px(8.)).child(
                    vstack(2.)
                        .mt(px(4.))
                        .w(px(480.))
                        .max_h(px(320.))
                        .p(px(6.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(color(p.border_default))
                        .bg(color(p.bg_default))
                        .shadow_md()
                        .children(rows),
                ),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }

    pub(super) fn render_help(
        &self,
        kind: Kind,
        on_example: impl Fn(String, &mut Window, &mut App) + Clone + 'static,
        cx: &App,
    ) -> Option<AnyElement> {
        if !self.help_open {
            return None;
        }
        let p = cx.palette();
        let rows = words::qualifiers(kind).iter().enumerate().map(|(i, q)| {
            let example = q.example.to_string();
            let on_ex = on_example.clone();
            hstack(10.)
                .id(("find-help-row", i))
                .role(Role::Button)
                .aria_label(format!("{} — {}", q.example, q.summary))
                .w_full()
                .py(px(4.))
                .px(px(8.))
                .rounded(px(4.))
                .cursor_pointer()
                .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                .child(
                    div()
                        .px(px(6.))
                        .py(px(1.))
                        .rounded(px(4.))
                        .bg(color(p.bg_neutral_muted))
                        .font_family(cx.look().code_font.clone())
                        .text_size(px(12.))
                        .text_color(color(p.fg_default))
                        .child(q.example),
                )
                .child(div().flex_1().text_size(px(12.)).text_color(color(p.fg_muted)).child(q.summary))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    on_ex(example.clone(), window, cx);
                })
        });

        Some(
            deferred(
                anchored().snap_to_window_with_margin(px(8.)).child(
                    vstack(4.)
                        .mt(px(4.))
                        .w(px(380.))
                        .p(px(10.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(color(p.border_default))
                        .bg(color(p.bg_default))
                        .shadow_md()
                        .child(
                            div()
                                .px(px(8.))
                                .pb(px(4.))
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(p.fg_default))
                                .child(format!("{} search qualifiers", kind.label())),
                        )
                        .children(rows),
                ),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn completes_qualifiers_values_and_recent_searches() {
        let recent = vec!["rocket language:rust".into(), "telemetry".into()];

        // Empty field shows recent searches.
        let empty = complete(Kind::Repositories, "", &recent);
        assert_eq!(empty.len(), 2);
        assert!(empty[0].is_recent);
        assert_eq!(empty[0].label, "rocket language:rust");

        // Word without colon suggests matching qualifiers.
        let quals = complete(Kind::Repositories, "rocket lang", &recent);
        assert_eq!(quals[0].label, "language:");
        assert_eq!(apply_suggestion("rocket lang", &quals[0]), "rocket language:");

        assert_eq!(complete(Kind::Repositories, "rocket ", &recent), []);
        assert_eq!(complete(Kind::Repositories, "repository", &recent), []);

        // Word with colon suggests known values, quoting those with spaces.
        let vals = complete(Kind::Repositories, "rocket language:jup", &recent);
        assert_eq!(vals[0].label, "language:\"Jupyter Notebook\"");
        assert_eq!(apply_suggestion("rocket language:jup", &vals[0]), "rocket language:\"Jupyter Notebook\" ");

        let lic = complete(Kind::Repositories, "license:ap", &recent);
        assert_eq!(lic[0].label, "license:apache-2.0");
    }
}
