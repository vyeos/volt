//! The title bar: the sidebar's toggle (and the page's name while the sidebar
//! is hidden) at the left; the update button when there is one, Read again,
//! Shortcuts and Settings at the right.

use gpui::{prelude::*, *};

use crate::family::kit::{self, cluster, icon_button, tip};
use crate::family::panel::{Page, update_button};
use crate::viewer::Console;
use crate::viewer::keys::{Quit, SETTINGS_KEYS, SIDEBAR_KEYS};

impl Console {
    pub(crate) fn render_titlebar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let left = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .min_w_0()
            .child(
                cluster().child(
                    icon_button("tb-sidebar", "sidebar", self.sidebar_open, true)
                        .tooltip(tip("Sidebar", Some(SIDEBAR_KEYS)))
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx))),
                ),
            )
            .when(!self.sidebar_open, |d| d.child(kit::one_line(self.page.name()).font_weight(FontWeight::MEDIUM)));

        let page = self.settings_open.then(|| self.settings.read(cx).page());
        let actions = cluster()
            .child(
                icon_button("tb-refresh", "refresh", false, true)
                    .tooltip(tip("Read again", Some("F5")))
                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
            )
            .child(
                icon_button("tb-shortcuts", "keyboard", page == Some(Page::Shortcuts), true)
                    .tooltip(tip("Shortcuts", Some("?")))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_settings(Page::Shortcuts, cx))),
            )
            .child(
                icon_button("tb-settings", "settings", page.is_some_and(|p| p != Page::Shortcuts), true)
                    .tooltip(tip("Settings", Some(SETTINGS_KEYS)))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_settings(Page::Look, cx))),
            );
        // An update restarts Volt, which would cut a driver install short.
        let update = if self.installing_driver() { None } else { update_button(&self.settings, cx) };
        let right = div().flex().items_center().gap(px(8.)).children(update).child(actions);

        kit::titlebar(window, left, right, |window, cx| window.dispatch_action(Box::new(Quit), cx))
    }
}
