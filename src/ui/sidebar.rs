//! The pages, in a column of the window's whole height at the left, as in Hull's
//! Settings: the button that hides it, the pages, and Volt's mark at the foot. It
//! follows the theme: a panel floating on the page's background with islands,
//! flush with the window's edges with one bar. Each page shows a word of state
//! beside its name: the GPU's temperature, the power profile, a driver update.

use gpui::{prelude::*, *};

use crate::assets::LOGO;
use crate::family::kit::{TITLEBAR_H, icon, mono, one_line, tip};
use crate::theme::{self, fs, r};
use crate::viewer::keys::page_keys;
use crate::viewer::{Console, DriverPhase, Page};

const WIDTH: f32 = 196.;
/// Around the floating panel.
const GAP: f32 = 8.;

impl Console {
    pub(crate) fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let pages: Vec<_> = Page::ALL
            .into_iter()
            .enumerate()
            .map(|(i, page)| {
                let on = page == self.page;
                div()
                    .id(("page", i))
                    .flex_none()
                    .h(px(36.))
                    .px(px(11.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .rounded(r(9.))
                    .cursor_pointer()
                    .map(|d| {
                        if on {
                            d.bg(theme::active()).font_weight(FontWeight::SEMIBOLD)
                        } else {
                            d.text_color(theme::text_muted())
                                .hover(|s| s.bg(theme::hover()).text_color(theme::text()))
                                .active(|s| s.bg(theme::active()))
                        }
                    })
                    .tooltip(tip(page.name(), Some(&page_keys(i))))
                    .on_click(cx.listener(move |this, _, _, cx| this.show_page(page, cx)))
                    .child(icon(page.icon(), 16., if on { theme::accent() } else { theme::text_muted() }))
                    .child(one_line(page.name()).flex_1())
                    .when_some(self.page_hint(page), |d, (text, news)| {
                        d.child(
                            mono(11.)
                                .flex_none()
                                .font_weight(FontWeight::NORMAL)
                                .text_color(if news { theme::accent() } else { theme::text_faint() })
                                .child(text),
                        )
                    })
            })
            .collect();

        let islands = theme::islands();
        // Beside the title bar, and moves the window like it.
        let top = div()
            .flex_none()
            .h(px(TITLEBAR_H))
            .pl(px(if islands { 11. } else { 13. }))
            .flex()
            .items_center()
            .window_control_area(WindowControlArea::Drag)
            .child(div().occlude().child(self.sidebar_toggle(cx)));
        let list = div()
            .id("sidebar")
            .flex_1()
            .min_h_0()
            .px(px(if islands { 8. } else { 10. }))
            .pt(px(4.))
            .flex()
            .flex_col()
            .gap(px(3.))
            .overflow_y_scroll()
            .children(pages);
        let foot = div()
            .flex_none()
            .px(px(20.))
            .py(px(14.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(img(LOGO).flex_none().size(px(20.)))
            .child(
                one_line(concat!("Volt ", env!("CARGO_PKG_VERSION"))).text_size(fs(12.)).text_color(theme::text_muted()),
            );

        div()
            .flex_none()
            .w(px(WIDTH))
            .flex()
            .flex_col()
            .map(|d| {
                if islands {
                    d.my(px(GAP))
                        .ml(px(GAP))
                        .rounded(r(14.))
                        .bg(theme::elevated())
                        .border_1()
                        .border_color(theme::border())
                } else {
                    d.h_full().bg(theme::stage())
                }
            })
            .child(top)
            .child(list)
            .child(foot)
    }

    /// A word beside a page's name, and whether it's news.
    fn page_hint(&self, page: Page) -> Option<(String, bool)> {
        match page {
            Page::Gpu => self.gpu_temp().map(|t| (format!("{t}°C"), false)),
            Page::Laptop => self.laptop.perf_mode.map(|m| (m.name().to_string(), false)),
            Page::Drivers => match &self.drivers.phase {
                DriverPhase::Downloading | DriverPhase::Unpacking | DriverPhase::Installing => Some(("…".into(), true)),
                _ if self.driver_is_newer() => Some(("New".into(), true)),
                _ => None,
            },
            _ => None,
        }
    }
}
