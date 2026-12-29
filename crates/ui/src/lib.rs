//! Theme, icons and components. The only crate that uses gpui-kit's components.

mod assets;
mod button;
pub mod chart;
mod completions;
pub mod fonts;
mod highlight;
pub mod icons;
mod images;
mod keep_selection;
pub mod quick_look;
mod rich_text;
mod symbols;
pub mod theme;
pub mod time;
pub mod trash;
pub mod video;
pub mod words;

pub use assets::{Assets, badge, emblem, emblem_on, menu_item, octicon};
pub use button::{Button, Small, copy_branch_button};
pub use completions::{EditorCompletion, set_editor_completions};
pub use gpui_kit::{
    base::TestSupportExt,
    component::{
        Disableable, Selectable, WindowExt,
        button::{ButtonVariant, ButtonVariants},
        checkbox::Checkbox,
        command::{Command, CommandGroup, CommandItem, CommandState},
        input::{Editor, EditorState, Input, InputEvent, InputState, Position, TabSize, Textarea, TextareaState},
        menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem},
        notification::Notification,
        radio::Radio,
        scroll::Scrollbar,
        spinner::Spinner,
        switch::Switch,
        tooltip::Tooltip,
    },
};
pub use highlight::{highlight, language};
pub use icons::Octicon;
pub use images::RecentImages;
pub use keep_selection::{CopyRange, TextBetween, keep_selection};
pub use rich_text::{OnLink, OnPoint, Pointing, RichText, hand_over_text};
pub use symbols::{Symbol, SymbolKind, has_symbols, symbols, symbols_around};
pub use theme::{Accent, ActiveLook, Look, Palette, color};

/// The global-hotkey Linux backend requires a native X11 session.
pub fn global_shortcut_available() -> bool {
    !cfg!(target_os = "linux")
        || (std::env::var_os("DISPLAY").is_some()
            && std::env::var_os("WAYLAND_DISPLAY").is_none()
            && std::env::var("XDG_SESSION_TYPE").as_deref() != Ok("wayland"))
}

pub fn copy_text(text: String, window: &mut gpui_kit::Window, cx: &mut gpui_kit::App) {
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text));
    window.push_notification(Notification::success("Copied"), cx);
}

#[derive(Default)]
struct HorizontalScrollMark(Option<gpui_kit::WindowId>);
impl gpui_kit::Global for HorizontalScrollMark {}

/// Marks that the current scroll-start event passed over a horizontal scroll area.
pub fn note_horizontal_scroll(window: &gpui_kit::Window, cx: &mut gpui_kit::App) {
    cx.set_global(HorizontalScrollMark(Some(window.window_handle().window_id())));
}

/// Returns whether a horizontal scroll area handled the current window's scroll-start event, clearing the mark.
pub fn take_horizontal_scroll(window: &gpui_kit::Window, cx: &mut gpui_kit::App) -> bool {
    let id = window.window_handle().window_id();
    let hit = cx.try_global::<HorizontalScrollMark>().is_some_and(|m| m.0 == Some(id));
    if hit {
        cx.set_global(HorizontalScrollMark(None));
    }
    hit
}

/// Attach to any `overflow_x_scroll` container so window swipe gestures defer to it even at its edges.
pub fn guards_horizontal_scroll<E: gpui_kit::InteractiveElement>(el: E) -> E {
    el.on_scroll(|event: &gpui_kit::ScrollEvent, window, cx| {
        if matches!(event.touch_phase, gpui_kit::TouchPhase::Started | gpui_kit::TouchPhase::Moved)
            && event.delta.precise()
        {
            note_horizontal_scroll(window, cx);
        }
    })
}
