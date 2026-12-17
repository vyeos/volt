//! The Background page: what NVIDIA and ASUS keep running, and switches for it.

use gpui::{prelude::*, *};

use super::page::{admin_mark, buttons, card, choice, header, note, notice, primary_when, row, rows, section, stack};
use crate::family::kit::{Kind, button, mono, one_line, segments};
use crate::hw::background::{Service, Start, Vendor};
use crate::theme;
use crate::viewer::Console;

impl Console {
    pub(crate) fn render_background(&self, cx: &mut Context<Self>) -> Div {
        let b = &self.background;
        if !b.loaded {
            return stack()
                .child(header("Background", "What NVIDIA and ASUS keep running"))
                .child(notice("refresh", "Looking at services and processes…"));
        }
        let total_mb = b.processes.iter().map(|p| p.memory_kb).sum::<u64>() / 1024;
        let about = match b.processes.iter().map(|p| p.count).sum::<usize>() {
            0 => "NVIDIA and ASUS have nothing running".to_string(),
            1 => format!("NVIDIA and ASUS have 1 process running, holding {total_mb} MB of memory"),
            n => format!("NVIDIA and ASUS have {n} processes running, holding {total_mb} MB of memory"),
        };
        let trimmable = self.trimmable().len();
        let (label, any) = match trimmable {
            0 => ("Nothing to turn off".to_string(), false),
            n => (format!("Turn off {n} you don't need"), true),
        };
        let mut body = stack().child(
            div().flex().flex_col().gap(px(12.)).child(header("Background", about)).child(
                buttons()
                    .child(
                        button("bg-trim", label, primary_when(any), any)
                            .when(any, |b| b.child(admin_mark(Kind::Primary)))
                            .when(any, |b| b.on_click(cx.listener(|this, _, _, cx| this.ask_trim_background(cx)))),
                    )
                    .child(
                        div()
                            .pl(px(4.))
                            .text_color(theme::text_muted())
                            .child("The display driver, the touchpad and the Fn keys keep running"),
                    ),
            ),
        );

        for vendor in [Vendor::Nvidia, Vendor::Asus] {
            let mut list = Vec::new();
            for service in b.services.iter().filter(|s| s.known().vendor == vendor) {
                list.push(service_row(service, cx));
            }
            if !list.is_empty() {
                body = body.child(section(format!("{} services", vendor.name())).child(rows(list)));
            }
        }
        body = body.child(note(
            "Automatic starts a service now and with Windows. Manual and Disabled stop it, and Disabled also keeps \
             other apps from starting it. Windows asks for administrator rights.",
        ));

        if !b.processes.is_empty() {
            let list = b.processes.iter().enumerate().map(|(i, p)| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(16.))
                    .h(px(34.))
                    .when(i > 0, |d| d.border_t_1().border_color(theme::border()))
                    .child(one_line(p.name.clone()).flex_1())
                    .when(p.count > 1, |d| {
                        d.child(mono(11.).text_color(theme::text_faint()).child(format!("× {}", p.count)))
                    })
                    .child(mono(12.).w(px(72.)).flex().justify_end().child(format!("{} MB", p.memory_kb / 1024)))
            });
            body = body.child(section("Processes").child(card().children(list)));
        }
        body
    }
}

fn service_row(service: &Service, cx: &mut Context<Console>) -> Div {
    let known = service.known();
    let (state, color) =
        if service.running { ("Running", theme::accent()) } else { ("Stopped", theme::text_faint()) };
    let name = div()
        .flex()
        .items_baseline()
        .gap(px(8.))
        .child(service.display.clone())
        .child(mono(11.).text_color(color).child(state));
    let about = format!("{}{}", known.about, if known.keep { ". Keep it" } else { "" });
    let choices = Start::ALL.into_iter().map(|start| {
        let on = service.start == Some(start);
        choice(SharedString::from(format!("svc-{}-{}", known.name, start.sc())), start.name(), on, true).when(!on, |d| {
            d.on_click(cx.listener(move |this, _, _, cx| this.set_service_start(known.name, start, cx)))
        })
    });
    row(name, about, segments().children(choices))
}
