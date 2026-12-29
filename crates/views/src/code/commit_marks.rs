//! Commit status check marks and signature verification popovers.

use github::{
    code::{CommitChecks, CommitVerification},
    lists::CheckState,
};
use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Octicon, Tooltip, color, octicon, time};

use crate::{
    Route,
    bits::{check_mark, hstack, leads_to, vstack},
};

/// Plain-English tooltip for a commit's check rollup, such as "3 of 4 checks passed".
pub fn checks_tooltip(checks: CommitChecks) -> String {
    let word = if checks.total == 1 { "check" } else { "checks" };
    match checks.state {
        CheckState::Passed => {
            if checks.passed > 0 {
                format!("{} of {} {word} passed", checks.passed, checks.total)
            } else {
                format!("{} {word} passed", checks.total)
            }
        }
        CheckState::Failed => {
            if checks.passed > 0 && checks.failed > 0 {
                format!("{} of {} {word} passed ({} failed)", checks.passed, checks.total, checks.failed)
            } else if checks.failed > 0 {
                format!("{} of {} {word} failed", checks.failed, checks.total)
            } else {
                format!("Checks failed ({})", checks.total)
            }
        }
        CheckState::Running => {
            if checks.passed > 0 {
                format!("{} of {} {word} passed, checks running", checks.passed, checks.total)
            } else {
                format!("{} {word} running", checks.total)
            }
        }
    }
}

/// Signature format inferred from the armored header at the start of `signature`.
pub fn signature_kind(signature: &str) -> Option<&'static str> {
    let trimmed = signature.trim_start();
    if trimmed.starts_with("-----BEGIN PGP") {
        Some("GPG")
    } else if trimmed.starts_with("-----BEGIN SSH") {
        Some("SSH")
    } else if trimmed.starts_with("-----BEGIN SIGNED MESSAGE") {
        Some("S/MIME")
    } else {
        None
    }
}

/// Readable explanation for a GitHub commit verification `reason`.
pub fn reason_sentence(reason: &str) -> &'static str {
    match reason {
        "valid" => "This commit was signed with the committer's verified signature.",
        "expired_key" => "The signing key has expired.",
        "not_signing_key" => "The key used is not a signing key.",
        "gpgverify_error" => "GitHub could not verify this signature due to an internal error.",
        "gpgverify_unavailable" => "Signature verification is temporarily unavailable.",
        "unknown_signature_type" => "This signature uses an unrecognized format.",
        "no_user" => "No GitHub user is associated with the committer's email address.",
        "unverified_email" => "The email address on this commit is not verified.",
        "bad_email" => "The email address on this commit does not match the signing key.",
        "unknown_key" => "No public key was found to verify this signature.",
        "malformed_signature" => "This signature is malformed and could not be read.",
        "invalid" => "This signature is invalid.",
        _ => "This signature could not be verified.",
    }
}

/// Sentence shown inside the signature popover.
pub fn verification_sentence(v: &CommitVerification) -> &'static str {
    if v.verified {
        "This commit was signed with the committer's verified signature."
    } else {
        reason_sentence(&v.reason)
    }
}

/// Whether to show a "Verified" or "Unverified" badge for `v`. Unsigned commits show nothing.
pub fn show_verification(v: &CommitVerification) -> bool {
    if v.verified {
        return true;
    }
    if v.reason == "unsigned" {
        return false;
    }
    v.signature.as_deref().is_some_and(|s| !s.is_empty()) || !v.reason.is_empty()
}

/// Clickable check mark beside a commit row that opens the commit page.
pub fn checks_link(
    id: impl Into<ElementId>,
    checks: CommitChecks,
    account: u64,
    repo: String,
    sha: String,
    cx: &App,
) -> Stateful<Div> {
    let p = cx.palette();
    let (icon, tint, _) = check_mark(checks.state, p);
    let tip = checks_tooltip(checks);
    let tip_for_box = tip.clone();
    let route = Route::Commit { repo, sha };
    let mark = div()
        .id(id)
        .aria_label(tip)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .p(px(2.))
        .rounded(px(4.))
        .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
        .tooltip(move |w, cx| Tooltip::new(tip_for_box.clone()).build(w, cx))
        .child(octicon(icon, tint));
    leads_to(mark, account, route)
}

/// Non-navigating check mark with tooltip for the commit summary card.
pub fn checks_badge(id: impl Into<ElementId>, checks: CommitChecks, cx: &App) -> Stateful<Div> {
    let p = cx.palette();
    let (icon, tint, _) = check_mark(checks.state, p);
    let tip = checks_tooltip(checks);
    let tip_for_box = tip.clone();
    div()
        .id(id)
        .aria_label(tip)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .tooltip(move |w, cx| Tooltip::new(tip_for_box.clone()).build(w, cx))
        .child(octicon(icon, tint))
}

/// "Verified" or "Unverified" badge button with an anchored details popover.
#[allow(clippy::too_many_arguments)]
pub fn signature_badge(
    id: impl Into<ElementId>,
    v: &CommitVerification,
    open: bool,
    align_right: bool,
    on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_close: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Option<Div> {
    if !show_verification(v) {
        return None;
    }
    let p = cx.palette();
    let (label, fg, border, icon) = if v.verified {
        ("Verified", p.fg_success, p.border_success_muted, Octicon::Verified)
    } else {
        ("Unverified", p.fg_attention, p.border_attention_muted, Octicon::Unverified)
    };
    let kind = v.signature.as_deref().and_then(signature_kind);
    let verified_at = v
        .verified
        .then(|| v.verified_at.as_deref().filter(|s| !s.is_empty()))
        .flatten()
        .map(|ts| time::day(ts).unwrap_or_else(|| ts.to_string()));
    let sentence = verification_sentence(v);

    let button = ui::guard_menu_trigger(
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(format!("{label} commit signature"))
            .aria_expanded(open)
            .flex_none()
            .px(px(7.))
            .border_1()
            .border_color(color(border))
            .rounded_full()
            .text_size(px(12.))
            .line_height(px(18.))
            .text_color(color(fg))
            .cursor_pointer()
            .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
            .on_click(move |e, w, cx| {
                cx.stop_propagation();
                if !ui::take_closed_trigger(e, w, cx) {
                    on_toggle(e, w, cx);
                }
            }),
        open,
    )
    .child(label);

    Some(div().relative().flex_none().child(button).when(open, |d| {
        let card = vstack(6.)
            .id("signature-popover")
            .occlude()
            .w(px(280.))
            .p(px(12.))
            .rounded(px(8.))
            .border_1()
            .border_color(color(p.overlay_border))
            .bg(color(p.overlay_bg))
            .text_color(color(p.fg_default))
            .shadow_lg()
            .child(
                hstack(6.)
                    .child(octicon(icon, fg))
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(14.)).child(label)),
            )
            .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(sentence))
            .when_some(kind, |box_el, kind| {
                box_el.child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(format!("Signature: {kind}")))
            })
            .when_some(verified_at, |box_el, when| {
                box_el.child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(format!("Verified {when}")))
            });

        let below =
            div().absolute().top(px(26.)).when(align_right, |el| el.right_0()).when(!align_right, |el| el.left_0());
        d.child(deferred(below.on_mouse_down_out(on_close).child(card)).with_priority(2))
    }))
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn formats_check_tooltips() {
        assert_eq!(
            checks_tooltip(CommitChecks { state: CheckState::Passed, passed: 4, failed: 0, total: 4 }),
            "4 of 4 checks passed"
        );
        assert_eq!(
            checks_tooltip(CommitChecks { state: CheckState::Passed, passed: 1, failed: 0, total: 1 }),
            "1 of 1 check passed"
        );
        assert_eq!(
            checks_tooltip(CommitChecks { state: CheckState::Failed, passed: 3, failed: 1, total: 4 }),
            "3 of 4 checks passed (1 failed)"
        );
        assert_eq!(
            checks_tooltip(CommitChecks { state: CheckState::Failed, passed: 0, failed: 2, total: 2 }),
            "2 of 2 checks failed"
        );
        assert_eq!(
            checks_tooltip(CommitChecks { state: CheckState::Running, passed: 2, failed: 0, total: 3 }),
            "2 of 3 checks passed, checks running"
        );
        assert_eq!(
            checks_tooltip(CommitChecks { state: CheckState::Running, passed: 0, failed: 0, total: 1 }),
            "1 check running"
        );
    }

    #[test]
    fn detects_signature_kind() {
        assert_eq!(signature_kind("-----BEGIN PGP SIGNATURE-----\nabc"), Some("GPG"));
        assert_eq!(signature_kind("  -----BEGIN SSH SIGNATURE-----\nabc"), Some("SSH"));
        assert_eq!(signature_kind("-----BEGIN SIGNED MESSAGE-----\nabc"), Some("S/MIME"));
        assert_eq!(signature_kind("unknown"), None);
    }

    #[test]
    fn explains_every_verification_reason() {
        let reasons = [
            "expired_key",
            "not_signing_key",
            "gpgverify_error",
            "gpgverify_unavailable",
            "unknown_signature_type",
            "no_user",
            "unverified_email",
            "bad_email",
            "unknown_key",
            "malformed_signature",
            "invalid",
        ];
        for r in reasons {
            let s = reason_sentence(r);
            assert!(!s.is_empty(), "empty sentence for {r}");
            assert_ne!(s, reason_sentence("something_else"), "fell back to default for {r}");
        }
        let verified = CommitVerification { verified: true, reason: "valid".into(), ..Default::default() };
        assert_eq!(verification_sentence(&verified), "This commit was signed with the committer's verified signature.");
    }

    #[test]
    fn unsigned_commits_show_no_badge() {
        let unsigned = CommitVerification { verified: false, reason: "unsigned".into(), ..Default::default() };
        assert!(!show_verification(&unsigned));

        let unverified = CommitVerification {
            verified: false,
            reason: "unknown_key".into(),
            signature: Some("-----BEGIN PGP SIGNATURE-----\n...".into()),
            verified_at: None,
        };
        assert!(show_verification(&unverified));

        let verified = CommitVerification { verified: true, reason: "valid".into(), ..Default::default() };
        assert!(show_verification(&verified));
    }
}
