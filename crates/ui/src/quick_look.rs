//! Quick Look, the system's own preview of a file. It reads the file outside of this app, in a sandbox.

use std::path::Path;

use gpui_kit::Window;

/// Whether this system has it.
pub const HERE: bool = cfg!(target_os = "macos");

/// Shows a file in Quick Look's window. Does nothing on other systems.
#[cfg(not(target_os = "macos"))]
pub fn show(_: &Path, _: &Window) {}

#[cfg(target_os = "macos")]
pub fn show(file: &Path, window: &Window) {
    mac::show(file, window);
}

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::{Cell, OnceCell, RefCell};

    use objc2::{
        DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
        rc::Retained,
        runtime::{AnyObject, NSObjectProtocol, ProtocolObject},
    };
    use objc2_app_kit::{NSResponder, NSView};
    use objc2_foundation::{NSInteger, NSString, NSURL};
    use objc2_quick_look_ui::{QLPreviewItem, QLPreviewPanel, QLPreviewPanelDataSource};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    use super::*;

    #[derive(Default)]
    struct Shown {
        file: RefCell<Option<Retained<NSURL>>>,
        updating: Cell<bool>,
    }

    define_class!(
        // SAFETY: NSResponder has no rules for subclasses that this one breaks, and it has no Drop.
        #[unsafe(super(NSResponder))]
        #[thread_kind = MainThreadOnly]
        #[name = "OxelQuickLook"]
        #[ivars = Shown]
        struct Keeper;

        /// The panel looks along the responders for one that answers these.
        impl Keeper {
            #[unsafe(method(acceptsPreviewPanelControl:))]
            fn accepts(&self, _: Option<&QLPreviewPanel>) -> bool {
                self.ivars().file.borrow().is_some()
            }

            #[unsafe(method(beginPreviewPanelControl:))]
            fn begin(&self, panel: Option<&QLPreviewPanel>) {
                if let Some(panel) = panel {
                    // SAFETY: The panel holds it weakly, and this object lives as long as the app.
                    unsafe { panel.setDataSource(Some(ProtocolObject::from_ref(self))) };
                }
            }

            #[unsafe(method(endPreviewPanelControl:))]
            fn end(&self, panel: Option<&QLPreviewPanel>) {
                if let Some(panel) = panel {
                    // SAFETY: As above.
                    unsafe { panel.setDataSource(None) };
                }
                if !self.ivars().updating.get() {
                    self.ivars().file.replace(None);
                }
            }
        }

        // SAFETY: Nothing to keep.
        unsafe impl NSObjectProtocol for Keeper {}

        // SAFETY: The signatures are those of the protocol.
        unsafe impl QLPreviewPanelDataSource for Keeper {
            #[unsafe(method(numberOfPreviewItemsInPreviewPanel:))]
            fn count(&self, _: Option<&QLPreviewPanel>) -> NSInteger {
                NSInteger::from(self.ivars().file.borrow().is_some())
            }

            #[unsafe(method_id(previewPanel:previewItemAtIndex:))]
            fn item(
                &self,
                _: Option<&QLPreviewPanel>,
                _: NSInteger,
            ) -> Option<Retained<ProtocolObject<dyn QLPreviewItem>>> {
                self.ivars().file.borrow().clone().map(ProtocolObject::from_retained)
            }
        }
    );

    thread_local! {
        static KEEPER: OnceCell<Retained<Keeper>> = const { OnceCell::new() };
    }

    fn keeper(main: MainThreadMarker) -> Retained<Keeper> {
        let make = || {
            let this = Keeper::alloc(main).set_ivars(Shown::default());
            // SAFETY: The plain `init` of NSResponder. Keep one retained reference for the process lifetime
            // because `NSResponder::setNextResponder` and `QLPreviewPanel::setDataSource` hold unretained pointers.
            let keeper: Retained<Keeper> = unsafe { msg_send![super(this), init] };
            std::mem::forget(keeper.clone());
            keeper
        };
        KEEPER.with(|keeper| keeper.get_or_init(make).clone())
    }

    pub fn show(file: &Path, window: &Window) {
        let Some(main) = MainThreadMarker::new() else { return };
        let Ok(window_handle) = HasWindowHandle::window_handle(window) else { return };
        let RawWindowHandle::AppKit(handle) = window_handle.as_raw() else { return };
        // SAFETY: This is the main thread, and `window_handle` keeps the window view alive.
        let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
        let Some(window) = view.window() else { return };
        let keeper = keeper(main);
        let url = NSURL::fileURLWithPath(&NSString::from_str(&file.to_string_lossy()));
        keeper.ivars().file.replace(Some(url));
        // SAFETY: The keeper goes to the end of the window's responders, once, and lives as long as the app.
        unsafe {
            let mut last: Retained<NSResponder> = Retained::into_super(window);
            let me: *const AnyObject = Retained::as_ptr(&keeper).cast();
            loop {
                if Retained::as_ptr(&last).cast::<AnyObject>() == me {
                    break;
                }
                let Some(next) = last.nextResponder() else {
                    keeper.setNextResponder(None);
                    last.setNextResponder(Some(&keeper));
                    break;
                };
                last = next;
            }
            let Some(panel) = QLPreviewPanel::sharedPreviewPanel(main) else { return };
            if panel.isVisible() {
                keeper.ivars().updating.set(true);
                panel.updateController();
                keeper.ivars().updating.set(false);
                panel.reloadData();
            } else {
                panel.makeKeyAndOrderFront(None);
            }
        }
    }
}
