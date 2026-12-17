//! The Tray page's changes: what starts at sign-in, starting or closing the
//! tray now, and which controls its panel and menu show.

use std::time::Duration;

use gpui::*;

use super::Console;
use crate::hw::autostart::SignIn;
use crate::tray::menu::Section;

impl Console {
    /// Sets what starts at sign-in. Picking the tray starts it now too.
    pub(crate) fn set_start(&mut self, what: SignIn, cx: &mut Context<Self>) {
        self.profile.update(cx, |_, cx| crate::ui::prefs::set_start(what, cx));
        if what == SignIn::Tray && !self.tray_running {
            self.set_tray_running(true, cx);
        }
    }

    /// Starts the tray, or asks it to quit.
    pub(crate) fn set_tray_running(&mut self, on: bool, cx: &mut Context<Self>) {
        self.run(
            move || {
                let result = if on {
                    crate::tray::start().map_err(|e| format!("{e:#}"))
                } else {
                    crate::tray::close_running();
                    Ok(())
                };
                // Give it a moment to put up, or take down, its window.
                for _ in 0..10 {
                    std::thread::sleep(Duration::from_millis(100));
                    if crate::tray::is_running() == on {
                        break;
                    }
                }
                (result, crate::tray::is_running())
            },
            |this, (result, running), cx| {
                this.tray_running = running;
                if let Err(e) = result {
                    this.show_osd(e, cx);
                }
            },
            cx,
        );
    }

    pub(crate) fn set_tray_shows(&mut self, section: Section, show: bool, cx: &mut Context<Self>) {
        self.change_profile(|p| p.set_tray_shows(section, show), cx);
    }
}
