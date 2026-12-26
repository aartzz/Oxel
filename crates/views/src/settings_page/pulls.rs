//! How pull requests are reviewed.

use gpui_kit::{prelude::*, *};

use super::rows::{group, page, row, segmented, toggle_row};
use crate::hub;
use settings::MergeMethod;

pub struct PullRequests;

impl Render for PullRequests {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let reviews = group("Reviews", cx).child(toggle_row(
            "Keep line comments in Oxel until I send the review",
            "Otherwise they are saved as a pending review on GitHub, which only you can see.",
            &["reviews", "keep_drafts_local"],
            hub(cx).read(cx).settings.reviews.keep_drafts_local,
            false,
            cx,
        ));
        let method = row(
            "Merge method",
            "Last used remembers your choice for each repository.",
            false,
            segmented(
                &["merge", "method"],
                hub(cx).read(cx).settings.merge.method,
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
        page("pull-request-settings", [reviews, group("Merging", cx).child(method)], cx)
    }
}
