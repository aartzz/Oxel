//! License summary box above the license text, from `GET /licenses/{key}`.

use github::code::LicenseDetail;
use gpui_kit::{prelude::*, *};
use sync::code as wants;
use ui::{ActiveLook, Octicon, color, octicon};

use super::CodePage;
use crate::{
    bits::{hstack, strong, subheading, vstack},
    hub,
};

/// License summaries barely change, so keep them for a week.
const WEEK: u64 = 7 * 24 * 60 * 60;

/// Human-readable label for a GitHub license permission, limitation, or condition slug.
pub(super) fn readable_name(slug: &str) -> String {
    match slug {
        "commercial-use" => "Commercial use".into(),
        "include-copyright" => "License and copyright notice".into(),
        "document-changes" => "State changes".into(),
        "disclose-source" => "Disclose source".into(),
        "same-license" => "Same license".into(),
        "patent-use" => "Patent use".into(),
        "private-use" => "Private use".into(),
        "trademark-use" => "Trademark use".into(),
        other => {
            let spaced = other.replace('-', " ");
            let mut chars = spaced.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect(),
                None => String::new(),
            }
        }
    }
}

impl CodePage {
    /// Loads the license summary when the License tab is open and the license is known to GitHub.
    pub(super) fn reload_license(&mut self, open: bool, cx: &App) {
        if !open {
            self.license = None;
            return;
        }
        let license_key = self
            .repo_info
            .as_ref()
            .and_then(|repo| repo.license.as_ref())
            .map(|lic| lic.key.as_str())
            .filter(|key| !key.is_empty() && *key != "other");
        let Some(license_key) = license_key else {
            self.license = None;
            return;
        };
        let want = wants::license(license_key);
        let key = want.key();
        if !self.keys.contains(&key) {
            self.want(want, WEEK, cx);
        }
        self.license = hub(cx).read(cx).store.page_as::<LicenseDetail>(self.account, &key).ok().flatten();
    }

    /// Summary card above the license text: name, description, permissions, limitations, conditions.
    pub(super) fn license_box(&self, cx: &App) -> Option<AnyElement> {
        let info = self.license.as_ref()?;
        let p = cx.palette();
        let column = |title: &'static str, icon: Octicon, tint: u32, items: &[String]| {
            let rows = items.iter().map(|slug| {
                hstack(6.)
                    .items_start()
                    .child(octicon(icon, tint).size(px(14.)).mt(px(3.)))
                    .child(div().flex_1().min_w_0().text_size(px(14.)).child(readable_name(slug)))
            });
            vstack(6.).flex_1().min_w(px(180.)).child(strong(title).text_size(px(14.))).children(rows)
        };
        let columns: Vec<_> = [
            ("Permissions", Octicon::Check, p.fg_success, info.permissions.as_slice()),
            ("Limitations", Octicon::X, p.fg_danger, info.limitations.as_slice()),
            ("Conditions", Octicon::Info, p.fg_accent, info.conditions.as_slice()),
        ]
        .into_iter()
        .filter(|(_, _, _, items)| !items.is_empty())
        .map(|(title, icon, tint, items)| column(title, icon, tint, items))
        .collect();

        Some(
            vstack(12.)
                .w_full()
                .px(px(24.))
                .py(px(16.))
                .bg(color(p.bg_muted))
                .border_l_1()
                .border_r_1()
                .border_b_1()
                .border_color(color(p.border_default))
                .child(hstack(8.).child(octicon(Octicon::Law, p.fg_muted)).child(subheading(info.name.clone())))
                .when(!info.description.is_empty(), |d| {
                    d.child(div().text_size(px(14.)).text_color(color(p.fg_muted)).child(info.description.clone()))
                })
                .when(!columns.is_empty(), |d| {
                    d.child(div().w_full().flex().flex_wrap().gap(px(16.)).pt(px(4.)).children(columns))
                })
                .child(
                    div()
                        .pt(px(8.))
                        .border_t_1()
                        .border_color(color(p.border_muted))
                        .text_size(px(12.))
                        .text_color(color(p.fg_muted))
                        .child("This is not legal advice."),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn readable_names_match_github() {
        assert_eq!(readable_name("commercial-use"), "Commercial use");
        assert_eq!(readable_name("include-copyright"), "License and copyright notice");
        assert_eq!(readable_name("document-changes"), "State changes");
        assert_eq!(readable_name("disclose-source"), "Disclose source");
        assert_eq!(readable_name("same-license"), "Same license");
        assert_eq!(readable_name("patent-use"), "Patent use");
        assert_eq!(readable_name("private-use"), "Private use");
        assert_eq!(readable_name("trademark-use"), "Trademark use");
        assert_eq!(readable_name("liability"), "Liability");
        assert_eq!(readable_name("warranty"), "Warranty");
        assert_eq!(readable_name("network-use-disclose"), "Network use disclose");
        assert_eq!(readable_name(""), "");
    }
}
