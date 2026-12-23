//! Small pieces that several pages draw.

use github::models::{Label, User};
use gpui_kit::{prelude::*, *};
use render::diff::{FileDiff, RowKind};
use ui::{ActiveLook, Octicon, Palette, color, octicon};

use crate::avatar;

pub fn hstack(gap: f32) -> Div {
    div().flex().items_center().gap(px(gap))
}

pub fn vstack(gap: f32) -> Div {
    div().flex().flex_col().gap(px(gap))
}

pub fn strong(text: impl Into<SharedString>) -> Div {
    div().flex_none().font_weight(FontWeight::SEMIBOLD).child(text.into())
}

/// The height of a list row, which the density setting can make smaller.
pub fn row_height(comfortable: f32, compact: f32, cx: &App) -> Pixels {
    px(if cx.look().compact { compact } else { comfortable })
}

/// A small outlined word, such as "Member" or "Outdated".
pub fn tag(text: impl Into<SharedString>, hex: u32, border: u32) -> Div {
    div()
        .flex_none()
        .px(px(7.))
        .border_1()
        .border_color(color(border))
        .rounded_full()
        .text_size(px(12.))
        .line_height(px(18.))
        .text_color(color(hex))
        .child(text.into())
}

/// A number next to a tab or heading.
pub fn counter(n: impl ToString, p: &Palette) -> Div {
    div()
        .px(px(6.))
        .rounded_full()
        .bg(color(p.bg_neutral_muted))
        .text_size(px(12.))
        .line_height(px(18.))
        .font_weight(FontWeight::MEDIUM)
        .child(n.to_string())
}

/// `+12 −3`
pub fn line_counts(added: u64, removed: u64, p: &Palette) -> Div {
    hstack(6.)
        .flex_none()
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(div().text_color(color(p.fg_success)).child(format!("+{added}")))
        .child(div().text_color(color(p.fg_danger)).child(format!("−{removed}")))
}

/// A label in its own color, made readable the way github.com does it.
pub fn label_chip(label: &Label, p: &Palette) -> Div {
    let hex = u32::from_str_radix(&label.color, 16).unwrap_or(0x00ed_eded);
    let own = rgb(hex);
    let lightness = 0.2126 * own.r + 0.7152 * own.g + 0.0722 * own.b;
    let own: Hsla = own.into();
    let (text, background, border) = if p.dark {
        let text = Hsla { l: (own.l + (0.6 - lightness).max(0.)).min(1.), ..own };
        (text, own.opacity(0.18), text.opacity(0.3))
    } else {
        let text = if lightness > 0.453 { black() } else { white() };
        let border = if lightness > 0.96 { color(p.border_default) } else { transparent_black() };
        (text, own, border)
    };
    div()
        .flex_none()
        .max_w_full()
        .px(px(7.))
        .border_1()
        .border_color(border)
        .rounded_full()
        .bg(background)
        .text_color(text)
        .text_size(px(12.))
        .line_height(px(18.))
        .font_weight(FontWeight::MEDIUM)
        .truncate()
        .child(SharedString::from(label.name.clone()))
}

/// Someone's picture and name.
pub fn person(account: u64, user: &User, cx: &App) -> Div {
    hstack(8.).child(avatar(account, &user.avatar_url, 20., cx)).child(strong(user.login.clone()))
}

/// Longer lines are cut: one line of 200,000 characters would stall drawing.
const MAX_LINE: usize = 2_000;

/// The text of a diff line, as it is drawn. Tabs are four spaces wide.
pub fn shown_text(diff: &FileDiff, row: usize) -> String {
    let line = diff.line(row);
    let mut text = line[..line.floor_char_boundary(MAX_LINE)].replace('\t', "    ");
    if line.len() > MAX_LINE {
        text.push('…');
    }
    text
}

/// Backgrounds of a diff line: for the text, and for the line number.
pub fn diff_colors(kind: RowKind, p: &Palette) -> (u32, u32) {
    match kind {
        RowKind::Added => (p.diff_blob_addition_line_bg, p.diff_blob_addition_num_bg),
        RowKind::Removed => (p.diff_blob_deletion_line_bg, p.diff_blob_deletion_num_bg),
        RowKind::Hunk => (p.diff_blob_hunk_line_bg, p.diff_blob_hunk_num_bg_rest),
        RowKind::Context | RowKind::NoNewline => (p.bg_default, p.bg_default),
    }
}

/// A square button with only an icon.
pub fn icon_button(id: impl Into<ElementId>, icon: Octicon, name: &'static str, p: &Palette) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(name)
        .size(px(28.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .cursor_pointer()
        .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
        .child(octicon(icon, p.fg_muted))
}
