//! The Tray page: what starts when you sign in, the tray icon, and which
//! controls its panel and menu show.

use gpui::{prelude::*, *};

use super::page::{choice, header, note, row, rows, section, stack};
use crate::family::kit::{segments, toggle};
use crate::hw::autostart::SignIn;
use crate::theme::{self, fs};
use crate::tray::menu::Section;
use crate::viewer::Console;

impl Console {
    pub(crate) fn render_tray(&self, cx: &mut Context<Self>) -> Div {
        let p = self.profile(cx);
        let running = self.tray_running;
        let flipped = |id: &'static str| self.flipped == Some(id);

        let starts = match p.sign_in {
            SignIn::Nothing => "Volt starts only when you open it",
            SignIn::Tray => "The tray icon, a couple of MB of memory",
            SignIn::Window => "This window",
        };
        let sign_in = row(
            "Start when you sign in",
            starts,
            segments().children(SignIn::ALL.into_iter().map(|what| {
                choice(SharedString::from(format!("start-{what:?}")), what.name(), p.sign_in == what, true)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_start(what, cx)))
            })),
        );
        let icon = row(
            "Tray icon",
            if running { "Click it for the panel, right-click it for the menu" } else { "Not running" },
            toggle("tray-running", running, flipped("tray-running")).on_click(cx.listener(move |this, _, _, cx| {
                this.flipped = Some("tray-running");
                this.set_tray_running(!running, cx);
            })),
        );

        let has_display_mode = self.laptop.display_mode.is_some();
        let controls: Vec<Div> = Section::ALL
            .into_iter()
            .map(|section| {
                let (id, shows) = (section.slug(), p.tray_shows(section));
                let about = match section {
                    Section::DisplayMode if !has_display_mode => "This laptop has no such setting",
                    _ => section.about(),
                };
                let switch = toggle(id, shows, flipped(id)).on_click(cx.listener(move |this, _, _, cx| {
                    this.flipped = Some(id);
                    this.set_tray_shows(section, !shows, cx);
                }));
                row(section.name(), about, switch)
            })
            .collect();

        stack()
            .child(header("Tray", "Quick settings beside the clock"))
            .child(section("Icon").child(rows([sign_in, icon])).when_some(p.last_error.clone(), |d, e| {
                d.child(div().px(px(2.)).text_size(fs(12.)).text_color(theme::danger()).child(e))
            }))
            .child(
                section("In the panel and the menu")
                    .child(rows(controls))
                    .child(note("Changes show the next time you open them.")),
            )
    }
}
