//! Everything around the pages: switching pages, Settings, confirmations, the on-screen message, and Escape.

use std::time::Duration;

use gpui::*;

use super::{Confirm, Confirmed, Console, DriverPhase, Page};
use crate::family::panel;

const OSD_FOR: Duration = Duration::from_millis(2600);

impl Console {
    pub(crate) fn show_page(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.page == page {
            return;
        }
        let left = self.page;
        self.page = page;
        self.flipped = None;
        self.page_scroll.set_offset(point(px(0.), px(0.)));
        if left == Page::Gpu {
            self.stop_gpu_polling();
        }
        self.page_opened(cx);
        cx.notify();
    }

    pub(crate) fn step_page(&mut self, by: isize, cx: &mut Context<Self>) {
        let all = Page::ALL;
        let i = all.iter().position(|p| *p == self.page).unwrap_or(0) as isize;
        let next = (i + by).rem_euclid(all.len() as isize) as usize;
        self.show_page(all[next], cx);
    }

    /// Reads what a page shows the first time it opens (and the GPU page every time).
    pub(crate) fn page_opened(&mut self, cx: &mut Context<Self>) {
        match self.page {
            Page::Gpu => self.start_gpu_polling(cx),
            Page::Graphics if self.graphics.saved.is_none() && !self.graphics.loading => self.load_graphics(cx),
            Page::Drivers if self.drivers.release.is_none() && self.drivers.phase == DriverPhase::Idle => {
                self.check_drivers(cx)
            }
            Page::Background if !self.background.loaded => self.load_background(cx),
            // Someone may have changed Startup apps, or quit the tray, since.
            Page::Tray => self.check_sign_in_task(cx),
            _ => {}
        }
    }

    /// F5: reads the open page again.
    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        match self.page {
            Page::Gpu => {
                self.stop_gpu_polling();
                self.start_gpu_polling(cx);
            }
            Page::Graphics => self.load_graphics(cx),
            Page::Laptop => self.load_laptop(cx),
            Page::Drivers => {
                if !self.driver_busy() {
                    self.check_drivers(cx);
                }
            }
            Page::Background => self.load_background(cx),
            Page::Tray => self.check_sign_in_task(cx),
        }
        self.show_osd("Read again", cx);
    }

    /// Closes the topmost thing: a question, then Settings.
    pub(crate) fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.confirm.is_some() {
            self.confirm = None;
        } else if self.settings_open {
            self.settings_open = false;
        }
        window.focus(&self.focus_handle);
        cx.notify();
    }

    /// Opens Settings at `page`, or closes it when it is there already.
    pub(crate) fn toggle_settings(&mut self, page: panel::Page, cx: &mut Context<Self>) {
        let open = self.settings_open;
        self.settings_open = self.settings.update(cx, |settings, cx| settings.toggle(page, open, cx));
        cx.notify();
    }

    pub(crate) fn close_settings(&mut self, cx: &mut Context<Self>) {
        self.settings_open = false;
        cx.notify();
    }

    pub(crate) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_open = !self.sidebar_open;
        cx.notify();
    }

    pub(crate) fn ask(&mut self, title: &str, body: &str, ok: &str, then: Confirmed, cx: &mut Context<Self>) {
        self.confirm =
            Some(Confirm { title: title.to_string().into(), body: body.to_string().into(), ok: ok.to_string().into(), then });
        cx.notify();
    }

    pub(crate) fn confirmed(&mut self, cx: &mut Context<Self>) {
        let Some(confirm) = self.confirm.take() else { return };
        match confirm.then {
            Confirmed::GpuMode(mode) => self.set_gpu_mode(mode, cx),
            // Never in the middle of a driver install.
            Confirmed::Restart if self.installing_driver() => {
                self.show_osd("A driver is installing. Restart when it's done.", cx)
            }
            Confirmed::Restart => restart(),
            Confirmed::TrimBackground => self.trim_background(cx),
            Confirmed::InstallDriver => self.install_driver(cx),
        }
        cx.notify();
    }

    /// The close button (or Alt F4, Ctrl Q): not while a driver installs.
    pub(crate) fn should_close(&mut self, cx: &mut Context<Self>) -> bool {
        let wait = match self.drivers.phase {
            DriverPhase::Downloading | DriverPhase::Unpacking => "A driver is downloading. Cancel it first.",
            DriverPhase::Installing => "A driver is installing. Close Volt when it's done.",
            _ => return true,
        };
        self.show_osd(wait, cx);
        false
    }

    /// A short message at the top of the page.
    pub(crate) fn show_osd(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.osd = Some(text.into());
        self.osd_gen += 1;
        let generation = self.osd_gen;
        self.osd_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(OSD_FOR).await;
            this.update(cx, |console, cx| {
                if console.osd_gen == generation {
                    console.osd = None;
                    cx.notify();
                }
            })
            .ok();
        }));
        cx.notify();
    }

    /// Shows the outcome of a change: a message when it worked, the error when it didn't.
    pub(crate) fn report(&mut self, result: anyhow::Result<()>, done: &str, cx: &mut Context<Self>) {
        match result {
            Ok(()) => self.show_osd(done.to_string(), cx),
            Err(e) if e.to_string() == "Cancelled" => self.show_osd("Cancelled", cx),
            Err(e) => self.show_osd(format!("{e:#}"), cx),
        }
    }
}

/// Restarts Windows now (after you agreed to, for a GPU mode change).
fn restart() {
    let _ = crate::hw::net::system_tool("shutdown").args(["/r", "/t", "0"]).spawn();
}
