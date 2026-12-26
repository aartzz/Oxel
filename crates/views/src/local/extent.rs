//! What this clone holds, and which folders to keep.

use super::{BusyOp, LocalPage};
use crate::bits::{hstack, strong, vstack};
use git::{Extent, Repo};
use gpui_kit::{prelude::*, *};
use ui::{Button, Checkbox, Disableable};

pub(super) struct Contents {
    extent: Extent,
    folders: Vec<String>,
    picked: Vec<bool>,
}

impl Contents {
    pub(super) fn read(repo: &Repo) -> git::Result<Self> {
        let extent = repo.extent()?;
        let mut folders = repo.top_folders()?;
        if let Some(kept) = &extent.folders {
            for name in kept {
                if !folders.contains(name) {
                    folders.push(name.clone());
                }
            }
        }
        let picked =
            folders.iter().map(|name| extent.folders.as_ref().is_none_or(|kept| kept.contains(name))).collect();
        Ok(Self { extent, folders, picked })
    }

    pub(super) fn rows(&self, busy: bool, cx: &Context<LocalPage>) -> Div {
        let mut rows = vstack(8.).child(strong("What this clone holds"));
        if self.extent.no_history {
            rows = rows.child(hstack(8.).child("Only recent history").child(
                Button::new("full-history").small().label("Get the full history").disabled(busy).on_click(cx.listener(
                    |this, _, _, cx| {
                        let remote = this.default_remote();
                        this.run_progress_mutation(
                            BusyOp::Here,
                            false,
                            move |repo, p| repo.fetch_history(&remote, p),
                            cx,
                        );
                    },
                )),
            ));
        } else {
            rows = rows.child("Full history");
        }
        rows = rows.child(if self.extent.no_contents {
            "File contents are fetched when needed."
        } else {
            "File contents are included."
        });
        if self.extent.patterns {
            return rows.child("Git uses patterns to pick folders. Change them in the terminal.");
        }
        if self.folders.is_empty() {
            return rows;
        }
        rows = rows.child(ui::mac!("Folders to keep on this Mac"));
        for (i, name) in self.folders.iter().enumerate() {
            rows = rows.child(
                Checkbox::new(("folder", i)).label(name.clone()).checked(self.picked[i]).disabled(busy).on_change(
                    cx.listener(move |this, on: &bool, _, cx| {
                        if let Some(data) = &mut this.here.data {
                            data.contents.picked[i] = *on;
                        }
                        cx.notify();
                    }),
                ),
            );
        }
        rows.child(
            hstack(8.).child(
                Button::new("apply-folders")
                    .small()
                    .label("Apply")
                    .disabled(busy || !self.picked.contains(&true))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let Some(data) = &this.here.data else { return };
                        let contents = &data.contents;
                        let mut keep = Vec::new();
                        if contents.picked.contains(&false) {
                            for (folder, on) in contents.folders.iter().zip(&contents.picked) {
                                if *on {
                                    keep.push(folder.clone());
                                }
                            }
                        }
                        this.run_mutation(BusyOp::Here, false, move |repo| repo.set_folders(&keep), cx);
                    })),
            ),
        )
    }
}
