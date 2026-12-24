//! The list header and its pickers.

use super::*;
use crate::picker::{PickerEvent, PickerFooter, PickerItem, PickerVisual};
use github::models::{Label, Milestone, User};
use sync::{Want, editing};
use ui::{DropdownMenu, PopupMenuItem, Tooltip};

const ONE: &str = "Choose from one repository only";

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Field {
    Label,
    Milestone,
    Assign,
}

const FIELDS: [(Field, &str); 3] =
    [(Field::Label, "Label"), (Field::Milestone, "Milestone"), (Field::Assign, "Assign")];

impl Field {
    pub(super) fn want(self, repo: &str) -> Want {
        match self {
            Self::Label => editing::labels(repo),
            Self::Milestone => editing::milestones(repo),
            Self::Assign => editing::assignees(repo),
        }
    }

    fn names(self, row: &Target) -> &[String] {
        match self {
            Self::Label => &row.labels,
            Self::Assign => &row.assignees,
            Self::Milestone => &[],
        }
    }

    fn count(self, rows: &[Target], name: &str) -> usize {
        rows.iter().filter(|r| self.names(r).iter().any(|s| s.eq_ignore_ascii_case(name))).count()
    }
}

impl Many {
    pub(super) fn single(&self) -> Option<String> {
        let rows = self.choice.targets();
        let repo = &rows.first()?.repo;
        rows.iter().all(|r| r.repo.eq_ignore_ascii_case(repo)).then(|| repo.clone())
    }

    pub(super) fn options(&self, field: Field, repo: &str, cx: &App) -> Vec<PickerItem> {
        let store = &hub(cx).read(cx).store;
        let key = field.want(repo).key();
        let rows = self.choice.targets();
        let detail = |name: &str, otherwise: Option<String>| {
            let count = field.count(&rows, name);
            if count > 0 && count < rows.len() { Some(format!("on {count} of {}", rows.len())) } else { otherwise }
        };
        match field {
            Field::Label => store
                .list::<Label>(self.account, &key)
                .ok()
                .flatten()
                .unwrap_or_default()
                .into_iter()
                .map(|label| PickerItem {
                    detail: detail(&label.name, label.description),
                    id: label.name.clone(),
                    title: label.name,
                    visual: PickerVisual::Color(u32::from_str_radix(&label.color, 16).unwrap_or(cx.palette().fg_muted)),
                })
                .collect(),
            Field::Assign => store
                .list::<User>(self.account, &key)
                .ok()
                .flatten()
                .unwrap_or_default()
                .into_iter()
                .map(|user| PickerItem {
                    detail: detail(&user.login, user.name),
                    id: user.login.clone(),
                    title: user.login,
                    visual: PickerVisual::Avatar { account: self.account, url: user.avatar_url },
                })
                .collect(),
            Field::Milestone => store
                .list::<Milestone>(self.account, &key)
                .ok()
                .flatten()
                .unwrap_or_default()
                .into_iter()
                .map(|m| PickerItem {
                    id: m.number.to_string(),
                    title: m.title,
                    detail: None,
                    visual: PickerVisual::Icon(Octicon::Milestone),
                })
                .collect(),
        }
    }

    pub(super) fn pick(&mut self, field: Field, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = self.single() else { return };
        let rows = self.choice.targets();
        let multi = field != Field::Milestone;
        let (title, placeholder) = match field {
            Field::Label => ("Labels", "Filter labels"),
            Field::Assign => ("Assignees", "Filter people"),
            Field::Milestone => ("Milestone", "Filter milestones"),
        };
        let before: Vec<_> =
            field.names(&rows[0]).iter().filter(|name| field.count(&rows, name) == rows.len()).cloned().collect();
        let footer = (!multi).then(|| PickerFooter { label: "Clear milestone".into(), icon: Some(Octicon::X) });
        hub(cx).read(cx).engine.want(self.account, field.want(&repo), Priority::Now, 600);
        let items = self.options(field, &repo, cx);
        let picker =
            cx.new(|cx| Picker::new(title, placeholder, multi, items, before.clone(), window, cx).with_footer(footer));
        self.picker = Some((field, repo.clone(), picker.clone()));
        cx.subscribe_in(&picker, window, move |this, p, event: &PickerEvent, window, cx| {
            if !this.picker.as_ref().is_some_and(|(_, _, open)| open == p) {
                return;
            }
            this.picker = None;
            this.focus.focus(window, cx);
            cx.notify();
            if this.single().as_ref() != Some(&repo) {
                return;
            }
            let wish = match event {
                PickerEvent::Footer => Some(Wish::Milestone(None)),
                PickerEvent::Close(now) if !multi => this
                    .options(field, &repo, cx)
                    .into_iter()
                    .find(|i| Some(&i.id) == now.first())
                    .and_then(|i| Some(Wish::Milestone(Some((i.id.parse().ok()?, i.title))))),
                PickerEvent::Close(now) => {
                    let difference = |a: &[String], b: &[String]| {
                        a.iter().filter(|s| !b.iter().any(|v| v.eq_ignore_ascii_case(s))).cloned().collect::<Vec<_>>()
                    };
                    let (add, remove) = (difference(now, &before), difference(&before, now));
                    if add.is_empty() && remove.is_empty() {
                        None
                    } else if field == Field::Label {
                        Some(Wish::Labels { add, remove })
                    } else {
                        Some(Wish::Assign { add, remove })
                    }
                }
            };
            if let Some(wish) = wish {
                this.ask(wish, window, cx);
            }
        })
        .detach();
        cx.notify();
    }

    fn menu_item(label: &'static str, wish: Wish, view: WeakEntity<Self>) -> PopupMenuItem {
        PopupMenuItem::new(label).on_click(move |_, window, cx| {
            let _ = view.update(cx, |m, cx| {
                m.ask(wish.clone(), window, cx);
            });
        })
    }

    fn controls(&self, window: &Window, cx: &Context<Self>) -> Div {
        let rows = self.choice.targets();
        let can_close = rows.iter().any(|r| r.open);
        let can_open = rows.iter().any(|r| !r.open && !r.merged);
        let pulls = rows.iter().all(|r| r.pull);
        let mark = cx.weak_entity();
        let states =
            Button::new("mark-as").label("Mark as").dropdown_caret(true).dropdown_menu(move |mut menu, _, _| {
                let item = |label, wish, disabled| Self::menu_item(label, wish, mark.clone()).disabled(disabled);
                if pulls {
                    menu = menu.item(item("Closed", Wish::Close("completed"), !can_close));
                } else {
                    menu = menu.item(item("Completed", Wish::Close("completed"), !can_close)).item(item(
                        "Not planned",
                        Wish::Close("not_planned"),
                        !can_close,
                    ));
                }
                menu.item(item("Open", Wish::Reopen, !can_open))
            });
        let narrow = window.viewport_size().width < px(900.);
        let disabled = self.single().is_none();
        let mut row = hstack(8.)
            .flex_1()
            .child(self.tick(&cx.entity(), None, "", true))
            .child(format!("{} selected", rows.len()))
            .child(states);
        if !narrow {
            for (field, title) in FIELDS {
                row = row.child(
                    Button::new(title)
                        .label(title)
                        .disabled(disabled)
                        .when(disabled, |b| b.tooltip(ONE))
                        .on_click(cx.listener(move |m, _, window, cx| m.pick(field, window, cx))),
                );
            }
        }
        let view = cx.weak_entity();
        let more = Button::new("more-changes")
            .icon(Octicon::KebabHorizontal)
            .accessibility_label("More actions")
            .dropdown_menu(move |mut menu, _, _| {
                if narrow {
                    for (field, title) in FIELDS {
                        let view = view.clone();
                        if disabled {
                            menu = menu.item(
                                PopupMenuItem::element(move |_, _| {
                                    div()
                                        .id(title)
                                        .w_full()
                                        .child(title)
                                        .tooltip(|window, cx| Tooltip::new(ONE).build(window, cx))
                                })
                                .accessibility_label(title)
                                .disabled(true),
                            );
                            continue;
                        }
                        menu = menu.item(PopupMenuItem::new(title).on_click(move |_, window, cx| {
                            let _ = view.update(cx, |m, cx| m.pick(field, window, cx));
                        }));
                    }
                    menu = menu.separator();
                }
                for (label, wish) in [
                    ("Mark as read", Wish::Read),
                    ("Subscribe", Wish::Subscribe(true)),
                    ("Unsubscribe", Wish::Subscribe(false)),
                ] {
                    menu = menu.item(Self::menu_item(label, wish, view.clone()));
                }
                menu
            });
        row.child(div().flex_1()).child(more)
    }
}

impl Render for Many {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let height = if self.search { 49. } else { 48. };
        let content = if let Some(wish) = self.wish.clone() {
            self.question(&wish, cx).into_any_element()
        } else {
            self.controls(window, cx).into_any_element()
        };
        hstack(8.)
            .relative()
            .flex_none()
            .w_full()
            .min_h(px(height))
            .px(px(16.))
            .bg(color(p.bg_muted))
            .border_color(color(p.border_default))
            .when(self.search, |d| d.border_b_1())
            .when(!self.search, |d| d.border_1().rounded_t(px(6.)))
            .child(content)
            .children(self.picker.as_ref().map(|(_, _, picker)| {
                deferred(div().absolute().right(px(8.)).top(px(height)).child(picker.clone())).with_priority(2)
            }))
    }
}
