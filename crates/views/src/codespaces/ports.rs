//! The ports of a running codespace, which only `gh` can reach.

use github::codespaces::Codespace;
use gpui_kit::{prelude::*, *};
use sync::codespace_ports::{Audience, Port};
use ui::{ActiveLook, Button, ButtonVariants, Disableable, DropdownMenu, PopupMenuItem, WindowExt, color};

use super::work::{close, in_terminal};
use crate::{
    Gap,
    bits::{hstack, strong, vstack},
    hub, leave, refused,
    repos::{small_note, trouble},
};

struct Ports {
    account: u64,
    one: Codespace,
    ports: Option<Vec<Port>>,
    why: Option<String>,
    busy: bool,
    /// A port that everyone is about to see, which asks first.
    public: Option<u16>,
}

pub(super) fn open(account: u64, one: Codespace, window: &mut Window, cx: &mut App) {
    let title = format!("Ports of {}", one.title());
    let view = cx.new(|cx| {
        let mut this = Ports { account, one, ports: None, why: None, busy: false, public: None };
        this.load(cx);
        this
    });
    window.open_dialog(cx, move |dialog, _, _| {
        dialog.on_ok(|_, _, _| false).title(title.clone()).w(px(640.)).child(view.clone())
    });
}

impl Ports {
    fn load(&mut self, cx: &mut Context<Self>) {
        self.busy = true;
        let answer = hub(cx).read(cx).engine.codespace_ports(self.account, &self.one.name);
        cx.spawn(async move |this, cx| {
            let answer = answer.recv().await.unwrap_or_else(|_| Err("gh gave no answer".into()));
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match answer {
                    Ok(ports) => this.ports = Some(ports),
                    Err(why) => this.why = Some(why),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn show_to(&mut self, port: u16, who: Audience, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        (self.busy, self.why, self.public) = (true, None, None);
        cx.notify();
        let answer = hub(cx).read(cx).engine.show_port_to(self.account, &self.one.name, port, who);
        cx.spawn(async move |this, cx| {
            let answer = answer.recv().await.unwrap_or_else(|_| Err("gh gave no answer".into()));
            let _ = this.update(cx, |this, cx| {
                this.why = answer.err();
                this.load(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn row(&self, port: &Port, cx: &Context<Self>) -> Div {
        let number = port.source_port;
        let id = |what: &str| SharedString::from(format!("{what}-{number}"));
        let view = cx.weak_entity();
        let now = port.visibility;
        let who = Button::new(id("port-who"))
            .label(now.words())
            .small()
            .dropdown_caret(true)
            .disabled(self.busy)
            .dropdown_menu(move |mut menu, _, _| {
                for to in [Audience::Private, Audience::Org, Audience::Public] {
                    let view = view.clone();
                    menu = menu.item(PopupMenuItem::new(to.words()).checked(to == now).on_click(move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| {
                            if to == Audience::Public && now != to {
                                this.public = Some(number);
                                return cx.notify();
                            }
                            this.show_to(number, to, cx);
                        });
                    }));
                }
                menu
            });
        let url = port.browse_url.clone();
        let copied = ClipboardItem::new_string(url.clone());
        let web = url.starts_with("https://");
        let open = Button::new(id("port-open")).label("Open").small().disabled(!web);
        let copy = Button::new(id("port-copy")).label("Copy address").small().disabled(!web);
        let name = self.one.name.clone();
        let account = self.account;
        let forward = Button::new(id("port-forward")).label(ui::mac!("Forward to this Mac")).small();
        hstack(8.)
            .flex_wrap()
            .py(px(8.))
            .border_b_1()
            .border_color(color(cx.palette().border_muted))
            .child(strong(number.to_string()).w(px(52.)))
            .child(div().flex_1().min_w_0().truncate().child(port.label.clone()))
            .child(who)
            .child(open.on_click(move |_, _, cx| leave(&url, Gap::SamePage, cx)))
            .child(copy.on_click(move |_, _, cx| cx.write_to_clipboard(copied.clone())))
            .child(forward.on_click(move |_, window, cx| {
                let what = format!("{number}:{number}");
                in_terminal(account, &["ports", "forward", &what, "-c", &name], window, cx);
            }))
    }
}

impl Render for Ports {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = vstack(12.).py(px(8.));
        let body = match &self.ports {
            None if self.why.is_none() => body.child("Asking gh which ports are open. That can take a moment."),
            None => body,
            Some(ports) if ports.is_empty() => body.child("Nothing in it listens on a port."),
            Some(ports) => body
                .child(vstack(0.).children(ports.iter().map(|port| self.row(port, cx))))
                .child(small_note("Forwarding runs in your terminal, until you close that window.", cx)),
        };
        let public = self.public.map(|port| {
            let yes = Button::new("port-public").danger().label("Show it to everyone").disabled(self.busy);
            let no = Button::new("port-not").label("Keep it as it is");
            vstack(8.)
                .child(trouble(
                    format!("Everyone who has the address could use what runs on port {port}, without signing in."),
                    cx,
                ))
                .child(
                    hstack(8.)
                        .child(no.on_click(cx.listener(|this, _, _, cx| {
                            this.public = None;
                            cx.notify();
                        })))
                        .child(yes.on_click(cx.listener(move |this, _, _, cx| {
                            this.show_to(port, Audience::Public, cx);
                        }))),
                )
        });
        let why = self.why.as_ref().map(|why| trouble(refused::sentence(why), cx));
        body.children(public).children(why).child(hstack(8.).justify_end().child(close("Close")))
    }
}
