//! The line that says how a download of a file, or of the whole code, is going.

use gpui_kit::{prelude::*, *};
use sync::transfers::{Direction, Stage, Wanted};
use ui::{ActiveLook, Octicon, color, octicon};

use crate::{
    bits::{hstack, icon_button},
    hub,
    releases::files::{download_state, trouble},
};

/// How far this download is, while there is something to say about it.
pub(super) fn bar(account: u64, wanted: &Wanted, cx: &App) -> Option<Div> {
    let p = cx.palette();
    let transfers = hub(cx).read(cx).engine.transfers();
    let transfer = transfers
        .iter()
        .rfind(|t| t.account == account && matches!(&t.way, Direction::Down { path, .. } if *path == wanted.path))?;
    let id = transfer.id;
    let (icon, tint, says) = match &transfer.stage {
        Stage::Waiting | Stage::Running => (Octicon::Download, p.fg_muted, format!("Downloading {}", transfer.name)),
        Stage::Failed { .. } => (Octicon::Alert, p.fg_danger, format!("{} wasn't downloaded", transfer.name)),
        Stage::Done { at, .. } => {
            let name = at.as_ref().and_then(|at| at.file_name()).map(|name| name.to_string_lossy().into_owned());
            (Octicon::Check, p.fg_success, format!("{} is in Downloads", name.as_ref().unwrap_or(&transfer.name)))
        }
    };
    let close = icon_button("save-close", Octicon::X, "Close", p)
        .on_click(move |_, _, cx| hub(cx).read(cx).engine.drop_transfer(id));
    let line = hstack(8.)
        .h(px(40.))
        .px(px(16.))
        .child(octicon(icon, tint))
        .child(div().min_w_0().truncate().child(says))
        .child(download_state(transfer, cx))
        .child(div().flex_1())
        .when(!transfer.is_open(), |d| d.child(close));
    let bar = div().flex_none().w_full().text_size(px(12.)).bg(color(p.bg_muted));
    Some(bar.border_b_1().border_color(color(p.border_default)).child(line).children(trouble(transfer, cx)))
}
