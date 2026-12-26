//! Saved responses, separate from the database and attachment totals in Diagnostics.
use super::{
    kept::Kept,
    rows::{group, page},
};
use crate::{
    bits::{hstack, vstack},
    code::format_bytes,
    hub,
};
use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Button, ButtonVariants, color};

#[derive(Default)]
pub struct Storage {
    usage: Vec<store::Usage>,
    confirm: Option<usize>,
    message: String,
    busy: bool,
    kept: Option<Entity<Kept>>,
    /// Whether Time Machine leaves the cache out. `None` without one, or until it answered.
    left_out: Option<bool>,
}

impl Storage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut this = Self::default();
        this.load(None, cx);
        this.ask_backups(None, cx);
        this
    }

    /// Changes whether Time Machine leaves the cache out, if `change` says so, and reads what it does now.
    fn ask_backups(&mut self, change: Option<bool>, cx: &mut Context<Self>) {
        let engine = hub(cx).read(cx).engine.clone();
        let work = cx.background_spawn(async move {
            if let Some(out) = change {
                engine.leave_out_of_backups(out);
            }
            engine.is_left_out_of_backups()
        });
        cx.spawn(async move |this, cx| {
            let left_out = work.await;
            let _ = this.update(cx, |this, cx| {
                this.left_out = left_out;
                cx.notify();
            });
        })
        .detach();
    }

    fn load(&mut self, clear: Option<usize>, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.confirm = None;
        let chosen = clear.and_then(|i| self.usage.get(i).cloned());
        self.message = if chosen.is_some() { "Clearing…" } else { "Measuring…" }.into();
        let store = hub(cx).read(cx).store.clone();
        let task = cx.background_spawn(async move {
            let message = match chosen {
                None => String::new(),
                Some(u) => match store.clear_cached_pages(u.account, &u.category) {
                    Ok(0) => "Nothing cleared. Check for pending changes.".into(),
                    Ok(1) => "Cleared one saved response.".into(),
                    Ok(n) => {
                        // Somebody who clears wants the space, also on battery.
                        let _ = store.shrink();
                        format!("Cleared {n} saved responses.")
                    }
                    Err(_) => "Could not clear these responses.".into(),
                },
            };
            (message, store.cache_usage())
        });
        cx.spawn(async move |this, cx| {
            let (message, usage) = task.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                this.message = message;
                this.usage = usage.unwrap_or_else(|_| {
                    this.message = "Could not measure the cache.".into();
                    vec![]
                });
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl Render for Storage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let kept = self.kept.get_or_insert_with(|| cx.new(|cx| Kept::new(window, cx))).clone();
        let p = cx.palette();
        let note = ui::words::here(format!(
            "Oxel keeps responses for {} days after their last use or refresh. \
             Clearing removes offline copies and search matches. Drafts and inbox sync stay on this Mac.",
            sync::KEEP_PAGES
        ));
        let summary = if self.message.is_empty() && !self.usage.is_empty() {
            let total = self.usage.iter().map(|row| row.bytes).sum();
            format!("{} of saved responses", format_bytes(total))
        } else {
            self.message.clone()
        };
        let status = hstack(8.).child(div().flex_1().child(summary)).when(!self.busy, |d| {
            let refresh = Button::new("measure")
                .small()
                .label("Refresh")
                .on_click(cx.listener(|this, _, _, cx| this.load(None, cx)));
            d.child(refresh)
        });
        let mut saved = group("Saved pages", cx).child(div().text_color(color(p.fg_muted)).child(note)).child(status);
        let mut account = None;
        for (i, u) in self.usage.iter().enumerate() {
            if hub(cx).read(cx).account(u.account).is_none() {
                continue;
            }
            if account != Some(u.account) {
                account = Some(u.account);
                let bytes = self.usage.iter().filter(|r| r.account == u.account).map(|r| r.bytes).sum();
                saved = saved.child(div().font_weight(FontWeight::SEMIBOLD).child(format!(
                    "@{} · {}",
                    u.login,
                    format_bytes(bytes)
                )));
                if u.waiting {
                    saved = saved.child("Clearing is unavailable while changes are waiting to be sent.")
                }
            }
            let confirm = self.confirm == Some(i);
            let info = vstack(2.).flex_1().child(u.category.clone()).child(
                div().text_size(px(12.)).text_color(color(p.fg_muted)).child(format!(
                    "{} {} · {}",
                    u.pages,
                    if u.pages == 1 { "response" } else { "responses" },
                    format_bytes(u.bytes)
                )),
            );
            let mut line = hstack(8.).child(info);
            if !self.busy && !u.waiting && u.category != "Inbox sync" {
                if confirm {
                    line = line
                        .child(Button::new(("cancel", i)).small().label("Cancel").on_click(cx.listener(
                            |this, _, _, cx| {
                                this.confirm = None;
                                cx.notify()
                            },
                        )))
                        .child(
                            Button::new(("confirm", i))
                                .small()
                                .danger()
                                .label("Clear offline copies")
                                .on_click(cx.listener(move |this, _, _, cx| this.load(Some(i), cx))),
                        );
                } else {
                    line = line.child(Button::new(("clear", i)).small().label("Clear…").on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.confirm = Some(i);
                            cx.notify()
                        },
                    )));
                }
            }
            saved = saved.child(line);
        }
        if self.usage.is_empty() && !self.busy && self.message.is_empty() {
            saved = saved.child("No pages saved yet.")
        }
        let backups = self.left_out.map(|out| {
            let toggle = ui::Switch::new("left-out")
                .accessibility_label("Leave the cache out of Time Machine")
                .checked(out)
                .on_click(cx.listener(|this, out: &bool, _, cx| this.ask_backups(Some(*out), cx)));
            group("Backups", cx).child(super::rows::row(
                "Leave the cache out of Time Machine",
                "Everything but drafts and changes that wait can be loaded again.",
                false,
                toggle,
                cx,
            ))
        });
        page("storage-settings", [Some(div().child(kept)), Some(saved), backups].into_iter().flatten(), cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::code::testing;
    use core::prelude::v1::test;
    #[gpui_kit::test]
    fn a_window_recounts_after_clearing(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let store = std::sync::Arc::new(store::Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&github::models::User { id: 1, login: "ana".into(), ..Default::default() }).unwrap();
        store.save_page(1, "/repos/a/b/releases", "[]", None, None).unwrap();
        testing::start(store.clone(), dir.path(), cx);
        let page = cx.add_window(|_, cx| Storage::new(cx));
        cx.run_until_parked();
        page.update(cx, |this, _, cx| {
            let i = this.usage.iter().position(|u| u.category == "Releases").unwrap();
            this.load(Some(i), cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert!(store.page(1, "/repos/a/b/releases").unwrap().is_none());
        page.update(cx, |this, _, _| assert!(!this.busy && this.usage.iter().all(|u| u.category != "Releases")))
            .unwrap();
    }
}
