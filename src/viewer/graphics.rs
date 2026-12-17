//! The Graphics page: the driver's global 3D settings. Picks are collected
//! and saved together, so saving asks for administrator rights once.

use gpui::*;

use super::Console;
use crate::hw::nvapi::{self, SETTINGS};

impl Console {
    pub(crate) fn load_graphics(&mut self, cx: &mut Context<Self>) {
        self.graphics.loading = true;
        self.run(
            nvapi::read_all,
            |this, result, cx| {
                this.graphics.loading = false;
                match result {
                    Ok(values) => {
                        let saved: Vec<Option<usize>> =
                            SETTINGS.iter().zip(values).map(|(s, v)| s.choice_of(v)).collect();
                        this.graphics.picks = saved.clone();
                        this.graphics.saved = Some(saved);
                        this.graphics.error = None;
                    }
                    Err(e) => this.graphics.error = Some(format!("{e:#}")),
                }
                cx.notify();
            },
            cx,
        );
    }

    pub(crate) fn pick_graphics(&mut self, setting: usize, choice: usize, cx: &mut Context<Self>) {
        if let Some(p) = self.graphics.picks.get_mut(setting) {
            *p = Some(choice);
            cx.notify();
        }
    }

    /// (setting, choice) for every pick that differs from the driver.
    pub(crate) fn graphics_changes(&self) -> Vec<(usize, usize)> {
        let Some(saved) = &self.graphics.saved else { return Vec::new() };
        self.graphics
            .picks
            .iter()
            .zip(saved)
            .enumerate()
            .filter_map(|(i, (pick, saved))| (pick != saved).then_some((i, (*pick)?)))
            .collect()
    }

    pub(crate) fn revert_graphics(&mut self, cx: &mut Context<Self>) {
        if let Some(saved) = &self.graphics.saved {
            self.graphics.picks = saved.clone();
            cx.notify();
        }
    }

    /// Every setting on the page back to the driver's default.
    pub(crate) fn default_graphics(&mut self, cx: &mut Context<Self>) {
        self.graphics.picks = SETTINGS.iter().map(|s| s.choice_of(None)).collect();
        cx.notify();
    }

    pub(crate) fn save_graphics(&mut self, cx: &mut Context<Self>) {
        let changes = nvapi::changes(&self.graphics_changes());
        if changes.is_empty() {
            return;
        }
        self.run(
            move || crate::tasks::save_graphics(changes),
            |this, result, cx| {
                let ok = result.is_ok();
                this.report(result, "Graphics settings saved", cx);
                if ok {
                    this.load_graphics(cx);
                }
            },
            cx,
        );
    }
}
