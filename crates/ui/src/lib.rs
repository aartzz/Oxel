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
