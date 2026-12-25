//! Fetching what a list shows before anyone opens it: the first ten threads, once the list has been
//! still for a second.

use std::time::Duration;

use gpui_kit::*;
use sync::Health;

use crate::{Route, hub};

const STILL: Duration = Duration::from_secs(1);
const THREADS: usize = 10;

#[derive(Default)]
pub(crate) struct Ahead {
    /// What the list showed when it was last drawn, and where it was.
    seen: Option<(Pixels, Vec<Route>)>,
    wait: Option<Task<()>>,
}

impl Ahead {
    /// Called whenever a list is drawn. `route` names the thread of a row, from the first that shows.
    /// Any change starts the second anew, so scrolling through a list fetches nothing.
    pub(crate) fn look<V: 'static>(
        &mut self,
        account: u64,
        list: &ListState,
        route: impl Fn(usize) -> Option<Route>,
        cx: &mut Context<V>,
    ) {
        let top = list.logical_scroll_top();
        // A thread can stand in two groups.
        let mut routes: Vec<Route> = vec![];
        for route in (top.item_ix..).map_while(route) {
            if routes.len() == THREADS {
                break;
            }
            if !routes.contains(&route) {
                routes.push(route);
            }
        }
        let now = (top.offset_in_item, routes);
        if self.seen.as_ref() == Some(&now) {
            return;
        }
        let routes = now.1.clone();
        self.seen = Some(now);
        self.wait = (!routes.is_empty()).then(|| {
            cx.spawn(async move |_, cx| {
                cx.background_executor().timer(STILL).await;
                cx.update(|cx| fetch(account, &routes, cx));
            })
        });
    }
}

/// In the background budget: the engine skips it once half of the hour's requests are gone, and what
/// is younger than five minutes isn't asked for.
fn fetch(account: u64, routes: &[Route], cx: &App) {
    let engine = &hub(cx).read(cx).engine;
    if !matches!(engine.status(account).health, Health::Fine | Health::Starting) {
        return;
    }
    for route in routes {
        match route {
            Route::Pull { repo, number, .. } => engine.prefetch(account, repo, *number, true),
            Route::Issue { repo, number } => engine.prefetch(account, repo, *number, false),
            _ => {}
        }
    }
}
