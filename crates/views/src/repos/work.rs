//! A few things done one after the other, some by git and some by GitHub, and how far they are.

use git::{GitError, Progress, without_passwords};
use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Octicon, Spinner, color, octicon};

use super::{small_note, trouble};
use crate::{
    bits::{hstack, strong, vstack},
    local::util::describe_git_error,
};

#[derive(Default)]
pub struct Work {
    steps: Vec<&'static str>,
    /// The step that is running, or that failed.
    at: Option<usize>,
    progress: Option<Progress>,
    error: Option<(String, Option<String>)>,
}

/// A page that does such work.
pub trait Works: Sized + 'static {
    fn work(&mut self) -> &mut Work;
    /// A step of git's is done.
    fn done(&mut self, step: usize, cx: &mut Context<Self>);
}

impl Work {
    pub fn start(&mut self, steps: &[&'static str]) {
        *self = Self { steps: steps.to_vec(), ..Self::default() };
    }

    pub fn is_running(&self) -> bool {
        self.at.is_some() && self.error.is_none()
    }

    /// Whether it began. After an error it's still true.
    pub fn began(&self) -> bool {
        self.at.is_some()
    }

    pub fn failed_at(&self) -> Option<usize> {
        self.at.filter(|_| self.error.is_some())
    }

    pub fn begin(&mut self, step: usize) {
        (self.at, self.progress, self.error) = (Some(step), None, None);
    }

    pub fn fail(&mut self, summary: String, details: Option<String>) {
        self.error = Some((without_passwords(&summary), details.map(|text| without_passwords(&text))));
    }

    pub fn draw(&self, cx: &App) -> Div {
        let p = cx.palette();
        let at = self.at.unwrap_or_default();
        let step = |(i, name): (usize, &&'static str)| {
            let mark = match () {
                _ if i < at => octicon(Octicon::CheckCircleFill, p.fg_success).into_any_element(),
                _ if i > at => octicon(Octicon::Circle, p.fg_muted).into_any_element(),
                _ if self.error.is_some() => octicon(Octicon::XCircleFill, p.fg_danger).into_any_element(),
                _ => Spinner::new().into_any_element(),
            };
            let progress = self.progress.as_ref().filter(|_| i == at && self.error.is_none()).map(|now| {
                let percent = now.percent.map(|n| format!(" {n}%")).unwrap_or_default();
                small_note(format!("{}{percent}", now.phase), cx)
            });
            let name = if i > at { div().text_color(color(p.fg_muted)).child(*name) } else { strong(*name) };
            let mark = div().size(px(16.)).flex_none().flex().items_center().justify_center().child(mark);
            hstack(8.).h(px(28.)).child(mark).child(name).children(progress)
        };
        let error = self.error.as_ref().map(|(summary, details)| {
            let details = details.as_ref().map(|text| {
                div()
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(6.))
                    .bg(color(p.bg_muted))
                    .font_family(cx.look().code_font.clone())
                    .text_size(px(12.))
                    .child(text.clone())
            });
            vstack(8.).child(trouble(summary.clone(), cx)).children(details)
        });
        vstack(12.).child(vstack(0.).children(self.steps.iter().enumerate().map(step))).children(error)
    }
}

/// Runs a step in the background, and tells the page when it's done.
pub fn run<V: Works>(
    view: &mut V,
    step: usize,
    job: impl FnOnce(&mut dyn FnMut(Progress)) -> Result<(), GitError> + Send + 'static,
    cx: &mut Context<V>,
) {
    view.work().begin(step);
    let (tell, told) = async_channel::bounded::<Progress>(32);
    let job = cx.background_spawn(async move {
        job(&mut |progress| {
            let _ = tell.try_send(progress);
        })
    });
    cx.spawn(async move |this, cx| {
        while let Ok(progress) = told.recv().await {
            let shown = this.update(cx, |this, cx| {
                this.work().progress = Some(progress);
                cx.notify();
            });
            if shown.is_err() {
                return;
            }
        }
        let result = job.await;
        let _ = this.update(cx, |this, cx| {
            match result {
                Ok(()) => this.done(step, cx),
                Err(e) => {
                    let (summary, details) = describe_git_error(&e);
                    this.work().fail(summary, details);
                }
            }
            cx.notify();
        });
    })
    .detach();
    cx.notify();
}
