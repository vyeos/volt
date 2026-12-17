//! The pages, at the left. Each shows a word of state beside its name: the
//! GPU's temperature, the power profile, a driver update.

use gpui::{prelude::*, *};

use crate::family::kit::{icon, mono, one_line, tip};
use crate::theme::{self, r};
use crate::viewer::keys::page_keys;
use crate::viewer::{Console, DriverPhase, Page};

const WIDTH: f32 = 204.;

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
                    .h(px(34.))
                    .px(px(10.))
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

        div()
            .id("sidebar")
            .flex_none()
            .w(px(WIDTH))
            .h_full()
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(3.))
            .overflow_y_scroll()
            .border_r_1()
            .border_color(theme::border())
            .children(pages)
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
