//! Theme, icons and components. The only crate that uses gpui-kit's components.

mod assets;
pub mod icons;
mod images;
pub mod theme;
pub mod time;

pub use assets::{Assets, badge, octicon};
pub use gpui_kit::{
    base::TestSupportExt,
    component::{
        Disableable, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        command::{Command, CommandGroup, CommandItem, CommandState},
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem},
        notification::Notification,
        scroll::Scrollbar,
        spinner::Spinner,
        switch::Switch,
        tooltip::Tooltip,
    },
};
pub use icons::Octicon;
pub use images::RecentImages;
pub use theme::{ActiveLook, Look, Palette, color};
