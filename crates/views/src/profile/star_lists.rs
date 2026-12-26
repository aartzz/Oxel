//! Star lists UI: cards on the Stars tab, single-list header, create/edit/delete dialogs,
//! and the repository star button's list menu.

#[cfg(test)]
#[path = "star_lists_checks.rs"]
mod checks;

use std::rc::Rc;

use github::star_lists::{RepoStarListNode, RepoStarListsAnswer, StarList};
use gpui_kit::{prelude::*, *};
use sync::{
    Action, Health, PageState, Priority,
    me::{MeChange, SCOPE},
    star_lists::{self, MAX_LIST_DESC_LEN, MAX_LIST_NAME_LEN, StarListChange},
};
use ui::{
    ActiveLook, Button, ButtonVariants, Checkbox, Disableable, DropdownMenu, Input, InputEvent, InputState, Octicon,
    PopupMenuItem, Spinner, Textarea, TextareaState, WindowExt, color, menu_item, octicon,
};

use super::private_mark;
use crate::{
    How, Route,
    bits::{hstack, leads_to, one_line, strong, vstack},
    code::format_count,
    hub, refused,
    route::ProfileTab,
    sign_in::SignInAgain,
};

fn repo_count_label(n: u64) -> String {
    if n == 1 { "1 repository".into() } else { format!("{} repositories", format_count(n)) }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CardsState {
    Error,
    OfflineUnloaded,
    Loading,
    Empty,
    Ready,
}

pub(crate) fn cards_state(loaded: bool, state: &PageState, offline: bool, lists_empty: bool) -> CardsState {
    if !loaded && state.error.is_some() {
        CardsState::Error
    } else if !loaded {
        if offline { CardsState::OfflineUnloaded } else { CardsState::Loading }
    } else if lists_empty {
        CardsState::Empty
    } else {
        CardsState::Ready
    }
}

/// The "Lists" section drawn above starred repositories on the Stars tab.
#[allow(clippy::too_many_arguments)]
pub(super) fn cards_section(
    account: u64,
    login: &str,
    is_viewer: bool,
    lists: &[StarList],
    loaded: bool,
    state: &PageState,
    retry: Rc<dyn Fn(&mut App)>,
    cx: &App,
) -> AnyElement {
    let p = cx.palette();
    let header = hstack(8.)
        .pt(px(16.))
        .pb(px(12.))
        .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child("Lists"))
        .child(div().flex_1())
        .when(is_viewer, |d| {
            d.child(
                Button::new("create-star-list")
                    .primary()
                    .small()
                    .label("Create list")
                    .on_click(move |_, window, cx| open_list_dialog(account, None, window, cx)),
            )
        });

    let offline = hub(cx).read(cx).engine.status(account).health == Health::Offline;
    let body: AnyElement = match cards_state(loaded, state, offline, lists.is_empty()) {
        CardsState::Error => {
            let err = state.error.as_deref().unwrap_or("Could not load lists.");
            let retry = retry.clone();
            hstack(12.)
                .p(px(16.))
                .rounded(px(6.))
                .border_1()
                .border_color(color(p.border_default))
                .child(
                    div().flex_1().min_w_0().text_color(color(p.fg_muted)).child(refused::sentence(&refused::why(err))),
                )
                .child(Button::new("retry-star-lists").small().label("Try again").on_click(move |_, _, cx| retry(cx)))
                .into_any_element()
        }
        CardsState::OfflineUnloaded => {
            let retry = retry.clone();
            hstack(12.)
                .p(px(16.))
                .rounded(px(6.))
                .border_1()
                .border_color(color(p.border_default))
                .text_color(color(p.fg_muted))
                .child(octicon(Octicon::CloudOffline, p.fg_muted))
                .child(div().flex_1().min_w_0().child("Offline. Lists haven't been loaded yet."))
                .child(Button::new("retry-star-lists").small().label("Try again").on_click(move |_, _, cx| retry(cx)))
                .into_any_element()
        }
        CardsState::Loading => hstack(8.)
            .p(px(16.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .text_color(color(p.fg_muted))
            .child(Spinner::new())
            .child("Loading lists…")
            .into_any_element(),
        CardsState::Empty => div()
            .p(px(16.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .text_size(px(13.))
            .text_color(color(p.fg_muted))
            .child("No lists yet.")
            .into_any_element(),
        CardsState::Ready => {
            let rows = lists.iter().enumerate().map(|(i, list)| {
                let route = Route::StarList { login: login.to_string(), slug: list.slug.clone() };
                let desc = list.description.as_deref().map(one_line).filter(|d| !d.is_empty());
                let card = vstack(4.)
                    .id(("star-list", i))
                    .aria_label(list.name.clone())
                    .px(px(16.))
                    .py(px(12.))
                    .border_b_1()
                    .border_color(color(p.border_muted))
                    .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                    .child(
                        hstack(8.)
                            .child(strong(list.name.clone()).text_color(color(p.fg_link)))
                            .when(list.is_private, |d| d.child(private_mark(cx)))
                            .child(div().flex_1())
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(color(p.fg_muted))
                                    .child(repo_count_label(list.items.total_count)),
                            ),
                    )
                    .when_some(desc, |d, text| {
                        d.child(div().text_size(px(12.)).text_color(color(p.fg_muted)).truncate().child(text))
                    });
                leads_to(card, account, route)
            });
            div()
                .rounded(px(6.))
                .border_1()
                .border_color(color(p.border_default))
                .overflow_hidden()
                .child(vstack(0.).mb(px(-1.)).children(rows))
                .into_any_element()
        }
    };

    vstack(0.).pb(px(24.)).child(header).child(body).into_any_element()
}

/// Header shown when viewing a single star list (`Route::StarList`).
pub(super) fn detail_header(
    account: u64,
    login: &str,
    is_viewer: bool,
    list: Option<&StarList>,
    slug: &str,
    cx: &App,
) -> AnyElement {
    let p = cx.palette();
    let back = leads_to(
        hstack(6.)
            .id("back-to-stars")
            .aria_label("Back to stars")
            .text_size(px(13.))
            .text_color(color(p.fg_link))
            .hover(|s| s.underline())
            .child(octicon(Octicon::ArrowLeft, p.fg_link))
            .child("All stars"),
        account,
        Route::Profile { login: login.to_string(), tab: ProfileTab::Stars },
    );

    let title = list.map_or_else(|| slug.to_string(), |l| l.name.clone());
    let desc = list.and_then(|l| l.description.as_deref()).map(one_line).filter(|d| !d.is_empty());
    let count = list.map(|l| repo_count_label(l.items.total_count));
    let is_private = list.is_some_and(|l| l.is_private);

    let actions =
        list.filter(|_| is_viewer).cloned().map(|item| {
            let edit_item = item.clone();
            let del_item = item;
            let del_login = login.to_string();
            hstack(8.)
                .child(
                    Button::new("edit-star-list")
                        .small()
                        .label("Edit list")
                        .on_click(move |_, window, cx| open_list_dialog(account, Some(edit_item.clone()), window, cx)),
                )
                .child(Button::new("delete-star-list").small().danger().label("Delete").on_click(
                    move |_, window, cx| confirm_delete_list(account, &del_login, del_item.clone(), window, cx),
                ))
        });

    vstack(8.)
        .pt(px(24.))
        .pb(px(16.))
        .border_b_1()
        .border_color(color(p.border_default))
        .child(div().flex().child(back))
        .child(
            hstack(8.)
                .child(div().text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).child(title))
                .when(is_private, |d| d.child(private_mark(cx)))
                .child(div().flex_1())
                .children(actions),
        )
        .when_some(desc, |d, text| d.child(div().text_size(px(14.)).text_color(color(p.fg_muted)).child(text)))
        .when_some(count, |d, text| d.child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(text)))
        .into_any_element()
}

/// Opens the "Create list" or "Edit list" dialog.
pub fn open_list_dialog(account: u64, editing: Option<StarList>, window: &mut Window, cx: &mut App) {
    let title = if editing.is_some() { "Edit list" } else { "Create list" };
    let view = cx.new(|cx| ListDialog::new(account, editing, window, cx));
    window.open_dialog(cx, move |dialog, _, _| {
        dialog.title(title).w(px(460.)).on_ok(|_, _, _| false).keyboard(true).child(view.clone())
    });
}

/// Asks for confirmation before deleting a star list, clarifying that starred repos stay starred.
pub fn confirm_delete_list(account: u64, login: &str, list: StarList, window: &mut Window, cx: &mut App) {
    if hub(cx).read(cx).engine.has_scope(account, SCOPE) != Some(true) {
        open_list_dialog(account, Some(list), window, cx);
        return;
    }
    let title = format!("Delete \"{}\"?", list.name);
    let list_id = list.id;
    let login = login.to_string();
    window.open_alert_dialog(cx, move |dialog, _, _| {
        let list_id = list_id.clone();
        let login = login.clone();
        dialog
            .title(title.clone())
            .description("This deletes the list, but the repositories in it stay starred.")
            .show_cancel(true)
            .ok_text("Delete")
            .on_ok(move |_, _, cx| {
                let _ = hub(cx).read(cx).engine.act(
                    account,
                    Action::Me { change: MeChange::StarList(StarListChange::Delete { list_id: list_id.clone() }) },
                );
                let route = Route::Profile { login: login.clone(), tab: ProfileTab::Stars };
                hub(cx).clone().update(cx, |hub, cx| hub.open_as(How::Here, account, route, cx));
                true
            })
    });
}

/// Dialog view for creating or editing a star list.
pub(crate) struct ListDialog {
    account: u64,
    editing_id: Option<String>,
    name: Entity<InputState>,
    description: Entity<TextareaState>,
    is_private: bool,
}

impl ListDialog {
    pub(crate) fn new(account: u64, editing: Option<StarList>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let init_name = editing.as_ref().map(|l| l.name.clone()).unwrap_or_default();
        let init_desc = editing.as_ref().and_then(|l| l.description.clone()).unwrap_or_default();
        let is_private = editing.as_ref().is_some_and(|l| l.is_private);
        let editing_id = editing.map(|l| l.id);

        let name = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("Name this list");
            if !init_name.is_empty() {
                s = s.default_value(init_name);
            }
            s
        });
        cx.subscribe_in(&name, window, |this: &mut Self, state, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                let val = state.read(cx).value();
                if val.chars().count() > MAX_LIST_NAME_LEN {
                    let clipped: String = val.chars().take(MAX_LIST_NAME_LEN).collect();
                    state.update(cx, |s, cx| s.set_value(clipped, window, cx));
                }
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.submit(window, cx),
            _ => {}
        })
        .detach();

        let description = cx.new(|cx| {
            let mut s = TextareaState::new(window, cx).placeholder("Write a description").rows(3);
            if !init_desc.is_empty() {
                s = s.default_value(init_desc);
            }
            s
        });
        cx.subscribe_in(&description, window, |_, state, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) {
                let val = state.read(cx).value();
                if val.chars().count() > MAX_LIST_DESC_LEN {
                    let clipped: String = val.chars().take(MAX_LIST_DESC_LEN).collect();
                    state.update(cx, |s, cx| s.set_value(clipped, window, cx));
                }
                cx.notify();
            }
        })
        .detach();

        if hub(cx).read(cx).engine.has_scope(account, SCOPE) == Some(true) {
            name.update(cx, |s, cx| s.focus(window, cx));
        }

        Self { account, editing_id, name, description, is_private }
    }

    pub(crate) fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if hub(cx).read(cx).engine.has_scope(self.account, SCOPE) != Some(true) {
            return;
        }
        let name = self.name.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        let desc = self.description.read(cx).value().trim().to_string();
        let description = (!desc.is_empty()).then_some(desc);
        let change = match &self.editing_id {
            Some(list_id) => {
                StarListChange::Update { list_id: list_id.clone(), name, description, is_private: self.is_private }
            }
            None => StarListChange::Create { name, description, is_private: self.is_private },
        };
        let _ = hub(cx).read(cx).engine.act(self.account, Action::Me { change: MeChange::StarList(change) });
        window.close_dialog(cx);
    }
}

impl Render for ListDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let body = vstack(14.).py(px(8.));
        if hub(cx).read(cx).engine.has_scope(self.account, SCOPE) != Some(true) {
            let account = self.account;
            let words =
                format!("To manage star lists, sign in again so Oxel can {}.", github::scopes::meanings(&[SCOPE]));
            let sign_in =
                Button::new("list-sign-in").primary().label("Sign in again").on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    let ask = SignInAgain { account: Some(account), add: vec![SCOPE.into()], give_up: vec![] };
                    window.dispatch_action(Box::new(ask), cx);
                });
            let cancel = Button::new("list-cancel").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx));
            return body
                .child(div().text_size(px(14.)).child(words))
                .child(hstack(8.).justify_end().child(cancel).child(sign_in));
        }

        let name_len = self.name.read(cx).value().chars().count();
        let desc_len = self.description.read(cx).value().chars().count();
        let can_save = !self.name.read(cx).value().trim().is_empty();
        let verb = if self.editing_id.is_some() { "Save" } else { "Create" };

        body.child(
            vstack(4.)
                .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child("Name"))
                .child(Input::new(&self.name).aria_label("Name this list"))
                .when(name_len >= MAX_LIST_NAME_LEN - 10, |d| {
                    let tint = if name_len >= MAX_LIST_NAME_LEN { p.fg_attention } else { p.fg_muted };
                    d.child(
                        div()
                            .flex()
                            .justify_end()
                            .text_size(px(12.))
                            .text_color(color(tint))
                            .child(format!("{name_len} / {MAX_LIST_NAME_LEN}")),
                    )
                }),
        )
        .child(
            vstack(4.)
                .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child("Description"))
                .child(Textarea::new(&self.description).aria_label("Description"))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .text_size(px(12.))
                        .text_color(color(if desc_len >= MAX_LIST_DESC_LEN { p.fg_attention } else { p.fg_muted }))
                        .child(format!("{desc_len} / {MAX_LIST_DESC_LEN}")),
                ),
        )
        .child(Checkbox::new("list-private").label("Private").checked(self.is_private).on_click(cx.listener(
            |this, checked, _, cx| {
                this.is_private = *checked;
                cx.notify();
            },
        )))
        .child(
            hstack(8.)
                .justify_end()
                .pt(px(4.))
                .child(Button::new("list-cancel").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
                .child(
                    Button::new("list-save")
                        .primary()
                        .label(verb)
                        .disabled(!can_save)
                        .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                ),
        )
    }
}

/// Label for a list row in the repository Star menu.
/// When a list has more than 100 items and the repo was not in the first 100, membership isn't
/// known without paging, so we show a hint instead of presenting it as unchecked.
pub(crate) fn menu_item_label(list: &RepoStarListNode, answer: &RepoStarListsAnswer) -> String {
    let base = if list.is_private { format!("{} (Private)", list.name) } else { list.name.clone() };
    if answer.is_truncated(list) { format!("{base} (not checked: more than 100)") } else { base }
}

/// The small dropdown arrow beside a repository's Star button, listing the viewer's star lists.
pub fn repo_star_menu(account: u64, repo: &str, starred: bool, cx: &App) -> impl IntoElement + use<> {
    let want = star_lists::for_repo(repo);
    let has_scope = hub(cx).read(cx).engine.has_scope(account, SCOPE) == Some(true);
    let saved = hub(cx).read(cx).saved::<RepoStarListsAnswer>(account, &want);
    let state = hub(cx).read(cx).engine.page_state(account, &want.key());
    let repo_name = repo.to_string();

    Button::new("star-lists-menu")
        .small()
        .accessibility_label("Add to lists")
        .icon(Octicon::TriangleDown)
        .dropdown_menu(move |mut menu, _, cx| {
            if !has_scope {
                let words = format!("Sign in again so Oxel can {}.", github::scopes::meanings(&[SCOPE]));
                return menu.min_w(px(240.)).label("Lists").item(PopupMenuItem::new(words).disabled(true)).item(
                    menu_item("Sign in again…", Octicon::Person).on_click(move |_, window, cx| {
                        let ask = SignInAgain { account: Some(account), add: vec![SCOPE.into()], give_up: vec![] };
                        window.dispatch_action(Box::new(ask), cx);
                    }),
                );
            }
            // Ask on open so lists stay fresh without touching RepoHead.
            hub(cx).read(cx).engine.want(account, star_lists::for_repo(&repo_name), Priority::Now, 60);
            menu = menu.min_w(px(220.)).label("Lists");
            let Some(answer) = &saved else {
                if let Some(err) = &state.error {
                    let retry_repo = repo_name.clone();
                    return menu.item(PopupMenuItem::new(refused::sentence(&refused::why(err))).disabled(true)).item(
                        menu_item("Try again", Octicon::Sync).on_click(move |_, _, cx| {
                            hub(cx).read(cx).engine.want(account, star_lists::for_repo(&retry_repo), Priority::Now, 0);
                        }),
                    );
                }
                return menu.item(PopupMenuItem::new("Loading lists…").disabled(true));
            };
            let item_id = answer.repository.as_ref().map(|r| r.id.clone()).unwrap_or_default();
            let lists: Vec<_> =
                answer.viewer.as_ref().map(|v| v.lists.nodes.iter().flatten().cloned().collect()).unwrap_or_default();
            if lists.is_empty() {
                menu = menu.item(PopupMenuItem::new("No lists yet").disabled(true));
            } else {
                for list in lists {
                    let in_list = answer.contains(&list);
                    let unchecked = answer.is_truncated(&list);
                    let label = menu_item_label(&list, answer);
                    let repo_for_click = repo_name.clone();
                    let item_id = item_id.clone();
                    let list_id = list.id.clone();
                    let item = PopupMenuItem::new(label)
                        .when(!unchecked, |i| i.checked(in_list))
                        .disabled(item_id.is_empty())
                        .on_click(move |_, _, cx| {
                            // If membership wasn't checked (>100 items), clicking adds it.
                            let removing = in_list && !unchecked;
                            let (add, remove) = if removing {
                                (vec![], vec![list_id.clone()])
                            } else {
                                (vec![list_id.clone()], vec![])
                            };
                            let change = StarListChange::SetRepo {
                                repo: repo_for_click.clone(),
                                item_id: item_id.clone(),
                                add,
                                remove,
                                star: !starred && !removing,
                            };
                            let _ =
                                hub(cx).read(cx).engine.act(account, Action::Me { change: MeChange::StarList(change) });
                        });
                    menu = menu.item(item);
                }
            }
            menu.separator().item(menu_item("Create list…", Octicon::Plus).on_click(move |_, window, cx| {
                open_list_dialog(account, None, window, cx);
            }))
        })
}
