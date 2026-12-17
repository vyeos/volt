//! Everything that draws. Each file renders one region of the window:
//!
//! ```text
//! ┌─────────┬──────────────────────── titlebar ────────────────────────┐
//! │ sidebar │  the page: gpu, graphics, laptop (fan_chart), drivers,   │
//! │ (pages) │  background, tray; the on-screen message                 │
//! │         │                                                          │
//! │         │          dock: the readings, on islands                  │
//! └─────────┴──────────────────────────────────────────────────────────┘
//! one bar (the theme's choice): the dock takes a row below the page
//! the sidebar hidden: the title bar and the page have the whole width
//! over it all: Settings, and the question before something hard to undo (dialog)
//! ```
//!
//! [`page`] holds what the pages are built from; the widgets are
//! [`crate::family::kit`]'s. Colors, shapes and fonts are in [`crate::theme`];
//! the rules behind them in docs/DESIGN.md.

mod background;
mod dialog;
mod dock;
mod drivers;
pub mod fan_chart;
mod gpu;
mod graphics;
mod laptop;
mod page;
pub mod prefs;
mod sidebar;
mod titlebar;
mod tray;

use gpui::{prelude::*, *};

use crate::family::{kit, panel};
use crate::theme;
use crate::viewer::keys::*;
use crate::viewer::{Console, Page};

impl Render for Console {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.keep_title(window);
        let this = cx.entity().downgrade();

        let searching = self.settings_open && self.settings.read(cx).typing();
        let islands = theme::islands();
        let readings = !self.profile.read(cx).hide_readings;

        kit::window_root("console", window)
            // A question, or the font search in Settings, has the keys.
            .key_context(if self.confirm.is_some() {
                "Dialog"
            } else if searching {
                "Searching"
            } else {
                "Console"
            })
            .on_action(cx.listener(|this, _: &PageGpu, _, cx| this.show_page(Page::Gpu, cx)))
            .on_action(cx.listener(|this, _: &PageGraphics, _, cx| this.show_page(Page::Graphics, cx)))
            .on_action(cx.listener(|this, _: &PageLaptop, _, cx| this.show_page(Page::Laptop, cx)))
            .on_action(cx.listener(|this, _: &PageDrivers, _, cx| this.show_page(Page::Drivers, cx)))
            .on_action(cx.listener(|this, _: &PageBackground, _, cx| this.show_page(Page::Background, cx)))
            .on_action(cx.listener(|this, _: &PageTray, _, cx| this.show_page(Page::Tray, cx)))
            .on_action(cx.listener(|this, _: &NextPage, _, cx| this.step_page(1, cx)))
            .on_action(cx.listener(|this, _: &PrevPage, _, cx| this.step_page(-1, cx)))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.refresh(cx)))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| this.toggle_sidebar(cx)))
            .on_action(cx.listener(|_, _: &ToggleMaximize, window, _| crate::platform::toggle_maximize(window)))
            .on_action(cx.listener(|this, _: &Escape, window, cx| this.escape(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleShortcuts, _, cx| this.toggle_settings(panel::Page::Shortcuts, cx)))
            .on_action(cx.listener(|this, _: &ToggleSettings, _, cx| this.toggle_settings(panel::Page::Look, cx)))
            .on_action(cx.listener(|this, _: &Quit, _, cx| {
                if this.should_close(cx) {
                    cx.quit();
                }
            }))
            // Window-wide pointer tracking: dragging a fan curve point keeps
            // working when the pointer leaves the chart.
            .child(
                canvas(
                    |_, _, _| {},
                    move |_, _, window, _| {
                        let on_move = this.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble {
                                on_move.update(cx, |console, cx| console.curve_pointer_moved(event, cx)).ok();
                            }
                        });
                        let on_up = this.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                                on_up.update(cx, |console, cx| console.curve_pointer_up(cx)).ok();
                            }
                        });
                    },
                )
                .absolute()
                .size_0(),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    // Islands float on the stage. With one bar the sidebar is the
                    // stage, and the page stands a step above it.
                    .when(islands, |d| d.bg(theme::stage()))
                    .when(self.sidebar_open, |d| d.child(self.render_sidebar(cx)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(self.render_titlebar(window, cx))
                            .child(
                                // The keys go here, not to the root: GPUI takes a press
                                // inside what has them as handled, and the title bar
                                // couldn't drag.
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .relative()
                                    .flex()
                                    .flex_col()
                                    .track_focus(&self.focus_handle)
                                    .child(self.render_page(readings && islands, cx))
                                    .when(readings && islands, |d| d.child(self.render_dock()))
                                    .when(self.working > 0, |d| d.child(kit::loading_line()))
                                    .when_some(self.osd.clone(), |d, text| d.child(kit::osd(text, self.osd_gen))),
                            )
                            .when(readings && !islands, |d| d.child(self.render_dock())),
                    ),
            )
            .when(self.settings_open, |d| d.child(self.settings.clone()))
            .when_some(self.confirm.clone(), |d, c| d.child(self.render_confirm(c, cx)))
    }
}

impl Console {
    fn keep_title(&mut self, window: &mut Window) {
        let title = SharedString::from(format!("{} · Volt", self.page.name()));
        if title != self.window_title {
            window.set_window_title(&title);
            self.window_title = title;
        }
    }

    /// `floats`: the readings stand over the page's end.
    fn render_page(&mut self, floats: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match self.page {
            Page::Gpu => self.render_gpu(cx),
            Page::Graphics => self.render_graphics(cx),
            Page::Laptop => self.render_laptop(cx),
            Page::Drivers => self.render_drivers(cx),
            Page::Background => self.render_background(cx),
            Page::Tray => self.render_tray(cx),
        };
        div()
            .id(SharedString::from(format!("page-{}", self.page.slug())))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.page_scroll)
            .child(page::frame(body, if floats { kit::dock_room() } else { 0. }))
    }
}
