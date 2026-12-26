//! What a repository shows while there is nothing in it.

use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Button, ButtonVariants, Octicon, Spinner, color, octicon};

use super::{Making, publish::address_choice, small_note, uses_ssh};
use crate::{
    How, Route,
    bits::{hstack, strong, vstack},
    hub,
};

pub use super::publish::choose_folder;

/// Commands to type, with a button that copies them all.
fn commands(id: &'static str, title: &'static str, lines: String, cx: &App) -> Div {
    let p = cx.palette();
    let copied = lines.clone();
    vstack(8.).child(strong(title).text_size(px(16.))).child(
        hstack(8.)
            .items_start()
            .px(px(16.))
            .py(px(12.))
            .rounded(px(6.))
            .bg(color(p.bg_muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_family(cx.look().code_font.clone())
                    .text_size(px(12.))
                    .line_height(px(20.))
                    .child(lines),
            )
            .child(
                Button::new(id)
                    .ghost()
                    .icon(Octicon::Copy)
                    .accessibility_label("Copy these commands")
                    .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))),
            ),
    )
}

/// The page of an empty repository, as on github.com, with the two ways that need no commands first.
pub fn quick_setup(account: u64, repo: &str, cx: &App) -> Div {
    let p = cx.palette();
    let url =
        if uses_ssh(cx) { format!("git@github.com:{repo}.git") } else { format!("https://github.com/{repo}.git") };
    let name = repo.split('/').next_back().unwrap_or(repo);
    let (address, for_folder) = (url.clone(), repo.to_string());
    // The real address may be another one, see `git_address`.
    let to_clone = super::git_address(repo, uses_ssh(cx));
    let clone =
        Button::new("clone-empty").primary().icon(Octicon::RepoClone).label(ui::mac!("Clone to this Mac")).on_click(
            move |_, _, cx| {
                let url = to_clone.clone();
                hub(cx).clone().update(cx, |hub, cx| {
                    hub.clone_prefill = Some(url);
                    hub.open_as(How::Tab, 0, Route::Clones, cx);
                });
            },
        );
    let push = Button::new("push-folder").icon(Octicon::RepoPush).label(ui::mac!("Push a folder of this Mac…"));
    let push = push.on_click(move |_, _, cx| choose_folder(account, Some(for_folder.clone()), cx));
    let field = hstack(8.)
        .flex_1()
        .min_w(px(200.))
        .h(px(32.))
        .px(px(12.))
        .rounded(px(6.))
        .border_1()
        .border_color(color(p.border_default))
        .font_family(cx.look().code_font.clone())
        .text_size(px(12.))
        .child(div().flex_1().min_w_0().truncate().child(url.clone()));
    let copy = Button::new("copy-address").icon(Octicon::Copy).accessibility_label("Copy the address");
    let copy = copy.on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(address.clone())));
    let setup = vstack(12.)
        .p(px(16.))
        .rounded(px(6.))
        .border_1()
        .border_color(color(p.border_accent_muted))
        .bg(color(p.bg_accent_muted))
        .child(strong("Quick setup").text_size(px(16.)))
        .child(hstack(8.).flex_wrap().child(clone).child(push))
        .child(hstack(8.).child(address_choice(cx)).child(field).child(copy))
        .child(small_note("There's nothing in this repository yet. The first push fills it.", cx));
    let new = format!(
        "echo \"# {name}\" >> README.md\ngit init\ngit add README.md\ngit commit -m \"first commit\"\ngit branch -M \
         main\ngit remote add origin {url}\ngit push -u origin main"
    );
    let old = format!("git remote add origin {url}\ngit branch -M main\ngit push -u origin main");
    vstack(24.)
        .w_full()
        .pt(px(24.))
        .child(setup)
        .child(commands("copy-new", "…or start one in the Terminal", new, cx))
        .child(commands("copy-old", "…or push a repository you have", old, cx))
}

/// Shows while GitHub still fills a fork, or a repository from a template.
pub fn being_made(making: &Making, repo: &str, cx: &App) -> Div {
    let p = cx.palette();
    let from = &making.from;
    let (title, icon) = match making.fork {
        true => (format!("Forking {from}"), Octicon::RepoForked),
        false => (format!("Making {repo} from {from}"), Octicon::RepoTemplate),
    };
    let late = making.is_late();
    let text = match late {
        true => "This takes longer than GitHub says it should. You can look there what is going on.",
        false => "This may take a moment, and minutes for a large one. The repository opens as soon as it's there.",
    };
    let url = format!("https://github.com/{repo}");
    let open = crate::outside("open-made", "Open on github.com", crate::Gap::Import, url);
    vstack(12.)
        .w_full()
        .py(px(96.))
        .items_center()
        .child(octicon(icon, p.fg_muted).size(px(32.)))
        .child(div().text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).child(title))
        .child(div().max_w(px(480.)).text_center().text_color(color(p.fg_muted)).child(text))
        .when(!late, |d| d.child(Spinner::new()))
        .when(late, |d| d.child(open))
}
