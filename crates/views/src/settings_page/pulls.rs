//! How pull requests and diffs are shown and reviewed.

use gpui_kit::{prelude::*, *};

use super::rows::{group, int_stepper, page, row, segmented, toggle_row};
use crate::hub;
use settings::{DiffView, MergeMethod};

pub struct PullRequests;

impl Render for PullRequests {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = hub(cx).read(cx).settings.clone();
        let diffs = group("Diffs", cx)
            .child(row(
                "View",
                "How changes are laid out. By width splits when there is room.",
                false,
                segmented(
                    &["diff", "view"],
                    s.diff.view,
                    &[
                        ("Unified", "unified", DiffView::Unified),
                        ("Split", "split", DiffView::Split),
                        ("By width", "width", DiffView::Width),
                    ],
                    cx,
                ),
                cx,
            ))
            .child(row(
                "Tab width",
                "Spaces per tab in diffs and files. Copying still gives tabs.",
                false,
                segmented(
                    &["diff", "tab_width"],
                    s.diff.tab_width,
                    &[("2", 2i64, 2u8), ("4", 4i64, 4u8), ("8", 8i64, 8u8)],
                    cx,
                ),
                cx,
            ))
            .child(toggle_row(
                "Hide whitespace changes",
                "Start diffs without changes that are only in spaces or tabs.",
                &["diff", "hide_whitespace"],
                s.diff.hide_whitespace,
                false,
                cx,
            ))
            .child(row(
                "Context lines",
                "Unchanged lines around each change in local diffs, at least 1 where you stage. GitHub always sends 3.",
                false,
                int_stepper("context lines", &["diff", "context"], i32::from(s.diff.context), 0, 20),
                cx,
            ));
        let reviews = group("Reviews", cx).child(toggle_row(
            "Keep line comments in Oxel until I send the review",
            "Otherwise they are saved as a pending review on GitHub, which only you can see.",
            &["reviews", "keep_drafts_local"],
            s.reviews.keep_drafts_local,
            false,
            cx,
        ));
        let method = row(
            "Merge method",
            "Last used remembers your choice for each repository.",
            false,
            segmented(
                &["merge", "method"],
                s.merge.method,
                &[
                    ("Last used", "last", MergeMethod::Last),
                    ("Merge", "merge", MergeMethod::Merge),
                    ("Squash", "squash", MergeMethod::Squash),
                    ("Rebase", "rebase", MergeMethod::Rebase),
                ],
                cx,
            ),
            cx,
        );
        page("pull-request-settings", [diffs, reviews, group("Merging", cx).child(method)], cx)
    }
}
