//! Kind-specific sidebar filters and the narrow-window collapsible filter panel.

use std::rc::Rc;

use gpui_kit::{prelude::*, *};
use sync::find::Kind;
use ui::{ActiveLook, Button, ButtonVariants, Input, InputEvent, InputState, Octicon, color, octicon, time};

use crate::{
    bits::{hstack, vstack},
    code::language_color,
    picker::{Picker, PickerEvent, PickerItem, PickerVisual},
    terms,
};

use super::words::{self, DATE_RANGES, FOLLOWER_RANGES, LICENSES, MORE_LANGUAGES, STAR_RANGES, TOP_LANGUAGES};

pub(super) type OnQuery = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub(super) type OnClick = Rc<dyn Fn(&mut Window, &mut App)>;

pub(super) struct FilterActions {
    pub on_query: OnQuery,
    pub on_more_langs: OnClick,
    pub on_toggle_open: OnClick,
}

pub(super) struct Filters {
    /// Whether the narrow-window filter drawer is open.
    pub open: bool,
    pub lang_picker: Option<Entity<Picker>>,
    location: Entity<InputState>,
    author: Entity<InputState>,
    repo: Entity<InputState>,
}

impl Filters {
    pub(super) fn new<V: 'static>(
        query: &str,
        window: &mut Window,
        cx: &mut Context<V>,
        on_text: impl Fn(&mut V, &'static str, String, &mut Window, &mut Context<V>) + Copy + 'static,
    ) -> Self {
        let make = |key: &'static str, placeholder: &'static str, window: &mut Window, cx: &mut Context<V>| {
            let initial = words::first_value(query, key).unwrap_or_default();
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(initial));
            cx.subscribe_in(&input, window, move |this, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    let val = input.read(cx).value().to_string();
                    on_text(this, key, val, window, cx);
                }
            })
            .detach();
            input
        };
        Self {
            open: false,
            lang_picker: None,
            location: make("location", "e.g. Stockholm", window, cx),
            author: make("author", "e.g. ada", window, cx),
            repo: make("repo", "owner/name", window, cx),
        }
    }

    /// Keeps text filter fields aligned with the main query string.
    pub(super) fn sync_inputs(&self, query: &str, window: &mut Window, cx: &mut App) {
        for (key, input) in [("location", &self.location), ("author", &self.author), ("repo", &self.repo)] {
            let want = words::first_value(query, key).unwrap_or_default();
            input.update(cx, |state, cx| {
                if state.value().as_ref() != want {
                    state.set_value(want, window, cx);
                }
            });
        }
    }

    pub(super) fn open_language_picker<V: 'static>(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<V>,
        on_pick: impl Fn(&mut V, String, &mut Window, &mut Context<V>) + 'static,
    ) {
        let current = words::first_value(query, "language");
        let items: Vec<PickerItem> = MORE_LANGUAGES
            .iter()
            .map(|&lang| PickerItem {
                id: lang.into(),
                title: lang.into(),
                detail: None,
                visual: PickerVisual::Color(language_color(lang) >> 8),
            })
            .collect();
        let selected = current.into_iter().collect();
        let picker = cx.new(|cx| Picker::new("Language", "Filter languages…", false, items, selected, window, cx));
        cx.subscribe_in(&picker, window, move |this, _, event: &PickerEvent, window, cx| {
            if let PickerEvent::Close(chosen) = event {
                let value = chosen.first().cloned().unwrap_or_default();
                on_pick(this, value, window, cx);
            }
        })
        .detach();
        self.lang_picker = Some(picker);
    }

    pub(super) fn render(&self, kind: Kind, query: &str, narrow: bool, actions: FilterActions, cx: &App) -> AnyElement {
        let FilterActions { on_query, on_more_langs, on_toggle_open } = actions;
        let p = cx.palette();
        let has_any = words::has_any_filter(kind, query);

        if narrow {
            let toggle = Button::new("find-narrow-filters")
                .small()
                .ghost()
                .child(
                    hstack(6.)
                        .child(octicon(Octicon::Filter, if has_any { p.fg_accent } else { p.fg_muted }))
                        .child(if has_any { "Filters (active)" } else { "Filters" }),
                )
                .on_click(move |_, window, cx| on_toggle_open(window, cx));

            return vstack(8.)
                .w_full()
                .child(
                    hstack(8.)
                        .child(toggle)
                        .when(has_any, |d| d.child(clear_button(kind, query, on_query.clone(), cx))),
                )
                .when(self.open, |d| {
                    d.child(
                        div()
                            .w_full()
                            .p(px(12.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(color(p.border_default))
                            .bg(color(p.bg_muted))
                            .child(self.sections(kind, query, on_query, on_more_langs, cx)),
                    )
                })
                .into_any_element();
        }

        vstack(12.)
            .w_full()
            .pt(px(12.))
            .border_t_1()
            .border_color(color(p.border_muted))
            .child(
                hstack(6.)
                    .px(px(10.))
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(p.fg_muted))
                            .child("Filters"),
                    )
                    .when(has_any, |d| d.child(clear_button(kind, query, on_query.clone(), cx))),
            )
            .child(self.sections(kind, query, on_query, on_more_langs, cx))
            .into_any_element()
    }

    fn sections(&self, kind: Kind, query: &str, on_query: OnQuery, on_more_langs: OnClick, cx: &App) -> Div {
        let now = time::now();
        match kind {
            Kind::Repositories => vstack(12.)
                .child(language_section(query, on_query.clone(), on_more_langs, cx))
                .child(choice_section("Stars", "stars", STAR_RANGES, query, on_query.clone(), cx))
                .child(date_section("Last updated", "pushed", now, query, on_query.clone(), cx))
                .child(choice_section("License", "license", LICENSES, query, on_query.clone(), cx))
                .child(repo_toggles_section(query, on_query, cx)),
            Kind::People => vstack(12.)
                .child(choice_section(
                    "Type",
                    "type",
                    &[("user", "Users"), ("org", "Organizations")],
                    query,
                    on_query.clone(),
                    cx,
                ))
                .child(choice_section("Followers", "followers", FOLLOWER_RANGES, query, on_query.clone(), cx))
                .child(language_section(query, on_query, on_more_langs, cx))
                .child(text_section("Location", &self.location, cx)),
            Kind::Commits => vstack(12.)
                .child(text_section("Author", &self.author, cx))
                .child(text_section("Repository", &self.repo, cx))
                .child(date_section("Date", "committer-date", now, query, on_query.clone(), cx))
                .child(section(
                    "Options",
                    vec![filter_row(
                        "find-filter-no-merges",
                        "No merges",
                        words::has_value(query, "merge", "false"),
                        None,
                        {
                            let next = words::toggle_key(query, "merge", "false");
                            move |window, cx| on_query(next.clone(), window, cx)
                        },
                        cx,
                    )],
                    cx,
                )),
            Kind::Discussions => vstack(12.)
                .child(section(
                    "Answers",
                    vec![
                        group_row(
                            "find-disc-answered",
                            "Answered",
                            "is",
                            "answered",
                            &["answered", "unanswered"],
                            query,
                            on_query.clone(),
                            cx,
                        ),
                        group_row(
                            "find-disc-unanswered",
                            "Unanswered",
                            "is",
                            "unanswered",
                            &["answered", "unanswered"],
                            query,
                            on_query.clone(),
                            cx,
                        ),
                    ],
                    cx,
                ))
                .child(section(
                    "State",
                    vec![
                        group_row(
                            "find-disc-open",
                            "Open",
                            "is",
                            "open",
                            &["open", "closed"],
                            query,
                            on_query.clone(),
                            cx,
                        ),
                        group_row(
                            "find-disc-closed",
                            "Closed",
                            "is",
                            "closed",
                            &["open", "closed"],
                            query,
                            on_query,
                            cx,
                        ),
                    ],
                    cx,
                )),
            Kind::Topics => vstack(12.).child(section(
                "Status",
                vec![
                    group_row(
                        "find-topic-featured",
                        "Featured",
                        "is",
                        "featured",
                        &["featured"],
                        query,
                        on_query.clone(),
                        cx,
                    ),
                    group_row("find-topic-curated", "Curated", "is", "curated", &["curated"], query, on_query, cx),
                ],
                cx,
            )),
        }
    }
}

fn clear_button(kind: Kind, query: &str, on_query: OnQuery, cx: &App) -> AnyElement {
    let p = cx.palette();
    let cleared = words::clear_filters(kind, query);
    div()
        .id("find-clear-filters")
        .role(Role::Button)
        .aria_label("Clear filters")
        .text_size(px(12.))
        .text_color(color(p.fg_accent))
        .cursor_pointer()
        .hover(|s| s.underline())
        .on_click(move |_, window, cx| on_query(cleared.clone(), window, cx))
        .child("Clear filters")
        .into_any_element()
}

fn section(title: &'static str, rows: Vec<AnyElement>, cx: &App) -> Div {
    let p = cx.palette();
    vstack(2.)
        .w_full()
        .child(
            div()
                .px(px(10.))
                .pb(px(2.))
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(p.fg_muted))
                .child(title),
        )
        .children(rows)
}

fn text_section(title: &'static str, input: &Entity<InputState>, cx: &App) -> Div {
    let p = cx.palette();
    vstack(4.)
        .w_full()
        .px(px(10.))
        .child(div().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(color(p.fg_muted)).child(title))
        .child(Input::new(input))
}

fn language_section(query: &str, on_query: OnQuery, on_more_langs: OnClick, cx: &App) -> Div {
    let active_lang = words::first_value(query, "language");
    let mut rows: Vec<AnyElement> = TOP_LANGUAGES
        .iter()
        .map(|&lang| {
            let active = words::has_value(query, "language", lang);
            let next = words::toggle_key(query, "language", lang);
            let on_q = on_query.clone();
            filter_row(
                SharedString::from(format!("find-lang-{lang}")),
                lang,
                active,
                Some(language_color(lang)),
                move |window, cx| on_q(next.clone(), window, cx),
                cx,
            )
        })
        .collect();

    if let Some(custom) = active_lang.filter(|l| !TOP_LANGUAGES.iter().any(|t| t.eq_ignore_ascii_case(l))) {
        let next = words::toggle_key(query, "language", &custom);
        let on_q = on_query.clone();
        let dot = language_color(&custom);
        rows.insert(
            0,
            filter_row(
                SharedString::from(format!("find-lang-custom-{custom}")),
                custom,
                true,
                Some(dot),
                move |window, cx| on_q(next.clone(), window, cx),
                cx,
            ),
        );
    }

    let p = cx.palette();
    rows.push(
        div()
            .id("find-more-languages")
            .role(Role::Button)
            .aria_label("More languages")
            .w_full()
            .h(px(28.))
            .px(px(10.))
            .rounded(px(6.))
            .flex()
            .items_center()
            .text_size(px(12.))
            .text_color(color(p.fg_accent))
            .cursor_pointer()
            .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
            .on_click(move |_, window, cx| on_more_langs(window, cx))
            .child("More languages…")
            .into_any_element(),
    );

    section("Language", rows, cx)
}

fn choice_section(
    title: &'static str,
    key: &'static str,
    options: &[(&'static str, &'static str)],
    query: &str,
    on_query: OnQuery,
    cx: &App,
) -> Div {
    let rows = options
        .iter()
        .map(|&(val, label)| {
            let active = words::has_value(query, key, val);
            let next = words::toggle_key(query, key, val);
            let on_q = on_query.clone();
            filter_row(
                SharedString::from(format!("find-filter-{key}-{val}")),
                label,
                active,
                None,
                move |window, cx| on_q(next.clone(), window, cx),
                cx,
            )
        })
        .collect();
    section(title, rows, cx)
}

fn date_section(title: &'static str, key: &'static str, now: i64, query: &str, on_query: OnQuery, cx: &App) -> Div {
    let rows = DATE_RANGES
        .iter()
        .map(|&(label, days)| {
            let val = words::since_days(now, days);
            let active = words::has_value(query, key, &val);
            let next =
                if active { terms::set(query, key, &[]) } else { terms::set(query, key, &[terms::term(key, &val)]) };
            let on_q = on_query.clone();
            filter_row(
                SharedString::from(format!("find-date-{key}-{days}")),
                label,
                active,
                None,
                move |window, cx| on_q(next.clone(), window, cx),
                cx,
            )
        })
        .collect();
    section(title, rows, cx)
}

fn repo_toggles_section(query: &str, on_query: OnQuery, cx: &App) -> Div {
    let key_row = |id: &'static str, label: &'static str, key: &'static str, val: &'static str| {
        let active = words::has_value(query, key, val);
        let next = words::toggle_key(query, key, val);
        let on_q = on_query.clone();
        filter_row(id, label, active, None, move |window, cx| on_q(next.clone(), window, cx), cx)
    };
    section(
        "More",
        vec![
            key_row("find-repo-archived-yes", "Archived only", "archived", "true"),
            key_row("find-repo-archived-no", "Not archived", "archived", "false"),
            key_row("find-repo-forks", "Include forks", "fork", "true"),
            key_row("find-repo-templates", "Templates", "template", "true"),
            group_row(
                "find-repo-public",
                "Public",
                "is",
                "public",
                &["public", "private"],
                query,
                on_query.clone(),
                cx,
            ),
            group_row("find-repo-private", "Private", "is", "private", &["public", "private"], query, on_query, cx),
        ],
        cx,
    )
}

#[allow(clippy::too_many_arguments)]
fn group_row(
    id: &'static str,
    label: &'static str,
    key: &'static str,
    val: &'static str,
    group: &[&'static str],
    query: &str,
    on_query: OnQuery,
    cx: &App,
) -> AnyElement {
    let active = words::has_value(query, key, val);
    let next = words::toggle_group(query, key, val, group);
    filter_row(id, label, active, None, move |window, cx| on_query(next.clone(), window, cx), cx)
}

fn filter_row(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    dot: Option<u32>,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let p = cx.palette();
    let label: SharedString = label.into();
    hstack(8.)
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .aria_selected(active)
        .w_full()
        .h(px(28.))
        .px(px(10.))
        .rounded(px(6.))
        .cursor_pointer()
        .when(active, |d| {
            d.bg(color(p.bg_accent_muted)).font_weight(FontWeight::SEMIBOLD).text_color(color(p.fg_accent))
        })
        .when(!active, |d| d.text_color(color(p.fg_default)).hover(|s| s.bg(color(p.control_transparent_bg_hover))))
        .children(dot.map(|hex| div().size(px(10.)).flex_none().rounded_full().bg(color(hex))))
        .child(div().text_size(px(13.)).truncate().child(label))
        .on_click(move |_, window, cx| on_click(window, cx))
        .into_any_element()
}
