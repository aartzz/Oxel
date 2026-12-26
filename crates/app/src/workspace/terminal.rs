//! Copilot's own program in the user's terminal. GitHub has no API for talking to it.

use std::{ffi::OsStr, path::PathBuf};

use gpui_kit::*;
use sync::GhInfo;
use ui::WindowExt;
use views::{Route, hub, terminal};

use super::Workspace;

impl Workspace {
    /// The clone that the page in front is about, or why there is none.
    fn folder(&self, cx: &App) -> Result<PathBuf, String> {
        let route = &self.tabs[self.active].place.route;
        if let Route::Local { path } = route {
            return Ok(path.clone());
        }
        let (repo, _) = route
            .section()
            .ok_or("Copilot works in the folder of a repository. Open a repository first, then try again.")?;
        let clone = hub(cx).read(cx).clone_of(&repo).map(|clone| clone.path.clone());
        clone.ok_or_else(|| {
            ui::words::here(format!(
                "Copilot works in the folder of a repository, and Oxel knows no clone of {repo} on this Mac."
            ))
        })
    }

    pub(super) fn ask_in_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let gh = match hub(cx).read(cx).engine.gh() {
            GhInfo::Found { path, .. } => Ok(path),
            GhInfo::Off => Err("This needs GitHub's gh command, which is turned off in Oxel's settings.".into()),
            GhInfo::Looking => Err("Oxel is still looking for GitHub's gh command. Try again in a moment.".into()),
            GhInfo::Trouble(why) => Err(format!("This needs GitHub's gh command, but {why}")),
        };
        let started = self.folder(cx).and_then(|folder| {
            let command = [gh?.into_os_string(), "copilot".into()];
            let command: Vec<&OsStr> = command.iter().map(|word| word.as_os_str()).collect();
            terminal::run(&folder, &command).map_err(|e| format!("The terminal didn't open: {e}."))
        });
        if let Err(why) = started {
            window.open_alert_dialog(cx, move |dialog, _, _| {
                dialog.title("Copilot can't start in the terminal").description(why.clone())
            });
        }
    }
}
