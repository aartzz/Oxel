use super::*;
use sync::stacks::{parent_pull, stacks_for};

#[derive(Clone, Copy, Default)]
pub(super) struct Choice {
    pub parent: Option<(u64, Option<u64>)>,
    pub off: bool,
}

impl NewPullPage {
    pub(super) fn load_parent(&mut self, cx: &App) {
        let old = self.stack.parent.take();
        if self.base.is_empty() || self.head.contains(':') {
            return;
        }
        let lookup = parent_pull(&self.repo, &self.base);
        let store = hub(cx).read(cx).store.clone();
        let Ok(Some(items)) = store.page_as::<Vec<github::models::PullRequest>>(self.account, &lookup.key()) else {
            return;
        };
        let [pr] = items.as_slice() else { return };
        if !pr.is_open()
            || pr.number == 0
            || pr.head.name != self.base
            || !pr.head.repo.as_ref().is_some_and(|r| r.full_name.eq_ignore_ascii_case(&self.repo))
        {
            return;
        }
        let want = stacks_for(&self.repo, pr.number);
        if !self.keys.contains(&want.key()) {
            self.want(want.clone(), 15, cx)
        }
        let Ok(Some(stacks)) = store.page_as::<Vec<github::stacks::RestStack>>(self.account, &want.key()) else {
            return;
        };
        let mut open = stacks.iter().filter(|s| s.open);
        let stack = match open.next() {
            None => None,
            Some(s)
                if s.number > 0
                    && open.next().is_none()
                    && s.pull_requests.last().is_some_and(|p| p.number == pr.number) =>
            {
                Some(s.number)
            }
            _ => return,
        };
        self.stack.parent = Some((pr.number, stack));
        if old != self.stack.parent {
            self.stack.off = false
        }
    }
    pub(super) fn stack_switch(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (number, _) = self.stack.parent?;
        let label = format!("On top of #{number}");
        let toggle = Switch::new("on-top").accessibility_label(label.clone()).checked(!self.stack.off).on_click(
            cx.listener(|this, checked: &bool, _, cx| {
                if this.pending_id.is_none() {
                    this.stack.off = !*checked;
                    cx.notify()
                }
            }),
        );
        Some(hstack(8.).child(toggle).child(label).into_any_element())
    }
}
