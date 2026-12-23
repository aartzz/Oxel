//! Saving to the Downloads folder, and the line that says how that went.

use std::path::PathBuf;

use gpui_kit::{prelude::*, *};
use sync::saving::Saved;
use ui::{ActiveLook, Button, Octicon, Small, Spinner, color, octicon};

use crate::{
    bits::{hstack, icon_button},
    hub,
};

pub(super) enum Save {
    Running(String),
    Done(PathBuf),
    Failed(String),
}

/// Starts saving. `keep` puts the state where the view draws it from.
pub(super) fn save<V: 'static>(
    account: u64,
    what: Saved,
    name: &str,
    keep: fn(&mut V, Option<Save>),
    view: &mut V,
    cx: &mut Context<V>,
) {
    let Some(home) = std::env::home_dir() else { return };
    let answer = hub(cx).read(cx).engine.save(account, what, home.join("Downloads"), name);
    keep(view, Some(Save::Running(name.into())));
    cx.spawn(async move |this, cx| {
        let result = answer.recv().await.unwrap_or_else(|_| Err("the download stopped".into()));
        let _ = this.update(cx, |view, cx| {
            keep(view, Some(result.map_or_else(Save::Failed, Save::Done)));
            cx.notify();
        });
    })
    .detach();
    cx.notify();
}

impl Save {
    pub(super) fn bar<V: 'static>(&self, keep: fn(&mut V, Option<Save>), cx: &mut Context<V>) -> Div {
        let p = cx.palette();
        let bar = hstack(8.)
            .flex_none()
            .w_full()
            .h(px(40.))
            .px(px(16.))
            .text_size(px(12.))
            .bg(color(p.bg_muted))
            .border_b_1()
            .border_color(color(p.border_default));
        let bar = match self {
            Self::Running(name) => bar.child(Spinner::new().small()).child(format!("Downloading {name}…")),
            Self::Done(path) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let shown = path.clone();
                bar.child(octicon(Octicon::Check, p.fg_success)).child(format!("{name} is in Downloads")).child(
                    Button::new("show-saved")
                        .small()
                        .label("Show in Finder")
                        .on_click(move |_, _, cx| cx.reveal_path(&shown)),
                )
            }
            Self::Failed(why) => bar
                .child(octicon(Octicon::Alert, p.fg_danger))
                .child(div().min_w_0().truncate().child(format!("Not downloaded: {why}"))),
        };
        let close = icon_button("save-close", Octicon::X, "Close", p).on_click(cx.listener(move |view, _, _, cx| {
            keep(view, None);
            cx.notify();
        }));
        bar.child(div().flex_1()).when(!matches!(self, Self::Running(_)), |d| d.child(close))
    }
}
