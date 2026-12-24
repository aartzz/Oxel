//! Tidying up a container: which untagged versions go, how far it is, and Stop.

use std::time::Duration;

use github::packages::PackageVersion;
use gpui_kit::{prelude::*, *};
use sync::{
    package_fate::KEPT_DAYS,
    package_tidy::{End, Tidying, untagged},
    packages::PackageAt,
};
use ui::{ActiveLook, Button, ButtonVariants, Disableable, Input, InputState, Selectable, WindowExt, color, time};

use super::fate::{close, field, permission, points};
use crate::{
    bits::{hstack, strong, vstack},
    hub, refused,
    repos::{field_label, small_note, trouble},
};

const WEEK: i64 = 7 * 24 * 60 * 60;
/// How old they have to be, in weeks.
const AGES: [(i64, &str); 4] = [(2, "2 weeks"), (4, "4 weeks"), (12, "12 weeks"), (26, "26 weeks")];

/// Whether nothing happened to it for so long. What has no readable date counts as new.
fn is_old(version: &PackageVersion, weeks: i64, now: i64) -> bool {
    let dates = [time::parse(&version.created_at), time::parse(&version.updated_at)];
    dates.into_iter().all(|date| date.is_some_and(|date| now - date >= weeks * WEEK))
}

struct Tidy {
    account: u64,
    at: PackageAt,
    all: Vec<PackageVersion>,
    weeks: i64,
    /// What goes, exactly as the list shows it.
    chosen: Vec<PackageVersion>,
    typed: Entity<InputState>,
    started: bool,
    refused: bool,
}

pub(super) fn open(account: u64, at: PackageAt, all: Vec<PackageVersion>, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| {
        let typed = field(&at.name, window, cx);
        let mut this = Tidy { account, at, all, weeks: 4, chosen: vec![], typed, started: false, refused: false };
        this.choose(4);
        this
    });
    window.open_dialog(cx, move |dialog, _, _| {
        // Return in a field confirms a dialog, which has to do nothing here.
        let dialog = dialog.on_ok(|_, _, _| false).overlay_closable(false);
        dialog.title("Tidy up untagged versions").w(px(600.)).child(view.clone())
    });
}

/// Redraws while versions are being deleted, and once more when it has ended.
pub(super) fn watch<T: 'static>(account: u64, cx: &mut Context<T>, ended: impl Fn(&mut T) + 'static) {
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let more = this.update(cx, |this, cx| {
                let runs = hub(cx).read(cx).engine.tidying(account).is_some_and(|run| run.end.is_none());
                if !runs {
                    ended(this);
                }
                cx.notify();
                runs
            });
            if !matches!(more, Ok(true)) {
                break;
            }
        }
    })
    .detach();
}

fn versions(count: usize) -> String {
    if count == 1 { "1 version".into() } else { format!("{count} versions") }
}

/// How far it is or how it ended, in words. The second part is what went wrong.
fn words(run: &Tidying) -> (String, Option<String>) {
    let mut text = match &run.end {
        None if run.stopping => format!("Stopping. {} of {} deleted.", run.deleted, run.total),
        None => format!("Deleting, one per second: {} of {}.", run.deleted, run.total),
        Some(End::Finished) => format!("Done. {} deleted.", versions(run.deleted)),
        Some(End::Stopped) => format!("Stopped. {} of {} deleted.", run.deleted, run.total),
        Some(End::Refused(_) | End::Unknown) => format!("Ended early. {} of {} deleted.", run.deleted, run.total),
    };
    if run.left_alone > 0 {
        let are = if run.left_alone == 1 { "was" } else { "were" };
        text += &format!(
            " {} {are} left alone, because of a new tag or because it was gone already.",
            versions(run.left_alone)
        );
    }
    let mut trouble = match &run.end {
        Some(End::Refused(why)) => refused::sentence(&refused::why(why)),
        Some(End::Unknown) => {
            "No answer came for the last one, so it isn't known whether it was deleted. Nothing was sent after it."
                .into()
        }
        _ => String::new(),
    };
    if let Some((_, why)) = run.kept.last() {
        let why = refused::sentence(&refused::why(why));
        trouble = format!("GitHub kept {}: {why} {trouble}", versions(run.kept.len()));
    }
    (text, (!trouble.is_empty()).then(|| trouble.trim().to_string()))
}

/// How far tidying up this package is, with Stop. Nothing if it isn't being tidied up.
pub(super) fn progress(account: u64, at: &PackageAt, cx: &App) -> Option<Div> {
    let run = hub(cx).read(cx).engine.tidying(account).filter(|run| run.at == *at)?;
    let (text, why) = words(&run);
    let button = if run.end.is_none() {
        Button::new("tidy-stop").danger().label("Stop").disabled(run.stopping).on_click(move |_, window, cx| {
            hub(cx).read(cx).engine.stop_tidying(account);
            window.refresh();
        })
    } else {
        Button::new("tidy-seen").label("Hide").on_click(move |_, window, cx| {
            hub(cx).read(cx).engine.forget_tidying(account);
            window.refresh();
        })
    };
    let line = hstack(12.).child(div().flex_1().min_w_0().child(text)).child(button);
    Some(vstack(8.).child(line).children(why.map(|why| trouble(why, cx))))
}

impl Tidy {
    fn choose(&mut self, weeks: i64) {
        let now = time::now();
        self.weeks = weeks;
        self.chosen = untagged(self.at.kind, &self.all, |version| is_old(version, weeks, now));
    }

    fn go(&mut self, cx: &mut Context<Self>) {
        if self.started || self.typed.read(cx).value().trim() != self.at.name {
            return;
        }
        self.started = hub(cx).read(cx).engine.tidy_up(self.account, self.at.clone(), &self.chosen);
        self.refused = !self.started;
        if self.started {
            watch(self.account, cx, |_| {});
        }
        cx.notify();
    }

    fn list(&self, cx: &App) -> impl IntoElement + use<> {
        let p = cx.palette();
        let now = time::now();
        let row = |version: &PackageVersion| {
            let age = format!("published {}", time::ago(&version.created_at, now));
            hstack(12.)
                .px(px(12.))
                .py(px(6.))
                .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).child(version.name.clone()))
                .child(small_note(age, cx).flex_none())
        };
        vstack(0.)
            .id("tidy-list")
            .max_h(px(220.))
            .overflow_y_scroll()
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .children(self.chosen.iter().map(row))
    }
}

impl Render for Tidy {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = vstack(16.).py(px(8.));
        let buttons = hstack(8.).justify_end();
        if self.started {
            let note = small_note("You can close this. It goes on while Oxel is open, and the page shows it.", cx);
            let runs = hub(cx).read(cx).engine.tidying(self.account).is_some_and(|run| run.end.is_none());
            return body
                .children(progress(self.account, &self.at, cx))
                .children(runs.then_some(note))
                .child(buttons.child(close("Close")));
        }
        if let Some((words, button)) = permission(self.account, "delete:packages", "delete", cx) {
            return body.child(words).child(buttons.child(close("Cancel")).child(button));
        }
        let body = body.child(points(&[
            "Only versions without any tag go. Right before each one, Oxel asks GitHub whether it got a tag.".into(),
            "An image for several platforms has an untagged version for each of them. GitHub doesn't say which these \
             are, and without them the tagged image can't be downloaded any more."
                .into(),
            format!("They can be restored for {KEPT_DAYS} days, one by one."),
        ]));
        let ages = AGES.into_iter().map(|(weeks, label)| {
            let button = Button::new(("tidy-age", weeks as usize)).label(label).small();
            let button = button.selected(weeks == self.weeks);
            button.on_click(cx.listener(move |this, _, _, cx| {
                this.choose(weeks);
                cx.notify();
            }))
        });
        let body = body
            .child(vstack(6.).child(field_label("Older than", false, cx)).child(hstack(8.).flex_wrap().children(ages)));
        if self.chosen.is_empty() {
            let words = "No untagged version is that old.";
            return body.child(words).child(buttons.child(close("Close")));
        }
        let ready = self.typed.read(cx).value().trim() == self.at.name;
        let confirm = hstack(4.).flex_wrap().child("Type").child(strong(self.at.name.clone())).child("to confirm");
        let yes = Button::new("tidy-do")
            .danger()
            .label(format!("Delete {}", versions(self.chosen.len())))
            .disabled(!ready)
            .on_click(cx.listener(|this, _, _, cx| this.go(cx)));
        let busy = "Oxel is tidying up another package of this account. Wait until that has ended.";
        body.child(
            vstack(6.).child(strong(format!("{} will be deleted", versions(self.chosen.len())))).child(self.list(cx)),
        )
        .child(vstack(6.).child(confirm).child(Input::new(&self.typed).aria_label("Name of the package")))
        .children(self.refused.then(|| trouble(busy, cx)))
        .child(buttons.child(close("Cancel")).child(yes))
    }
}

#[cfg(test)]
mod tests {
    use github::packages::PackageKind;
    use sync::packages::Owner;

    use super::{End, PackageAt, PackageVersion, Tidying, is_old, time, words};

    #[test]
    fn a_version_is_old_only_if_nothing_happened_to_it_lately() {
        let now = time::parse("2026-12-24T00:00:00Z").unwrap();
        let version = |created: &str, updated: &str| PackageVersion {
            created_at: created.into(),
            updated_at: updated.into(),
            ..Default::default()
        };
        assert!(is_old(&version("2026-10-01T00:00:00Z", "2026-10-02T00:00:00Z"), 4, now));
        assert!(!is_old(&version("2026-10-01T00:00:00Z", "2026-12-20T00:00:00Z"), 4, now));
        assert!(!is_old(&version("2026-10-01T00:00:00Z", ""), 4, now));
    }

    #[test]
    fn the_words_say_what_went_and_what_stayed() {
        let at = PackageAt { owner: Owner::Me, kind: PackageKind::Container, name: "x".into() };
        let mut run =
            Tidying { at, total: 5, deleted: 1, left_alone: 1, kept: vec![], stopping: false, end: Some(End::Stopped) };
        let (text, why) = words(&run);
        assert!(text.starts_with("Stopped. 1 of 5 deleted. 1 version was left alone"));
        assert_eq!(why, None);
        run.kept.push((7, "GitHub answered 400: too popular".into()));
        run.end = Some(End::Unknown);
        let why = words(&run).1.unwrap();
        assert!(why.starts_with("GitHub kept 1 version:") && why.ends_with("Nothing was sent after it."));
    }
}
