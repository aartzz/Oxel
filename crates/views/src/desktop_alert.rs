//! Single delivery boundary for desktop notifications.
//!
//! When `alerts.previews` is false, newly posted notifications replace visible text and clear
//! action buttons while preserving the routing tag unchanged.

use gpui_kit::*;

use crate::hub;

pub const HIDDEN_TITLE: &str = "Oxel";
pub const HIDDEN_BODY: &str = "New activity. Open Oxel to view it.";

/// Applies the `alerts.previews` preference immediately before sending a notification.
pub fn prepare(mut notification: SystemNotification, show_details: bool) -> SystemNotification {
    if show_details {
        return notification;
    }
    notification.title = HIDDEN_TITLE.into();
    notification.body = HIDDEN_BODY.into();
    notification.actions.clear();
    notification
}

/// Sends a desktop notification through the current `alerts.previews` setting.
pub fn send(notification: SystemNotification, cx: &App) {
    let show_details = hub(cx).read(cx).settings.alerts.previews;
    cx.show_system_notification(prepare(notification, show_details));
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn sample(tag: &str, title: &str, body: &str, actions: Vec<SystemNotificationAction>) -> SystemNotification {
        SystemNotification { tag: tag.into(), title: title.into(), body: body.into(), actions }
    }

    #[test]
    fn hidden_and_full_modes_transform_all_five_payload_shapes() {
        let actions = vec![
            SystemNotificationAction { id: "done".into(), label: "Done".into() },
            SystemNotificationAction { id: "snooze".into(), label: "Snooze until tomorrow".into() },
            SystemNotificationAction { id: "open".into(), label: "Open".into() },
        ];
        let cases = [
            sample(
                r#"{"place":{"account":1,"route":"inbox"},"thread":"secret-thread"}"#,
                "Secret thread title",
                "Mentioned by alice in acme/private-repo #99",
                actions.clone(),
            ),
            sample(
                r#"{"place":{"account":1,"route":"inbox"},"thread":null}"#,
                "3 new notifications",
                "acme/private-repo and secret-org/vault",
                vec![],
            ),
            sample(
                r#"{"account":1,"route":{"Run":{"repo":"acme/private-repo","id":77}}}"#,
                "Deploy secret-env",
                "Failed: Release #12 in acme/private-repo",
                vec![],
            ),
            sample(
                r#"{"account":1,"route":{"Issue":{"repo":"acme/private-repo","number":42}}}"#,
                "Private incident details",
                "New in \"secret query\": acme/private-repo #42",
                vec![],
            ),
            sample(
                r#"{"account":1,"route":{"Issues":"acme/private-repo"}}"#,
                "5 new matches for secret alias",
                "Query: label:confidential",
                vec![],
            ),
        ];

        for case in cases {
            let full = prepare(case.clone(), true);
            assert_eq!(full.tag, case.tag);
            assert_eq!(full.title, case.title);
            assert_eq!(full.body, case.body);
            assert_eq!(full.actions.len(), case.actions.len());

            let hidden = prepare(case.clone(), false);
            assert_eq!(hidden.tag.as_bytes(), case.tag.as_bytes());
            assert_eq!(hidden.title, HIDDEN_TITLE);
            assert_eq!(hidden.body, HIDDEN_BODY);
            assert!(hidden.actions.is_empty());
        }
    }
}
