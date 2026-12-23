//! Small pieces that several pages draw.

use github::models::{Label, User};
use gpui_kit::{prelude::*, *};
use render::diff::{FileDiff, RowKind};
use ui::{ActiveLook, Octicon, Palette, color, octicon};

use crate::{Route, avatar, hub};

pub fn hstack(gap: f32) -> Div {
    div().flex().items_center().gap(px(gap))
}

pub fn vstack(gap: f32) -> Div {
    div().flex().flex_col().gap(px(gap))
}

/// How wide a page's content gets, as on github.com.
pub const PAGE: f32 = 1216.;

/// The room left and right of a page's content. Small windows get less of it.
pub fn gutter(window: &Window) -> Pixels {
    let width = window.viewport_size().width;
    px(if width >= px(1012.) {
        32.
    } else if width >= px(768.) {
        24.
    } else {
        16.
    })
}

/// A page's content: in the middle, with the same edges on every page.
pub fn page_column(window: &Window) -> Div {
    let side = gutter(window);
    div().w_full().max_w(px(PAGE) + side * 2.).mx_auto().px(side)
}

/// A row of a list in that column. A list puts its rows at the left, so the column needs
/// something to be in the middle of.
pub fn page_row(window: &Window, inner: impl IntoElement) -> Div {
    div().w_full().child(page_column(window).flex().flex_col().child(inner))
}

/// How wide the content of a page is in this window.
pub fn page_room(window: &Window) -> f32 {
    f32::from(window.viewport_size().width - gutter(window) * 2.).min(PAGE)
}

/// The column for what is beside a sidebar. It has less room at its sides than a page alone.
pub fn side_column(window: &Window) -> Div {
    let side = px(if window.viewport_size().width >= px(1012.) { 24. } else { 16. });
    div().w_full().max_w(px(PAGE) + px(64.)).mx_auto().px(side)
}

/// The box around a list that scrolls inside it. It ends where its content does, which is
/// `height` tall, or where its parent ends.
pub fn list_box(height: f32, p: &Palette) -> Div {
    vstack(0.)
        .flex_1()
        .min_h_0()
        .max_h(px(height + 2.))
        .rounded(px(6.))
        .border_1()
        .border_color(color(p.border_default))
        .overflow_hidden()
}

/// How tall the inside of such a box is when there is only a message in it.
pub const EMPTY_LIST: f32 = 240.;

/// The name of a page, or of a large part of one.
pub fn heading(text: impl Into<SharedString>) -> Div {
    strong(text).text_size(px(20.)).line_height(px(32.))
}

/// The name of a section, such as "About".
pub fn subheading(text: impl Into<SharedString>) -> Div {
    strong(text).text_size(px(16.)).line_height(px(24.))
}

/// Folders are blue in the light looks only, as on github.com.
pub fn folder_tint(p: &Palette) -> u32 {
    if p.dark { p.fg_muted } else { p.border_accent_muted | 0xff }
}

pub fn strong(text: impl Into<SharedString>) -> Div {
    div().flex_none().font_weight(FontWeight::SEMIBOLD).child(text.into())
}

/// Without the line breaks and gaps that people leave in descriptions.
pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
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

/// Goes to a page when clicked, or opens it in the background with Cmd.
pub fn leads_to(el: Stateful<Div>, account: u64, route: Route) -> Stateful<Div> {
    el.role(Role::Link).cursor_pointer().on_click(move |e, _, cx| {
        cx.stop_propagation();
        let (route, background) = (route.clone(), e.modifiers().platform);
        hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, background, cx));
    })
}

/// Bots and deleted users have no profile.
fn has_profile(login: &str) -> bool {
    !login.is_empty() && !login.ends_with("[bot]") && login != "ghost" && !login.contains(' ')
}

/// Someone's login, which leads to their profile.
pub fn login(account: u64, login: &str) -> AnyElement {
    let name = strong(login.to_string());
    if !has_profile(login) {
        return name.into_any_element();
    }
    let link = name.id(SharedString::from(format!("who-{login}"))).aria_label(login.to_string());
    leads_to(link, account, Route::profile(login)).hover(|s| s.underline()).into_any_element()
}

/// Who wrote a commit: their login if GitHub knows them, else the name in the commit.
pub fn author(account: u64, user: Option<&User>, name: &str) -> AnyElement {
    match user.filter(|u| !u.login.is_empty()) {
        Some(user) => login(account, &user.login),
        None => strong(name.to_string()).into_any_element(),
    }
}

/// Someone's picture, which leads to their profile.
pub fn face(account: u64, user: &User, size: f32, cx: &App) -> AnyElement {
    let picture = avatar(account, &user.avatar_url, size, cx);
    if !has_profile(&user.login) {
        return picture;
    }
    let link = div().id(SharedString::from(format!("face-{}", user.login))).flex_none();
    leads_to(link.aria_label(user.login.clone()), account, Route::profile(&user.login))
        .child(picture)
        .into_any_element()
}

/// Someone's picture and name.
pub fn person(account: u64, user: &User, cx: &App) -> Div {
    hstack(8.).child(face(account, user, 20., cx)).child(login(account, &user.login))
}

/// A colored dot and the name of a programming language.
pub fn language_dot(name: &str, hex: u32) -> Div {
    hstack(5.).flex_none().child(div().size(px(12.)).rounded_full().bg(color(hex))).child(name.to_string())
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
