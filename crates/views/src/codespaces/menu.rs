//! The menu of one codespace.

use github::codespaces::Codespace;
use gpui_kit::{prelude::*, *};
use ui::{Button, DropdownMenu, Octicon, PopupMenuItem};

use super::{
    ports,
    work::{self, Place, Task, in_terminal},
};

/// The usual next step beside the menu: open it, or start it.
pub(super) fn buttons(account: u64, one: &Codespace) -> Vec<AnyElement> {
    let id = |what: &str| SharedString::from(format!("{what}-{}", one.name));
    let mut all = vec![];
    let first = one.clone();
    if one.state.is_running() {
        let open = Button::new(id("codespace-open")).label("Open").small();
        let open = open.on_click(move |_, window, cx| work::open(account, first.clone(), Place::Browser, window, cx));
        all.push(open.into_any_element());
    } else if one.state.is_stopped() {
        let start = Button::new(id("codespace-start")).label("Start").small();
        let start = start.on_click(move |_, window, cx| work::ask(account, first.clone(), Task::Start, window, cx));
        all.push(start.into_any_element());
    }
    let one = one.clone();
    let menu = Button::new(id("codespace-menu")).small().icon(Octicon::KebabHorizontal).tooltip("More");
    let menu = menu.accessibility_label(format!("More for {}", one.title())).dropdown_menu(move |mut menu, _, _| {
        let task = |label: &'static str, task: Task| {
            let one = one.clone();
            PopupMenuItem::new(label)
                .on_click(move |_, window, cx| work::ask(account, one.clone(), task.clone(), window, cx))
        };
        let open = |label: &'static str, place: Place| {
            let one = one.clone();
            PopupMenuItem::new(label).on_click(move |_, window, cx| work::open(account, one.clone(), place, window, cx))
        };
        let (runs, stopped) = (one.state.is_running(), one.state.is_stopped());
        if runs || stopped {
            menu = menu
                .item(open("Open in the browser", Place::Browser))
                .item(open("Open in VS Code", Place::VsCode))
                .item(open("Open in the terminal", Place::Terminal))
                .separator();
        }
        if stopped {
            menu = menu.item(task("Start…", Task::Start));
        }
        if runs {
            let (stop, ports, logs) = (one.clone(), one.clone(), one.name.clone());
            menu = menu
                .item(PopupMenuItem::new("Stop").on_click(move |_, window, cx| work::stop(account, &stop, window, cx)))
                .item(
                    PopupMenuItem::new("Ports…")
                        .on_click(move |_, window, cx| ports::open(account, ports.clone(), window, cx)),
                )
                .item(PopupMenuItem::new("Follow the log in the terminal").on_click(move |_, window, cx| {
                    in_terminal(account, &["logs", "--follow", "-c", &logs], window, cx);
                }));
        }
        menu = menu.item(task("Rename…", Task::Rename));
        if runs || stopped {
            menu = menu.item(task("Change machine…", Task::Machine)).item(task("Rebuild…", Task::Rebuild));
        }
        if !one.unsaved().is_empty() && (runs || stopped) {
            menu = menu.item(task("Export changes to a branch…", Task::Export));
        }
        menu.separator().item(task("Delete…", Task::Delete))
    });
    all.push(menu.into_any_element());
    all
}
