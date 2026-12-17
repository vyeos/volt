//! The Drivers page: installed and newest, what to install, and progress.

use std::sync::atomic::Ordering;

use gpui::{prelude::*, *};

use super::page::{self, admin_mark, buttons, card, choice, header, notice, row, rows, section, stack};
use crate::family::kit::{Kind, button, icon, mono, segments, toggle};
use crate::hw::driver::{Channel, Options};
use crate::hw::net;
use crate::theme::{self, fs};
use crate::viewer::{Console, DriverPhase};

impl Console {
    pub(crate) fn render_drivers(&self, cx: &mut Context<Self>) -> Div {
        stack()
            .child(header("Drivers", "Straight from NVIDIA, without NVIDIA App"))
            .child(section("Your driver").child(self.render_versions()).child(self.render_driver_action(cx)))
            .child(section("What to install").child(self.render_driver_options(cx)))
    }

    /// Installed and newest, side by side.
    fn render_versions(&self) -> Div {
        let version = |name: String, version: String, detail: String| {
            div()
                .flex_1()
                .min_w_0()
                .px(px(16.))
                .py(px(12.))
                .child(div().text_size(fs(12.)).text_color(theme::text_muted()).child(name))
                .child(mono(21.).mt(px(4.)).line_height(px(28.)).child(version))
                .child(mono(11.).h(px(16.)).text_color(theme::text_faint()).child(detail))
        };
        let dash = || "—".to_string();
        let installed = self.gpu.installed.as_ref();
        let d = &self.drivers;
        let newest = match &d.release {
            Some(r) => {
                let parts: Vec<String> = r.date.iter().cloned().chain(r.bytes.map(page::bytes)).collect();
                version(format!("Newest {}", d.channel.name()), r.version.clone(), parts.join(" · "))
            }
            None if d.phase == DriverPhase::Checking => version("Newest".into(), "…".into(), "Asking NVIDIA".into()),
            None => version("Newest".into(), dash(), String::new()),
        };
        card()
            .flex_row()
            .child(version(
                "Installed".into(),
                installed.and_then(|i| i.version.clone()).unwrap_or_else(dash),
                installed.and_then(|i| i.date.clone()).unwrap_or_default(),
            ))
            .child(div().w(px(1.)).my(px(12.)).bg(theme::border()))
            .child(newest)
    }

    fn render_driver_options(&self, cx: &mut Context<Self>) -> Div {
        let busy = self.driver_busy();
        let o = self.drivers.options;
        let channel = row(
            "Driver type",
            "Game Ready has day-one game fixes; Studio is tested longer, for creative apps",
            segments().children([Channel::GameReady, Channel::Studio].into_iter().map(|c| {
                choice(SharedString::from(format!("ch-{}", c.name())), c.name(), self.drivers.channel == c, !busy)
                    .when(!busy, |d| d.on_click(cx.listener(move |this, _, _, cx| this.pick_channel(c, cx))))
            })),
        );
        let what = row(
            "Package",
            if o.driver_only {
                "The driver and what it needs. No NVIDIA App, overlay or telemetry"
            } else {
                "Everything, NVIDIA App and its background services included"
            },
            segments()
                .child(
                    choice("inst-driver", "Driver only", o.driver_only, !busy)
                        .on_click(cx.listener(|this, _, _, cx| this.set_driver_options(|o| o.driver_only = true, cx))),
                )
                .child(
                    choice("inst-full", "Full package", !o.driver_only, !busy)
                        .on_click(cx.listener(|this, _, _, cx| this.set_driver_options(|o| o.driver_only = false, cx))),
                ),
        );
        let mut list = vec![channel, what];
        if o.driver_only {
            let audio = self.driver_switch("opt-audio", o.hd_audio, |o| o.hd_audio = !o.hd_audio, cx);
            let physx = self.driver_switch("opt-physx", o.physx, |o| o.physx = !o.physx, cx);
            list.push(row("HDMI audio", "Sound over HDMI and DisplayPort", audio));
            list.push(row("PhysX", "For older games", physx));
        }
        let clean = self.driver_switch("opt-clean", o.clean, |o| o.clean = !o.clean, cx);
        list.push(row("Clean install", "Removes the old driver first and resets NVIDIA's settings", clean));
        rows(list)
    }

    fn driver_switch(
        &self,
        id: &'static str,
        on: bool,
        flip: fn(&mut Options),
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let switch = toggle(id, on, self.flipped == Some(id));
        if self.driver_busy() {
            return switch.opacity(0.4).cursor_default();
        }
        switch.on_click(cx.listener(move |this, _, _, cx| {
            this.flipped = Some(id);
            this.set_driver_options(flip, cx);
        }))
    }

    /// What can be done now, or how far it is.
    fn render_driver_action(&self, cx: &mut Context<Self>) -> Div {
        let progress = &self.drivers.progress;
        let working = |caption: String, fraction: Option<f32>| {
            card().px(px(16.)).py(px(14.)).gap(px(12.)).child(page::progress(caption, fraction))
        };
        let said = |name: &'static str, text: &SharedString, then: Stateful<Div>| {
            div().flex().flex_col().gap(px(8.)).child(notice(name, text.clone())).child(buttons().child(then))
        };
        let cancel = button("drv-cancel", "Cancel", Kind::Plain, true)
            .on_click(cx.listener(|this, _, _, cx| this.cancel_driver(cx)));

        match &self.drivers.phase {
            DriverPhase::Downloading => {
                let done = page::bytes(progress.done.load(Ordering::Relaxed));
                let caption = match progress.total.load(Ordering::Relaxed) {
                    0 => format!("Downloading, {done}"),
                    total => format!("Downloading, {done} of {}", page::bytes(total)),
                };
                working(caption, progress.fraction()).child(buttons().child(cancel))
            }
            DriverPhase::Unpacking => {
                let percent = progress.fraction().unwrap_or(0.) * 100.;
                working(format!("Unpacking, {percent:.0}%"), progress.fraction()).child(buttons().child(cancel))
            }
            DriverPhase::Installing => {
                working("Installing. This takes a few minutes, and the screen may go dark a few times.".into(), None)
            }
            DriverPhase::Checking => buttons().child(button("drv-checking", "Checking…", Kind::Plain, false)),
            DriverPhase::Done(text) => said(
                "check",
                text,
                button("drv-again", "Check again", Kind::Plain, true)
                    .on_click(cx.listener(|this, _, _, cx| this.check_drivers(cx))),
            ),
            DriverPhase::Failed(text) => said(
                "alert",
                text,
                button("drv-retry", "Try again", Kind::Plain, true).on_click(cx.listener(|this, _, _, cx| {
                    if this.drivers.release.is_some() {
                        this.drivers.phase = DriverPhase::Idle;
                        cx.notify();
                    } else {
                        this.check_drivers(cx);
                    }
                })),
            ),
            DriverPhase::Idle => {
                let Some(r) = &self.drivers.release else {
                    return buttons().child(
                        button("drv-check", "Check for drivers", Kind::Primary, true)
                            .on_click(cx.listener(|this, _, _, cx| this.check_drivers(cx))),
                    );
                };
                let (label, kind, about) = if self.driver_is_newer() {
                    (format!("Download and install {}", r.version), Kind::Primary, "A newer driver is out")
                } else {
                    (format!("Reinstall {}", r.version), Kind::Plain, "You have the newest driver")
                };
                buttons()
                    .child(
                        button("drv-install", label, kind, true)
                            .child(admin_mark(kind))
                            .on_click(cx.listener(|this, _, _, cx| this.ask_install_driver(cx))),
                    )
                    .child(div().pl(px(4.)).text_color(theme::text_muted()).child(about))
                    .when_some(r.details.clone(), |d, url| {
                        d.child(div().flex_1()).child(
                            button("release-notes", "Release notes", Kind::Quiet, true)
                                .child(icon("external", 14., theme::text_faint()))
                                .on_click(move |_, _, _| net::open_url(&url)),
                        )
                    })
            }
        }
    }
}
