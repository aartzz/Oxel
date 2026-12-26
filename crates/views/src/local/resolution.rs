//! The header's push button follows the pull request, including across forks.
use super::*;
use sync::{Priority, wants};

impl LocalPage {
    pub(super) fn resolution_notice(&self, cx: &App) -> Option<Div> {
        let words = if hub(cx).read(cx).blocked_tree.as_ref() == Some(&self.path) {
            format!("{} was already in use. Oxel left it unchanged.", self.path.display())
        } else {
            let note = self.resolution.as_ref().filter(|n| n.ready)?;
            if note.automatic {
                "No conflicts remain. Push the result to update the pull request.".into()
            } else {
                "Merge committed. Push the result to update the pull request.".into()
            }
        };
        Some(hstack(8.).px(px(16.)).py(px(6.)).bg(color(cx.palette().bg_muted)).child(words))
    }

    pub(super) fn push_resolution(&mut self, note: git::Resolution, cx: &mut Context<Self>) {
        let Some(tip) = self.status.as_ref().and_then(|s| s.head.oid.clone()) else { return };
        if !note.ready {
            return;
        }
        let target = note.target.clone();
        let pushed = tip.clone();
        self.run_mutation_then(
            BusyOp::Push,
            false,
            move |repo| repo.push_resolution(&note, &tip),
            move |this, result, cx| {
                match result {
                    Ok(()) => {
                        hub(cx).clone().update(cx, |hub, cx| {
                            let (account, repo, number) = (target.account, target.repo.clone(), target.number);
                            hub.pushed_resolutions.retain(|(_, path, _)| path != &this.path);
                            hub.pushed_resolutions.push((target, this.path.clone(), pushed));
                            for want in wants::thread(&repo, number, true) {
                                hub.engine.want(account, want, Priority::Now, 0);
                            }
                            hub.open(account, Route::Pull { repo, number, tab: Default::default() }, false, cx);
                        });
                    }
                    Err(GitError::Rejected(_)) => {
                        this.set_plain_error(
                            "The pull request branch moved. Fetch its latest commits before pushing again.".into(),
                            cx,
                        );
                        if let Some(err) = &mut this.error {
                            err.push_rejected = true;
                        }
                    }
                    Err(_) => return false,
                }
                true
            },
            cx,
        );
    }
}
