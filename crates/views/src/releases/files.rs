//! The files of a release: loading them, where they came from, and putting new ones up.

use std::path::{Path, PathBuf};

use github::code::{Release, ReleaseAsset};
use gpui_kit::{prelude::*, *};
use sync::{
    releases::{NewFile, ReleaseChange},
    transfers::{Direction, Origin, Stage, Transfer, Wanted},
};
use ui::{ActiveLook, Button, Octicon, Small as _, Spinner, color, octicon};

use super::{Field, act, ask, ask_for};
use crate::{
    Route,
    bits::{counter, hstack, icon_button, leads_to, row_height, strong, vstack},
    code::{format_bytes, short_sha},
    hub,
    repos::small_note,
};

/// How far a file is: `34%`, or how much of it is there if nobody knows its size.
pub fn how_far(transfer: &Transfer) -> String {
    match (transfer.stage == Stage::Waiting, transfer.size) {
        (true, _) => "Waiting".into(),
        (_, 0) => format_bytes(transfer.done),
        (_, size) => format!("{}%", (transfer.done.min(size) * 100) / size),
    }
}

/// Files on disk as files for a release. Folders stay out.
pub fn new_files(paths: &[PathBuf]) -> Vec<NewFile> {
    let name = |path: &Path| Some(path.file_name()?.to_string_lossy().into_owned());
    let files = paths.iter().filter(|path| path.is_file());
    files.filter_map(|path| Some(NewFile { path: path.clone(), name: name(path)?, label: None })).collect()
}

/// Lets the user choose files.
pub fn choose_files(cx: &mut App, then: impl FnOnce(Vec<NewFile>, &mut App) + 'static) {
    let options = PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some("Add".into()) };
    let chosen = cx.prompt_for_paths(options);
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = chosen.await else { return };
        cx.update(|cx| then(new_files(&paths), cx));
    })
    .detach();
}

/// Says in the header that files are on their way, and leads to them.
pub fn on_the_way(cx: &App) -> Option<impl IntoElement + use<>> {
    let all = hub(cx).read(cx).engine.transfers();
    let open: Vec<_> = all.iter().filter(|t| t.is_open()).collect();
    let first = open.first()?;
    let (done, size) = open.iter().fold((0, 0), |(done, size), t| (done + t.done, size + t.size));
    let percent = (done.min(size) * 100).checked_div(size);
    let far = percent.map_or_else(|| format_bytes(done), |percent| format!("{percent}%"));
    let icon = if first.is_upload() { Octicon::Upload } else { Octicon::Download };
    let label = if open.len() == 1 { far } else { format!("{} files, {far}", open.len()) };
    let repo = first.repo.clone();
    let code = first.tag.strip_prefix("at:").and_then(|at| at.split_once(':'));
    let route = match (code, first.tag.strip_prefix("run:").and_then(|id| id.parse().ok())) {
        (Some((rev, path)), _) => Route::Code { repo, rev: rev.into(), path: path.into() },
        (_, Some(id)) => Route::Run { repo, id, attempt: None, job: None },
        _ => Route::Release { repo, tag: first.tag.clone() },
    };
    let account = first.account;
    let button = Button::new("on-the-way").small().icon(icon).label(label).tooltip(first.name.clone());
    Some(button.on_click(move |_, _, cx| {
        let route = route.clone();
        hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, false, cx));
    }))
}

fn quiet(text: impl Into<SharedString>, tint: u32) -> Div {
    div().flex_none().text_size(px(12.)).text_color(color(tint)).child(text.into())
}

fn stop_button(id: u64, name: &'static str, cx: &App) -> Stateful<Div> {
    icon_button(("stop", id), Octicon::X, name, cx.palette())
        .on_click(move |_, _, cx| hub(cx).read(cx).engine.drop_transfer(id))
}

fn again_button(id: u64, label: &'static str, replace: bool) -> Button {
    Button::new(("again", id))
        .small()
        .label(label)
        .on_click(move |_, _, cx| hub(cx).read(cx).engine.try_transfer_again(id, replace))
}

/// What a download has to say, at the right of its row.
pub(crate) fn download_state(transfer: &Transfer, cx: &App) -> Div {
    let p = cx.palette();
    let (id, row) = (transfer.id, hstack(8.).flex_none());
    match &transfer.stage {
        Stage::Waiting | Stage::Running => row
            .child(Spinner::new().small())
            .child(quiet(how_far(transfer), p.fg_muted))
            .child(stop_button(id, "Cancel the download", cx)),
        Stage::Failed { .. } => row.child(again_button(id, "Try again", false)),
        Stage::Done { at, checked } => {
            let show = at.clone().map(|at| {
                Button::new(("show", id))
                    .small()
                    .label(ui::mac!("Show in Finder"))
                    .on_click(move |_, _, cx| cx.reveal_path(&at))
            });
            row.when(*checked, |d| d.child(quiet("Checksum is right", p.fg_success))).children(show)
        }
    }
}

/// Why a file didn't make it, below its row: next to the name, a long reason would hide it.
pub(crate) fn trouble(transfer: &Transfer, cx: &App) -> Option<Div> {
    let Stage::Failed { why, .. } = &transfer.stage else { return None };
    let line = div().px(px(16.)).pb(px(8.)).text_size(px(12.)).text_color(color(cx.palette().fg_danger));
    Some(line.child(crate::refused::sentence(why)))
}

/// Where a downloaded file came from, below its row.
pub(crate) fn origin(account: u64, transfer: &Transfer, cx: &App) -> Option<Div> {
    let p = cx.palette();
    let line = hstack(8.).px(px(16.)).pb(px(8.)).text_size(px(12.));
    Some(match transfer.origin.as_ref()? {
        Origin::Asking => line.child(Spinner::new().small()).child("Asking who built it…"),
        Origin::Known { workflow, commit } => {
            let to = Route::Commit { repo: transfer.repo.clone(), sha: commit.clone() };
            let commit = leads_to(div().id(("built-from", transfer.id)), account, to)
                .font_family(cx.look().code_font.clone())
                .text_color(color(p.fg_link))
                .child(short_sha(commit).to_string());
            line.child(octicon(Octicon::Verified, p.fg_success))
                .child(format!("Built by {workflow} of {}, from commit", transfer.repo))
                .child(commit)
        }
        Origin::Unknown(why) => line
            .child(octicon(Octicon::Unverified, p.fg_attention))
            .child(div().flex_1().min_w_0().child(format!("Nobody can say who built this file: {why}"))),
    })
}

/// Where a list of files belongs, and what the user may do there.
pub struct Files<'a> {
    pub account: u64,
    pub repo: &'a str,
    pub release: &'a Release,
    /// Tells rows of several releases on one page apart.
    pub at: usize,
    pub writable: bool,
}

impl Files<'_> {
    fn row(&self, wanted: Wanted, shown: String, transfers: &[Transfer], key: usize, cx: &App) -> (Div, Div) {
        let p = cx.palette();
        // GitHub's archives of the code have no size.
        let icon = if wanted.size > 0 { Octicon::Package } else { Octicon::FileZip };
        let account = self.account;
        let mine = |t: &&Transfer| {
            t.account == account && matches!(&t.way, Direction::Down { path, .. } if *path == wanted.path)
        };
        let transfer = transfers.iter().rfind(mine);
        let get = wanted.clone();
        let name = div()
            .id(("file", key))
            .role(Role::Link)
            .aria_label(format!("Download {}", wanted.name))
            .min_w_0()
            .truncate()
            .cursor_pointer()
            .text_color(color(p.fg_link))
            .hover(|s| s.underline())
            .on_click(move |_, _, cx| {
                hub(cx).read(cx).engine.download(account, get.clone());
            })
            .child(shown);
        let verify = transfer.filter(|t| matches!(t.stage, Stage::Done { .. }) && t.origin.is_none()).and_then(|t| {
            // Only gh can check signatures, and nobody signs GitHub's archives of the code (they have no size).
            let can = wanted.size > 0 && matches!(hub(cx).read(cx).engine.gh_for(account), Some(Ok(())));
            let id = t.id;
            let button = Button::new(("verify", id)).small().label("Verify").tooltip("Ask gh which workflow built it");
            can.then(|| button.on_click(move |_, _, cx| hub(cx).read(cx).engine.verify(id)))
        });
        let row = hstack(8.)
            .w_full()
            .px(px(16.))
            .h(row_height(40., 32., cx))
            .child(octicon(icon, p.fg_muted))
            .child(hstack(0.).flex_1().min_w_0().child(name))
            .children(verify)
            .children(transfer.map(|t| download_state(t, cx)))
            .when(wanted.size > 0, |d| d.child(quiet(format_bytes(wanted.size), p.fg_muted)));
        let below = div()
            .children(transfer.and_then(|t| trouble(t, cx)))
            .children(transfer.and_then(|t| origin(account, t, cx)));
        (row, below)
    }

    fn change_buttons(&self, file: &ReleaseAsset, key: usize, cx: &App) -> Div {
        let p = cx.palette();
        let place = (self.account, self.repo.to_string());
        let (tag, id, name) = (self.release.tag_name.clone(), file.id, file.name.clone());
        let rename = {
            let ((account, repo), tag, name) = (place.clone(), tag.clone(), name.clone());
            icon_button(("rename", key), Octicon::Pencil, "Rename", p).on_click(move |_, window, cx| {
                let (repo, tag, old) = (repo.clone(), tag.clone(), name.clone());
                let fields = vec![Field { label: "Name", hint: "app.zip", value: name.clone() }];
                let go = move |values: &[String], cx: &mut App| {
                    let name = sync::transfers::name_on_github(&values[0]);
                    if name.is_empty() {
                        return Some("A file needs a name.");
                    }
                    if name != old {
                        act(account, &repo, ReleaseChange::RenameFile { tag: tag.clone(), file: id, name }, cx);
                    }
                    None
                };
                ask_for("Rename the file", "Rename", fields, go, window, cx);
            })
        };
        let delete = icon_button(("delete", key), Octicon::Trash, "Delete", p).on_click(move |_, window, cx| {
            let change = ReleaseChange::DeleteFile { tag: tag.clone(), file: id };
            let text = "Links to it stop working. This can't be undone.".to_string();
            ask(format!("Delete {name}?"), text, vec![("Delete file", change)], place.clone(), window, cx);
        });
        hstack(4.).flex_none().child(rename).child(delete)
    }

    fn upload_row(&self, transfer: &Transfer, cx: &App) -> Div {
        let p = cx.palette();
        let id = transfer.id;
        let row = hstack(8.).w_full().px(px(16.)).h(row_height(40., 32., cx));
        let name = div().flex_1().min_w_0().truncate().child(transfer.name.clone());
        let row = row.child(octicon(Octicon::Upload, p.fg_muted)).child(name);
        match &transfer.stage {
            Stage::Failed { taken, .. } => row
                .child(again_button(id, if *taken { "Replace it" } else { "Try again" }, *taken))
                .child(stop_button(id, "Leave this file out", cx)),
            _ => row.child(Spinner::new().small()).child(quiet(how_far(transfer), p.fg_muted)).child(stop_button(
                id,
                "Cancel the upload",
                cx,
            )),
        }
    }

    pub fn draw(&self, cx: &App) -> Div {
        let p = cx.palette();
        let (release, account) = (self.release, self.account);
        let transfers = hub(cx).read(cx).engine.transfers();
        let writable = self.writable && !release.immutable && release.id > 0;
        let line = |inner: Div| vstack(0.).border_t_1().border_color(color(p.border_muted)).child(inner);
        // Half a file is nothing anybody could load.
        let files: Vec<_> = release.assets.iter().filter(|a| a.state != "starter").collect();
        let rows = files.iter().enumerate().map(|(i, file)| {
            let key = (self.at << 16) | i;
            let wanted = Wanted::file(self.repo, &release.tag_name, file);
            let shown = file.label.clone().filter(|l| !l.is_empty()).unwrap_or_else(|| file.name.clone());
            let (row, below) = self.row(wanted, shown, &transfers, key, cx);
            let row = row.when(writable, |d| d.child(self.change_buttons(file, key, cx)));
            line(row).child(below)
        });
        // A draft has no tag yet, so there is no code to load.
        let code =
            [("Source code (zip)", true), ("Source code (tar.gz)", false)].into_iter().filter(|_| !release.draft);
        let code: Vec<_> = code
            .map(|(shown, zip)| {
                let key = (self.at << 16) | (0xfffe + usize::from(zip));
                let wanted = Wanted::code(self.repo, &release.tag_name, zip);
                let (row, below) = self.row(wanted, shown.into(), &transfers, key, cx);
                line(row).child(below)
            })
            .collect();
        let goes_up = |t: &&Transfer| {
            let here = matches!(t.way, Direction::Up { release: id, .. } if id == release.id);
            here && t.account == account && !matches!(t.stage, Stage::Done { .. })
        };
        let uploads: Vec<_> = transfers.iter().filter(goes_up).collect();
        let waits = uploads.iter().any(|t| matches!(&t.way, Direction::Up { then: Some(_), .. }));
        let waits = (waits && release.draft)
            .then(|| small_note("The release goes out as soon as these files are up.", cx).px(px(16.)).pb(px(8.)));
        let put_up = {
            let (repo, tag, id) = (self.repo.to_string(), release.tag_name.clone(), release.id);
            move |files: Vec<NewFile>, cx: &mut App| {
                hub(cx).read(cx).engine.upload_files(account, &repo, &tag, id, &files);
            }
        };
        let (chosen, dropped) = (put_up.clone(), put_up);
        let add = Button::new(("add-files", self.at)).small().icon(Octicon::Plus).label("Add files");
        let add = add.on_click(move |_, _, cx| choose_files(cx, chosen.clone()));
        let count = files.len() + code.len();
        let head = hstack(8.)
            .px(px(16.))
            .h(px(40.))
            .border_t_1()
            .border_color(color(p.border_default))
            .child(strong("Assets"))
            .child(counter(count, p))
            .child(div().flex_1())
            .when(writable, |d| d.child(add));
        vstack(0.)
            .w_full()
            .when(writable, |d| {
                d.drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(color(p.bg_accent_muted)))
                    .on_drop(move |paths: &ExternalPaths, _, cx| dropped(new_files(paths.paths()), cx))
            })
            .when(count + uploads.len() > 0 || writable, |d| d.child(head))
            .children(rows)
            .children(uploads.into_iter().map(|t| line(self.upload_row(t, cx)).children(trouble(t, cx))))
            .children(waits)
            .children(code)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn folders_are_no_files_of_a_release() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a b.zip");
        std::fs::write(&file, "x").unwrap();
        let files = new_files(&[dir.path().into(), file.clone(), dir.path().join("gone")]);
        assert_eq!(files, [NewFile { path: file, name: "a b.zip".into(), label: None }]);
    }
}
