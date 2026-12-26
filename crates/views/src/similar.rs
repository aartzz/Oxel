//! The switch "Similar words" above lists of issues. GitHub then also finds what means the same, best match first.

use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Switch, color};

use crate::{bits::hstack, hub, terms};

/// Belongs to one list, and isn't kept. Only issues can be searched like this, says GitHub's documentation.
#[derive(Default)]
pub(crate) struct Similar {
    on: bool,
    /// GitHub refused this search. The switch is away until the search changes.
    refused: Option<String>,
}

impl Similar {
    /// Whether this search is asked that way. Filters alone have no meaning to go by.
    pub fn applies(&self, query: &str) -> bool {
        self.on && terms::has_words(query)
    }

    pub fn set(&mut self, on: bool) {
        self.on = on;
    }

    /// Another search may be fine for GitHub.
    pub fn searching(&mut self, old: &str, new: &str) {
        if old != new {
            self.refused = None;
        }
    }

    /// Turns itself off if GitHub refused the first page. Being offline or out of requests is no refusal.
    pub fn gave_up(&mut self, query: &str, account: u64, first_page: &str, cx: &App) -> bool {
        if !self.applies(query) {
            return false;
        }
        let first = hub(cx).read(cx).engine.page_state(account, first_page);
        let gave_up = first.refused;
        if gave_up {
            self.on = false;
            self.refused = Some(first.error.unwrap_or_default());
        }
        gave_up
    }

    pub fn switch(&self, query: &str, set: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Option<AnyElement> {
        let shown = self.refused.is_none() && terms::has_words(query);
        shown.then(|| {
            let switch = Switch::new("similar").label("Similar words").checked(self.on).on_click(set);
            div().flex_none().child(switch).into_any_element()
        })
    }

    /// Says when the list isn't what the switch promises. `exact` is GitHub's word that it looked for the exact words.
    pub fn note(&self, query: &str, exact: bool, cx: &App) -> Option<AnyElement> {
        let text = match &self.refused {
            Some(why) => format!("GitHub can't look for similar words here, so these have the exact words. {why}"),
            None if exact && self.applies(query) => {
                "GitHub looked for the exact words this time, not for similar ones.".into()
            }
            None => return None,
        };
        let p = cx.palette();
        let note = hstack(8.).id("similar-note").flex_none().text_size(px(12.)).text_color(color(p.fg_muted));
        Some(note.child(div().min_w_0().child(text)).into_any_element())
    }
}
