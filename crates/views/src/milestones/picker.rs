//! Extra choices at the end of a milestone search.

use super::*;
use crate::picker::{Picker, PickerItem, PickerVisual, Typed};
use crate::thread::side::due_label;
use std::cell::RefCell;

pub(crate) fn attach(picker: &Entity<Picker>, account: u64, repo: &str, cx: &mut App) {
    let wants = [editing::milestones(repo), labels::closed_milestones(repo), labels::page(repo, None)];
    for w in &wants {
        hub(cx).read(cx).engine.want(account, w.clone(), Priority::Now, 15)
    }
    let repo = repo.to_owned();
    picker.update(cx, |p, cx| {
        let typed = Rc::new(RefCell::new(String::new()));
        update(p, account, &repo, "", cx);
        let (query, name) = (typed.clone(), repo.clone());
        cx.subscribe(picker, move |p, _, event: &Typed, cx| {
            query.replace(event.0.clone());
            update(p, account, &name, &event.0, cx)
        })
        .detach();
        cx.subscribe(&hub(cx).clone(), move |p, _, event: &Change, cx| {
            if matches!(event,Change::Page(a,key) if *a==account && wants.iter().any(|w|w.key()==*key)) {
                update(p, account, &repo, &typed.borrow(), cx)
            }
        })
        .detach();
    });
}

fn update(p: &mut Picker, account: u64, repo: &str, typed: &str, cx: &mut Context<Picker>) {
    let h = hub(cx).read(cx);
    let key = editing::milestones(repo).key();
    let open = h.store.list::<Milestone>(account, &key).ok().flatten();
    let closed = h.store.list::<Milestone>(account, &labels::closed_milestones(repo).key()).ok().flatten();
    let words = typed.to_lowercase();
    let mut items: Vec<_> = open
        .iter()
        .flatten()
        .filter(|m| m.number != 0 && words.split_whitespace().all(|w| m.title.to_lowercase().contains(w)))
        .map(|m| PickerItem {
            id: m.number.to_string(),
            title: m.title.clone(),
            detail: Some(due_label(m.due_on.as_deref()).unwrap_or_else(|| "No due date".into())),
            visual: PickerVisual::Icon(Octicon::Milestone),
        })
        .collect();
    if !typed.is_empty()
        && can_write(account, repo, cx)
        && !open.iter().chain(&closed).flatten().any(|m| labels::same_name(&m.title, typed))
    {
        items.push(PickerItem {
            id: format!("create:{typed}"),
            title: format!("Create milestone \"{typed}\""),
            detail: None,
            visual: PickerVisual::Icon(Octicon::Plus),
        });
    }
    items.push(PickerItem {
        id: "edit".into(),
        title: "Edit milestones".into(),
        detail: None,
        visual: PickerVisual::Icon(Octicon::Gear),
    });
    p.set_found(items, h.engine.page_state(account, &key).loading, typed.into(), cx);
}

pub(crate) fn action<T: 'static>(
    account: u64,
    repo: &str,
    chosen: &[String],
    window: &mut Window,
    cx: &mut Context<T>,
    pick: impl Fn(&mut T, u64, &mut Context<T>) + 'static,
) -> bool {
    let Some(id) = chosen.first() else { return false };
    if id == "edit" {
        hub(cx)
            .clone()
            .update(cx, |h, cx| h.open(account, Route::Milestones { repo: repo.into(), closed: false }, false, cx));
        return true;
    }
    let Some(title) = id.strip_prefix("create:") else { return false };
    let change = MilestoneChange::Create { title: title.into(), description: String::new(), due: None };
    let action = Action::Milestone { repo: repo.into(), change };
    let hub = hub(cx).clone();
    let result = hub.read(cx).engine.create(account, action);
    let entry = match result {
        Ok(id) => id,
        Err(e) => {
            failure(e.to_string(), window, cx);
            return true;
        }
    };
    let holder: std::rc::Rc<std::cell::RefCell<Option<Subscription>>> = Default::default();
    let drop_when_done = holder.clone();
    let sub = cx.subscribe_in(&hub, window, move |this, h, event: &Change, window, cx| {
        if !matches!(event, Change::Outbox(a) if *a == account) {
            return;
        }
        let store = h.read(cx).store.clone();
        if let Ok(Some(m)) = store.setting::<sync::Created>(&format!("created:{entry}")) {
            drop_when_done.borrow_mut().take();
            pick(this, m.number, cx);
        } else if let Ok(entries) = store.outbox(Some(account))
            && let Some(e) = entries.iter().find(|e| e.id == entry as i64 && e.state == OutboxState::Failed)
        {
            drop_when_done.borrow_mut().take();
            failure(refused::why(e.error.as_deref().unwrap_or_default()), window, cx);
        }
    });
    *holder.borrow_mut() = Some(sub);
    true
}

fn failure(text: String, window: &mut Window, cx: &mut App) {
    window.open_alert_dialog(cx, move |dialog, _, _| {
        dialog.title("Could not create milestone").description(text.clone())
    });
}
