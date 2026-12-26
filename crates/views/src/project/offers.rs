//! Project commands and the menu for one item. Only the palette follows selection.
use super::{
    ProjectPage,
    model::{self, Cell, ItemKind},
    ops::{is_pending, move_to_end},
};
use crate::page::{Question, action};
use github::projects::Field;
use gpui_kit::*;
use sync::projects::ProjectChange;
use ui::{Octicon, PopupMenu, WindowExt, menu_item};

#[derive(Clone, PartialEq)]
pub(super) struct Offer {
    pub id: &'static str,
    pub name: String,
    pub icon: Octicon,
    pub menu: bool,
    project: String,
    row: Option<String>,
    what: What,
}
#[derive(Clone, PartialEq)]
enum What {
    Web,
    Status,
    ArchivePage,
    Fields,
    Settings,
    Charts,
    Workflows,
    Close(String),
    Add,
    Filter(u64, String, bool),
    Open(bool),
    Copy(String),
    Set(Field),
    Convert,
    Change(ProjectChange),
    Delete(String, bool),
}

impl ProjectPage {
    pub(super) fn offers(&self, row: Option<&str>) -> Vec<Offer> {
        use What::*;
        let mut all = vec![];
        let project = self.project.as_ref();
        let mut add = |id, name: &str, icon, what, menu| {
            all.push(Offer {
                id,
                name: name.into(),
                icon,
                what,
                menu,
                project: project.map(|p| p.id.clone()).unwrap_or_default(),
                row: row.map(str::to_string),
            })
        };
        let Some(id) = row else {
            add("open-project-github", "Open on github.com", Octicon::LinkExternal, Web, false);
            if project.is_some() {
                add("project-charts", "Charts", Octicon::Graph, Charts, true);
                add("project-workflows", "Workflows", Octicon::Pulse, Workflows, true);
                add("project-status", "Status updates", Octicon::Pulse, Status, true);
                add("project-archive", "Archived items", Octicon::Archive, ArchivePage, true);
            }
            if self.can_update() {
                add("project-fields", "Fields…", Octicon::Project, Fields, true);
                add("project-settings", "Settings…", Octicon::Gear, Settings, true);
                let Some(p) = project else { return all };
                if p.closed {
                    add(
                        "reopen-project",
                        "Reopen project",
                        Octicon::Project,
                        Change(ProjectChange::Close { closed: false }),
                        true,
                    );
                } else {
                    add("close-project", "Close project…", Octicon::Archive, Close(p.title.clone()), true);
                }
                if self.adding.is_none() {
                    add("add-item", "Add item", Octicon::Plus, Add, false);
                }
            }
            if self.filter_is_modified() {
                let filter = |save| Filter(self.active_view_number(), self.active_filter(), save);
                add("discard-filter", "Discard", Octicon::Undo, filter(false), false);
                if self.can_update() && self.active_view().is_some_and(|v| !is_pending(&v.id)) {
                    add("save-filter", "Save to view", Octicon::Filter, filter(true), false);
                }
            }
            return all;
        };
        let Some(item) = self.item_by_id(id).filter(|_| !is_pending(id)) else { return all };
        let draft = matches!(model::title_cell(item), Cell::Title { kind: ItemKind::Draft, .. });
        let route = self.layout.item_route(id);
        if route.is_some() || draft {
            add("open-item", "Open", Octicon::LinkExternal, Open(false), true);
        }
        if let Some(r) = route {
            add("open-item-tab", "Open in new tab", Octicon::TabExternal, Open(true), true);
            add("copy-item", "Copy link", Octicon::Copy, Copy(r.url()), true);
        }
        if !self.can_update() {
            return all;
        }
        if item.kind != "REDACTED" {
            for f in self.editable_picker_fields(item) {
                let icon = if f.data_type == "ITERATION" { Octicon::Iterations } else { Octicon::SingleSelect };
                add("set-field", &format!("Set {}…", f.name), icon, Set(f), true);
            }
        }
        if !self.is_sorted() {
            let order: Vec<_> = self.items.iter().map(|i| i.id.clone()).collect();
            if let Some(change) = move_to_end(id, &order, true) {
                add("move-top", "Move to top", Octicon::MoveToTop, Change(change), true);
            }
            if let Some(change) = move_to_end(id, &order, false) {
                add("move-bottom", "Move to bottom", Octicon::MoveToBottom, Change(change), true);
            }
        }
        if draft {
            add("convert-item", "Convert to issue…", Octicon::IssueOpened, Convert, true);
        }
        add("archive-item", "Archive", Octicon::Archive, Change(ProjectChange::Archive { item: id.into() }), true);
        add(
            "delete-item",
            "Delete from project…",
            Octicon::Trash,
            Delete(self.item_title(id), item.kind == "DRAFT_ISSUE"),
            true,
        );
        all
    }

    pub(super) fn build_item_menu(&self, id: String, menu: PopupMenu, view: WeakEntity<Self>) -> PopupMenu {
        Self::offer_menu(menu, &self.offers(Some(&id)), &view)
    }
    pub(super) fn offer_menu(mut menu: PopupMenu, offers: &[Offer], view: &WeakEntity<Self>) -> PopupMenu {
        // Opening, fields, order, and what changes the item stand apart.
        let group = |id: &str| match id {
            "set-field" => 1,
            "move-top" | "move-bottom" => 2,
            "convert-item" | "archive-item" | "delete-item" => 3,
            _ => 0,
        };
        let mut last = offers.first().map_or(0, |o| group(o.id));
        for o in offers.iter().cloned() {
            if group(o.id) != std::mem::replace(&mut last, group(o.id)) {
                menu = menu.separator();
            }
            let view = view.clone();
            let item = menu_item(o.name.clone(), o.icon);
            let item = if matches!(o.what, What::Delete(..)) { item.danger() } else { item };
            menu = menu.item(item.on_click(move |_, w, cx| {
                let _ = view.update(cx, |this, cx| this.take(&o, false, false, w, cx));
            }));
        }
        menu
    }
    pub(super) fn page_actions(&self, cx: &mut Context<Self>) -> Vec<crate::PageAction> {
        let mut all = self.offers(None);
        if let Some(id) = &self.selected {
            all.extend(self.offers(Some(id)));
        }
        all.into_iter()
            .map(|o| action(o.id, o.name.clone(), o.icon, cx, move |this, w, cx| this.take(&o, true, false, w, cx)))
            .collect()
    }
    pub(super) fn take(&mut self, o: &Offer, selected: bool, confirmed: bool, w: &mut Window, cx: &mut Context<Self>) {
        use What::*;
        if (selected && o.row.is_some() && self.selected != o.row) || !self.offers(o.row.as_deref()).contains(o) {
            w.push_notification(
                ui::Notification::warning("The project or selection has changed. Choose the command again."),
                cx,
            );
            return;
        }
        let ask = |question: Question, ok, w: &mut Window, cx: &mut Context<Self>| {
            let (view, o) = (cx.weak_entity(), o.clone());
            question.ask(ok, w, cx, move |w, cx| {
                let _ = view.update(cx, |this, cx| this.take(&o, selected, true, w, cx));
            });
        };
        let id = || o.row.clone().unwrap();
        match o.what.clone() {
            Web => crate::leave(&self.github_url(), crate::Gap::SamePage, cx),
            Status => self.toggle_status_panel(w, cx),
            ArchivePage => self.open_archive(cx),
            Fields => self.open_fields(cx),
            Settings => self.open_settings(cx),
            Charts => self.show_report(false, cx),
            Workflows => self.show_report(true, cx),
            Add => self.start_add_shortcut(w, cx),
            Filter(_, _, true) => self.save_filter(cx),
            Filter(_, _, false) => self.discard_filter(w, cx),
            Open(bg) => self.open_item_by_id(&id(), bg, w, cx),
            Copy(url) => cx.write_to_clipboard(ClipboardItem::new_string(url)),
            Set(field) => {
                if selected {
                    self.menu_at = None;
                }
                self.open_field_picker(id(), field, None, w, cx);
                if selected {
                    self.picker_at = None;
                }
            }
            Convert => {
                if selected {
                    self.menu_at = None;
                }
                self.open_convert_for_item(&id(), w, cx);
                if selected {
                    self.picker_at = None;
                }
            }
            Change(change) => self.act(change, cx),
            Delete(_, _) if confirmed => self.act(ProjectChange::Delete { item: id() }, cx),
            Close(_) if confirmed => self.act(ProjectChange::Close { closed: true }, cx),
            Delete(title, draft) => ask(
                Question {
                    title: format!("Delete \"{title}\" from project?"),
                    about: if draft {
                        "The draft is only in this project, so it's gone for good."
                    } else {
                        "This removes it from the project. The issue or pull request itself stays."
                    }
                    .into(),
                    danger: true,
                },
                "Delete",
                w,
                cx,
            ),
            Close(title) => ask(
                Question {
                    title: format!("Close \"{title}\"?"),
                    about: "Closed projects can be reopened at any time.".into(),
                    danger: false,
                },
                "Close project",
                w,
                cx,
            ),
        }
    }
}

#[cfg(test)]
mod offer_checks {
    use super::*;
    use crate::{
        Page,
        code::testing::{self, Opened},
    };
    use core::prelude::v1::test;

    #[gpui_kit::test]
    fn archive_needs_permission_and_the_same_row(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        testing::install(dir.path(), cx);
        let store = cx.update(|cx| crate::hub(cx).read(cx).store.clone());

        use sync::projects;
        let items = projects::items("ana", 1, "", None);
        store
            .save_page(
                1,
                &items.key(),
                r#"{"repositoryOwner":{"projectV2":{"items":{"totalCount":1,"nodes":[{"id":"I","type":"ISSUE"}]}}}}"#,
                None,
                None,
            )
            .unwrap();
        store
            .save_page(
                1,
                &projects::project("ana", 1).key(),
                r#"{"repositoryOwner":{"projectV2":{"id":"P","viewerCanUpdate":true}}}"#,
                None,
                None,
            )
            .unwrap();
        let page = Opened::new(cx, |w, cx| ProjectPage::new(1, "ana".into(), false, 1, None, w, cx));
        let archive = page.update(cx, |p, _, cx| {
            p.project.as_mut().unwrap().viewer_can_update = false;
            assert!(!p.offers(None).iter().any(|a| a.id == "project-settings"));
            for id in ["project-charts", "project-workflows"] {
                assert!(p.offers(None).iter().any(|a| a.id == id));
            }
            p.selected = Some("I".into());
            assert!(!p.actions(cx).iter().any(|a| a.id == "archive-item"));
            p.project.as_mut().unwrap().viewer_can_update = true;
            assert!(p.offers(None).iter().any(|a| a.id == "project-settings"));
            p.actions(cx).into_iter().find(|a| a.id == "archive-item").unwrap()
        });
        page.update(cx, |p, _, _| p.selected = None);
        page.run(cx, &archive);
        assert_eq!(store.outbox(Some(1)).unwrap().len(), 0);
        page.update(cx, |p, _, _| p.selected = Some("I".into()));
        page.run(cx, &archive);
        assert_eq!(store.outbox(Some(1)).unwrap().len(), 1);
    }

    #[gpui_kit::test]
    fn linked_repos_come_first_and_partial_add_refusal_names_the_field(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        testing::install(dir.path(), cx);
        let store = cx.update(|cx| crate::hub(cx).read(cx).store.clone());

        use sync::projects::{self, NewValue};
        store
            .save_page(
                1,
                &projects::project("ana", 1).key(),
                r#"{"repositoryOwner":{"projectV2":{"id":"P","viewerCanUpdate":true,"repositories":{"nodes":[{"nameWithOwner":"ana/linked"}]},"fields":{"nodes":[{"__typename":"ProjectV2SingleSelectField","id":"F_ST","name":"Status","dataType":"SINGLE_SELECT","options":[]}]}}}}"#,
                None,
                None,
            )
            .unwrap();
        store
            .save_page(
                1,
                &projects::items("ana", 1, "", None).key(),
                r#"{"repositoryOwner":{"projectV2":{"items":{"totalCount":1,"nodes":[{"id":"I","type":"ISSUE","content":{"__typename":"Issue","id":"N","title":"Hi","repository":{"nameWithOwner":"ana/other"}}}]}}}}"#,
                None,
                None,
            )
            .unwrap();
        let entry = store
            .queue(
                1,
                &serde_json::to_string(&sync::Action::Project {
                    owner: "ana".into(),
                    number: 1,
                    project: "P".into(),
                    change: ProjectChange::SetAdded {
                        item: "I".into(),
                        field: "F_ST".into(),
                        value: NewValue::Choice("O1".into()),
                    },
                })
                .unwrap(),
            )
            .unwrap();
        store.fail(1, entry, "cannot set status").unwrap();

        let page = Opened::new(cx, |w, cx| ProjectPage::new(1, "ana".into(), false, 1, None, w, cx));
        page.update(cx, |p, _, cx| {
            assert_eq!(p.project_repos(), vec!["ana/linked", "ana/other"]);
            let refused = p.refused_changes(cx);
            assert_eq!(refused.len(), 1);
            assert_eq!(refused[0].1, "Added, but GitHub refused Status");
        });
    }
}
