//! Video and sound. The system plays them, over the page.

mod preview;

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
    file: Arc<Path>,
    preview: Option<Result<Arc<Image>, &'static str>>,
    loading: bool,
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
        cx.on_release(|this, cx| {
            if let Some(Ok(image)) = &this.preview {
                super::picture::forget(image, cx);
            }
        })
        .detach();
        Self {
            file: file.clone(),
            loading: false,
            preview: None,
            url,
            name: path.rsplit('/').next().unwrap_or(path).into(),
            sound,
        }
    }
}

impl Render for MediaView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.palette();
        let middle = || vstack(16.).size_full().items_center().justify_center().p(px(32.));
        if !cfg!(target_os = "macos") {
            let file = self.file.clone();
            let mut content = middle().child(self.name.clone());
            match &self.preview {
                Some(Ok(image)) => {
                    content = content.child(img(image.clone()).w_full().h(px(320.)).object_fit(ObjectFit::Contain))
                }
                Some(Err(reason)) => content = content.child(*reason),
                None if self.loading => content = content.child("Reading first frame…"),
                None if !self.sound => {
                    content = content.child(Button::new("preview-video").label("Preview first frame").on_click(
                        cx.listener(|this, _, _, cx| {
                            if this.loading {
                                return;
                            }
                            this.loading = true;
                            let file = this.file.clone();
                            let work = cx.background_spawn(async move { preview::still(&file) });
                            cx.spawn(async move |this, cx| {
                                let frame = work.await;
                                let _ = this.update(cx, |this, cx| {
                                    this.preview = Some(frame);
                                    this.loading = false;
                                    cx.notify();
                                });
                            })
                            .detach();
                            cx.notify();
                        }),
                    ));
                }
                None => {}
            }
            return content.child(
                Button::new("show-media")
                    .label(ui::mac!("Show in Finder"))
                    .on_click(move |_, _, cx| cx.reveal_path(&file)),
            );
        }
        let play = |shape: (f32, f32)| {
            let url = self.url.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| embed::open_video(url.clone(), shape, window, cx)
        };
        let still = if self.sound { None } else { Some(embed::still(&self.url, cx)) };
        match still {
            Some(Drawing::Working) => middle().child(div().text_color(color(p.fg_muted)).child("Loading the video…")),
            Some(Drawing::Ready { file, width, height, .. }) => {
                let (w, h) = if width > 0. && height > 0. { (width, height) } else { (640., 360.) };
                let shown = w.min(960.);
                let size = (px(shown), px(shown * h / w));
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
                        .on_click(play((w, h)))
                        .child(picture)
                        .child(embed::play_button()),
                )
            }
            Some(Drawing::Failed(why)) => middle()
                .child(octicon(Octicon::File, p.fg_muted).size(px(28.)))
                .child(div().text_color(color(p.fg_muted)).child(format!("This video can't be shown: {why}."))),
            None => middle().child(octicon(Octicon::Unmute, p.fg_muted).size(px(28.))).child(self.name.clone()).child(
                Button::new("play-sound").primary().icon(Octicon::Play).label("Play").on_click(play((560., 64.))),
            ),
        }
    }
}
