//! The question before something hard to undo: a GPU mode, a restart, a
//! driver install, turning services off.

use gpui::{prelude::*, *};

use crate::family::kit::{self, Kind, button, hint};
use crate::theme;
use crate::viewer::{Confirm, Console};

impl Console {
    fn cancel_confirm(&mut self, cx: &mut Context<Self>) {
        self.confirm = None;
        cx.notify();
    }

    pub(crate) fn render_confirm(&self, confirm: Confirm, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let card = kit::dialog("confirm", 430.)
            .child(kit::dialog_title(confirm.title))
            .child(div().line_height(px(20.)).text_color(theme::text_muted()).child(confirm.body))
            .child(
                div()
                    .mt(px(8.))
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        button("confirm-cancel", "Cancel", Kind::Plain, true)
                            .child(hint("Esc", Kind::Plain))
                            .on_click(cx.listener(|this, _, _, cx| this.cancel_confirm(cx))),
                    )
                    .child(
                        button("confirm-ok", confirm.ok, Kind::Primary, true)
                            .on_click(cx.listener(|this, _, _, cx| this.confirmed(cx))),
                    ),
            );
        kit::dialog_layer("confirm-layer", card).on_click(cx.listener(|this, _, _, cx| this.cancel_confirm(cx)))
    }
}
