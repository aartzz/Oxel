//! Going to the comment that a link points to, which may not have arrived yet.

use std::time::Duration;

use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Button, ButtonVariants, Octicon, color};

use crate::{Gap, bits::hstack, leave::outside, route::Mark};

/// How long a page looks for a comment before it says that there is none.
const PATIENCE: Duration = Duration::from_secs(15);

#[derive(Default)]
pub struct Aim {
    /// Looked for, and not found yet.
    pub mark: Option<Mark>,
    /// Where the list was when the search began. Someone who scrolls away stays there.
    from: Option<(usize, Pixels)>,
    /// It never turned up.
    lost: Option<Mark>,
    _patience: Option<Task<()>>,
}

fn place(list: &ListState) -> (usize, Pixels) {
    let top = list.logical_scroll_top();
    (top.item_ix, top.offset_in_item)
}

impl Aim {
    pub fn start<V: 'static>(
        &mut self,
        mark: Mark,
        list: &ListState,
        aim: fn(&mut V) -> &mut Aim,
        cx: &mut Context<V>,
    ) {
        (self.mark, self.from, self.lost) = (Some(mark), Some(place(list)), None);
        self._patience = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PATIENCE).await;
            let _ = this.update(cx, |this, cx| {
                let aim = aim(this);
                aim.lost = aim.mark.take();
                cx.notify();
            });
        }));
    }

    /// The comment is there. Returns whether to go to it.
    pub fn found(&mut self, list: &ListState) -> bool {
        (self.mark, self._patience) = (None, None);
        // An empty list had no place yet.
        self.from.take().is_none_or(|from| from == place(list))
    }

    /// Says that the comment isn't there. `page` is the address of the conversation.
    pub fn notice<V: 'static>(
        &self,
        page: &str,
        aim: fn(&mut V) -> &mut Aim,
        cx: &mut Context<V>,
    ) -> Option<impl IntoElement + use<V>> {
        let p = cx.palette();
        let url = format!("{page}#{}", self.lost?.fragment());
        let card = hstack(8.)
            .pl(px(16.))
            .pr(px(6.))
            .h(px(40.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .bg(color(p.overlay_bg))
            .shadow_md()
            .occlude()
            .child("The comment that this link leads to isn't here. It may have been deleted.")
            .child(outside("lost-comment", "Look on GitHub", Gap::Notification, url).ghost().small())
            .child(Button::new("close-lost").ghost().small().icon(Octicon::X).accessibility_label("Close").on_click(
                cx.listener(move |this, _, _, cx| {
                    aim(this).lost = None;
                    cx.notify();
                }),
            ));
        Some(div().absolute().bottom(px(16.)).left_0().right_0().flex().justify_center().child(card))
    }
}
