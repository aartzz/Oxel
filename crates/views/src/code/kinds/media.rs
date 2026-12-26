//! Video and sound. The system plays them, over the page.

use std::{path::Path, sync::Arc};

use gpui_kit::{prelude::*, *};
use sync::Drawing;
use ui::{ActiveLook, Button, ButtonVariants, Octicon, color, octicon};

use crate::{bits::vstack, embed};

pub struct MediaView {
    /// The file as an address, which players want.
    url: String,
    name: String,
    sound: bool,
}

impl MediaView {
    pub fn new(path: &str, file: &Arc<Path>, sound: bool, cx: &mut Context<Self>) -> Self {
        cx.subscribe(&crate::hub(cx).clone(), |_, _, change: &store::Change, cx| {
            if matches!(change, store::Change::Image(_)) {
                cx.notify();
            }
        })
        .detach();
        let url = sync::whole::address(file);
        Self { url, name: path.rsplit('/').next().unwrap_or(path).into(), sound }
    }
}

impl Render for MediaView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.palette();
        let middle = || vstack(16.).size_full().items_center().justify_center().p(px(32.));
        let play = |shape: (f32, f32)| {
            let url = self.url.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| embed::open_video(url.clone(), shape, window, cx)
        };
        let still = if self.sound { None } else { Some(embed::still(&self.url, cx)) };
        match still {
            Some(Drawing::Working) => middle().child(div().text_color(color(p.fg_muted)).child("Loading the video…")),
            Some(Drawing::Ready { file, width, height, .. }) => {
                let shown = width.min(960.);
                let size = (px(shown), px(shown * height / width));
                let picture = img(file).w(size.0).h(size.1).object_fit(ObjectFit::Contain);
                middle().child(
                    div()
                        .id("play-video")
                        .role(Role::Button)
                        .aria_label("Play video")
                        .relative()
                        .rounded(px(6.))
                        .overflow_hidden()
                        .cursor_pointer()
                        .on_click(play((width, height)))
                        .child(picture)
                        .child(embed::play_button()),
                )
            }
            Some(Drawing::Failed(why)) => middle()
                .child(octicon(Octicon::File, p.fg_muted).size(px(28.)))
                .child(div().text_color(color(p.fg_muted)).child(format!("This video can't be shown: {why}."))),
            None if cfg!(target_os = "macos") => {
                middle().child(octicon(Octicon::Unmute, p.fg_muted).size(px(28.))).child(self.name.clone()).child(
                    Button::new("play-sound").primary().icon(Octicon::Play).label("Play").on_click(play((560., 64.))),
                )
            }
            None => middle().child(div().text_color(color(p.fg_muted)).child("Oxel plays sound only on a Mac.")),
        }
    }
}
