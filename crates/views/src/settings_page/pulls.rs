//! How pull requests are reviewed.

use gpui_kit::{prelude::*, *};

use super::rows::{group, page, toggle_row};
use crate::hub;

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
        page("pull-request-settings", [reviews], cx)
    }
}
