//! What the user does with a saved search: its look, its menu, naming and deleting. Both lists use it.

use crate::{
    bits::{hstack, vstack},
    hub,
};
use gpui_kit::{component::Icon, prelude::*, *};
use settings::{SEARCH_COLORS, SEARCH_ICONS, SavedSearch, SettingsError};
use ui::{
    ActiveLook, Button, ButtonVariant, ButtonVariants, ContextMenuExt, DropdownMenu, Input, InputEvent, InputState,
    Octicon, Palette, PopupMenu, WindowExt, color, menu_item,
};

fn icon(name: &str) -> Octicon {
    match name {
        "bug" => Octicon::Bug,
        "flame" => Octicon::Flame,
        "star" => Octicon::Star,
        "eye" => Octicon::Eye,
        "rocket" => Octicon::Rocket,
        "zap" => Octicon::Zap,
        "clock" => Octicon::Clock,
        "shield" => Octicon::Shield,
        "tag" => Octicon::Tag,
        "people" => Octicon::People,
        "heart" => Octicon::Heart,
        _ => Octicon::Bookmark,
    }
}

pub fn look(search: &SavedSearch, p: &Palette) -> (Octicon, u32) {
    let tint = match search.color.as_str() {
        "blue" => p.fg_accent,
        "green" => p.fg_success,
        "yellow" => p.fg_attention,
        "orange" => p.fg_severe,
        "red" => p.fg_danger,
        "purple" => p.fg_done,
        _ => p.fg_muted,
    };
    (icon(&search.icon), tint)
}

pub fn filter(name: String, search: &SavedSearch, p: &Palette) -> ui::PopupMenuItem {
    let (symbol, tint) = look(search, p);
    menu_item(name, None).icon(Icon::from(symbol).size(px(16.)).mr(px(4.)).text_color(color(tint)))
}

pub fn delete(name: String, window: &mut Window, cx: &mut App) {
    window.open_alert_dialog(cx, move |dialog, _, _| {
        let name = name.clone();
        dialog
            .title(format!("Delete the saved search \"{name}\"?"))
            .description("The search is removed from your settings. Nothing changes on GitHub.")
            .show_cancel(true)
            .ok_text("Delete search")
            .ok_variant(ButtonVariant::Danger)
            .on_ok(move |_, _, cx| {
                remove(&name, cx);
                true
            })
    });
}

fn remove(name: &str, cx: &mut App) {
    hub(cx).clone().update(cx, |hub, cx| hub.change_settings(|file| file.remove_search(name), cx));
}

#[derive(Clone)]
struct Options {
    name: String,
    previous: Option<String>,
    next: Option<String>,
    horizontal: bool,
}

pub fn controls(
    row: Stateful<Div>,
    list: &[(String, SavedSearch)],
    i: usize,
    chosen: bool,
    horizontal: bool,
) -> AnyElement {
    let options = Options {
        name: list[i].0.clone(),
        previous: i.checked_sub(1).map(|j| list[j].0.clone()),
        next: list.get(i + 1).map(|item| item.0.clone()),
        horizontal,
    };
    let group = SharedString::from(format!("saved-{i}"));
    let click = options.clone();
    let button = Button::new("options")
        .ghost()
        .xsmall()
        .icon(Octicon::KebabHorizontal)
        .accessibility_label(format!("Options for {}", options.name))
        .dropdown_menu(move |menu, window, cx| click.menu(menu, window, cx));
    row.group(group.clone())
        .child(
            div()
                .id("options-wrap")
                .flex_none()
                .when(!chosen, |d| d.invisible().group_hover(group, |s| s.visible()))
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(button),
        )
        .context_menu(move |menu, window, cx| options.menu(menu, window, cx))
        .into_any_element()
}

fn style(name: &str, icon: Option<&str>, color: Option<&str>, alert: Option<bool>, cx: &mut App) {
    hub(cx).clone().update(cx, |hub, cx| hub.change_settings(|file| file.style_search(name, icon, color, alert), cx));
}

pub(crate) fn move_past(name: &str, neighbor: &str, forward: bool, cx: &mut App) {
    hub(cx).clone().update(cx, |hub, cx| {
        let all = &hub.settings.searches;
        let Some(i) = all.iter().position(|(key, _)| key == neighbor) else { return };
        // The next visible row can have hidden rows on either side.
        let before = all.get(i + usize::from(forward)).map(|(key, _)| key.clone());
        hub.change_settings(|file| file.move_search(name, before.as_deref()), cx);
    });
}

impl Options {
    fn menu(&self, menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
        let Some((_, search)) = hub(cx).read(cx).settings.searches.iter().find(|(name, _)| name == &self.name).cloned()
        else {
            return menu;
        };
        let name = self.name.clone();
        // On the left an icon, also an empty one, takes the place of the check mark.
        let menu = menu.check_side(component::Side::Right);
        let mut menu =
            menu.item(menu_item("Rename…", None).on_click(move |_, window, cx| rename(name.clone(), window, cx)));
        for (title, values, current) in
            [("Icon", SEARCH_ICONS.as_slice(), search.icon), ("Color", SEARCH_COLORS.as_slice(), search.color)]
        {
            let name = self.name.clone();
            let icons = title == "Icon";
            menu = menu.submenu(title, window, cx, move |menu, _, _| {
                let mut menu = menu.check_side(component::Side::Right);
                for value in (!icons).then_some("").into_iter().chain(values.iter().copied()) {
                    let mut label = if value.is_empty() { "Default".to_string() } else { value.to_string() };
                    label[..1].make_ascii_uppercase();
                    let checked = if icons && current.is_empty() { value == "bookmark" } else { current == value };
                    let name = name.clone();
                    menu = menu.item(menu_item(label, icons.then(|| icon(value))).checked(checked).on_click(
                        move |_, _, cx| {
                            style(&name, icons.then_some(value), (!icons).then_some(value), None, cx);
                        },
                    ));
                }
                menu
            });
        }
        let name = self.name.clone();
        menu = menu.item(
            menu_item("Alert for new results", None)
                .checked(search.alert)
                .on_click(move |_, _, cx| style(&name, None, None, Some(!search.alert), cx)),
        );
        if self.previous.is_some() || self.next.is_some() {
            menu = menu.separator();
            let (back, forward) = if self.horizontal { ("Move left", "Move right") } else { ("Move up", "Move down") };
            for (label, neighbor, after) in [(back, &self.previous, false), (forward, &self.next, true)] {
                if let Some(neighbor) = neighbor.clone() {
                    let name = self.name.clone();
                    menu = menu
                        .item(menu_item(label, None).on_click(move |_, _, cx| move_past(&name, &neighbor, after, cx)));
                }
            }
        }
        let name = self.name.clone();
        menu.separator()
            .item(menu_item("Delete…", None).danger().on_click(move |_, window, cx| delete(name.clone(), window, cx)))
    }
}

enum ActionKind {
    Save(String),
    Rename(String),
}

pub struct Naming {
    action: ActionKind,
    input: Entity<InputState>,
    error: String,
    replace: Option<String>,
    /// What the field had when `error` was said.
    tried: SharedString,
}

pub struct Finished;
impl EventEmitter<Finished> for Naming {}

fn rename(name: String, window: &mut Window, cx: &mut App) {
    let form = cx.new(|cx| Naming::new(ActionKind::Rename(name), window, cx));
    let input = form.read(cx).input.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        // Return belongs to the form, which stays open when the name is taken.
        dialog.title("Rename saved search").w(px(440.)).on_ok(|_, _, _| false).child(form.clone())
    });
    input.update(cx, |input, cx| input.focus(window, cx));
}

impl Naming {
    pub fn save<T: 'static>(
        query: String,
        done: fn(&mut T, &mut Window, &mut Context<T>),
        window: &mut Window,
        cx: &mut Context<T>,
    ) -> Entity<Self> {
        let form = cx.new(|cx| Self::new(ActionKind::Save(query), window, cx));
        cx.subscribe_in(&form, window, move |this, _, _: &Finished, window, cx| done(this, window, cx)).detach();
        form.read(cx).input.clone().update(cx, |input, cx| input.focus(window, cx));
        form
    }

    fn new(action: ActionKind, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            let field = InputState::new(window, cx).placeholder("Name this search");
            match &action {
                ActionKind::Rename(name) => field.default_value(name.clone()),
                ActionKind::Save(_) => field,
            }
        });
        cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| match event {
            // Return is told as a change as well.
            InputEvent::Change if this.input.read(cx).value() != this.tried => {
                this.error.clear();
                this.replace = None;
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.submit(window, cx),
            _ => {}
        })
        .detach();
        Self { action, input, error: String::new(), replace: None, tried: SharedString::default() }
    }

    fn finish(&self, window: &mut Window, cx: &mut Context<Self>) {
        match self.action {
            ActionKind::Rename(_) => window.close_dialog(cx),
            ActionKind::Save(_) => cx.emit(Finished),
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = self.input.read(cx).value();
        self.tried = value.clone();
        let name = value.trim();
        cx.notify();
        let result = match &self.action {
            ActionKind::Rename(old) => {
                if name.is_empty() {
                    self.error = "Enter a name.".into();
                    return;
                }
                hub(cx).clone().update(cx, |hub, cx| hub.try_change_settings(|file| file.rename_search(old, name), cx))
            }
            ActionKind::Save(query) => {
                let name = if name.is_empty() { query.as_str() } else { name };
                if self.replace.as_deref() != Some(name)
                    && hub(cx).read(cx).settings.searches.iter().any(|(key, _)| key == name)
                {
                    self.error = format!("\"{name}\" exists already. Replace its search?");
                    self.replace = Some(name.into());
                    return;
                }
                hub(cx).clone().update(cx, |hub, cx| hub.try_change_settings(|file| file.save_search(name, query), cx))
            }
        };
        match result {
            Ok(()) => self.finish(window, cx),
            Err(SettingsError::NameTaken(name)) => self.error = format!("\"{name}\" exists already."),
            Err(e) => self.error = e.to_string(),
        }
    }
}

impl Render for Naming {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let label = match self.action {
            ActionKind::Rename(_) => "Rename",
            ActionKind::Save(_) if self.replace.is_some() => "Replace",
            _ => "Save",
        };
        let save = Button::new("save-named")
            .primary()
            .label(label)
            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)));
        let cancel = Button::new("cancel-name")
            .ghost()
            .label("Cancel")
            .on_click(cx.listener(|this, _, window, cx| this.finish(window, cx)));
        let field = Input::new(&self.input).aria_label("Name of this search");
        vstack(4.)
            .w(px(360.))
            .max_w_full()
            .min_w_0()
            .on_action(cx.listener(|this, _: &crate::search::FocusList, window, cx| this.finish(window, cx)))
            .child(hstack(6.).child(div().flex_1().min_w_0().child(field)).child(save).child(cancel))
            .when(!self.error.is_empty(), |d| {
                d.child(div().text_color(color(cx.palette().fg_danger)).child(self.error.clone()))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    use std::fs;

    const FILE: &str = "# keep this\n[searches]\na = \"one\"\nb = \"two\"\n";

    fn setup(cx: &mut TestAppContext) -> (tempfile::TempDir, WindowHandle<component::Root>) {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("settings.toml"), FILE).unwrap();
        crate::code::testing::install(dir.path(), cx);
        let window = cx.add_window(|window, cx| {
            let page = cx.new(|cx| crate::SearchView::new(1, "three".into(), false, window, cx));
            component::Root::new(page, window, cx)
        });
        cx.run_until_parked();
        (dir, window)
    }

    #[gpui_kit::test]
    fn rename_keeps_the_form_when_taken(cx: &mut TestAppContext) {
        let (dir, window) = setup(cx);
        let read = || fs::read_to_string(dir.path().join("settings.toml")).unwrap();
        window.update(cx, |_, window, cx| rename("a".into(), window, cx)).unwrap();
        cx.run_until_parked();
        cx.simulate_keystrokes(window.into(), "secondary-a b enter");
        assert_eq!(read(), FILE);
        cx.simulate_keystrokes(window.into(), "secondary-a c enter");
        assert_eq!(read(), FILE.replace("a =", "c ="));
    }

    #[gpui_kit::test]
    fn only_ok_deletes(cx: &mut TestAppContext) {
        let (dir, window) = setup(cx);
        let read = || fs::read_to_string(dir.path().join("settings.toml")).unwrap();
        window.update(cx, |_, window, cx| delete("a".into(), window, cx)).unwrap();
        cx.run_until_parked();
        cx.simulate_keystrokes(window.into(), "escape");
        assert_eq!(read(), FILE);
        cx.update(|cx| remove("a", cx));
        assert_eq!(read(), FILE.replace("a = \"one\"\n", ""));
    }

    #[gpui_kit::test]
    fn style_and_alert(cx: &mut TestAppContext) {
        let (dir, window) = setup(cx);
        window
            .update(cx, |_, _, cx| {
                let p = cx.palette();
                assert_eq!(look(&SavedSearch::default(), p), (Octicon::Bookmark, p.fg_muted));
                style("a", Some("bug"), None, None, cx);
                style("a", None, Some("red"), None, cx);
                style("a", None, None, Some(true), cx);
                let search = &hub(cx).read(cx).settings.searches[0].1;
                assert_eq!(look(search, p), (Octicon::Bug, p.fg_danger));
                assert!(search.alert);
            })
            .unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join("settings.toml")).unwrap(),
            FILE.replace("\"one\"", "{ query = \"one\", icon = \"bug\", color = \"red\", alert = true }")
        );
    }
}
