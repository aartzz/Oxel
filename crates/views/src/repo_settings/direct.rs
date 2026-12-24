//! Changes that go straight to GitHub instead of through the outbox: they count when GitHub has
//! them, or not at all. The part shows how the last one went.

use gpui_kit::{prelude::*, *};
use sync::automation::Change;
use ui::{ActiveLook, Octicon, octicon};

use super::values::renew;
use crate::{
    bits::hstack,
    hub, refused,
    repos::{small_note, trouble},
};

#[derive(Debug, Default, PartialEq)]
pub(super) enum Sent {
    #[default]
    Idle,
    Busy,
    /// What to say about it.
    Done(&'static str),
    Refused(String),
}

impl Sent {
    pub fn busy(&self) -> bool {
        *self == Self::Busy
    }

    /// Beside the button, or what went wrong.
    pub fn shown(&self, cx: &App) -> Option<Div> {
        Some(match self {
            Self::Idle => return None,
            Self::Busy => small_note("Saving…", cx),
            Self::Done(words) => {
                hstack(4.).child(octicon(Octicon::Check, cx.palette().fg_success)).child(small_note(*words, cx))
            }
            Self::Refused(why) => trouble(refused::sentence(&refused::why(why)), cx),
        })
    }
}

pub(super) trait Sends: Sized + 'static {
    fn sent(&mut self) -> &mut Sent;
}

/// Sends it. `then` runs once GitHub took it, with the id of what was made.
pub(super) fn send<P: Sends>(
    part: &mut P,
    account: u64,
    change: Change,
    done: &'static str,
    then: impl FnOnce(&mut P, Option<u64>, &mut Context<P>) + 'static,
    cx: &mut Context<P>,
) {
    if part.sent().busy() {
        return;
    }
    *part.sent() = Sent::Busy;
    cx.notify();
    let touches = change.touches();
    let answer = hub(cx).read(cx).engine.automate(account, change);
    cx.spawn(async move |this, cx| {
        let result = answer.recv().await.unwrap_or_else(|_| Err("Oxel stopped before GitHub answered".into()));
        cx.update(|cx| renew(account, touches, cx));
        let _ = this.update(cx, |this, cx| {
            match result {
                Ok(id) => {
                    *this.sent() = Sent::Done(done);
                    then(this, id, cx);
                }
                Err(why) => *this.sent() = Sent::Refused(why),
            }
            cx.notify();
        });
    })
    .detach();
}
