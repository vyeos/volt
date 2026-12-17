//! The Graphics page: the driver's global 3D settings, saved together.

use gpui::{prelude::*, *};

use super::page::{admin_mark, buttons, choice, header, note, notice, primary_when, row, rows, section_with, stack};
use crate::family::kit::{Kind, button, segments};
use crate::hw::nvapi::SETTINGS;
use crate::theme;
use crate::viewer::Console;

impl Console {
    pub(crate) fn render_graphics(&self, cx: &mut Context<Self>) -> Div {
        let body = stack().child(header("Graphics", "The NVIDIA driver's 3D settings, for every game"));
        if let Some(err) = &self.graphics.error {
            return body.child(notice("alert", err.clone()));
        }
        let Some(saved) = &self.graphics.saved else {
            return body.child(notice("refresh", "Reading the driver's settings…"));
        };

        let list: Vec<Div> = SETTINGS
            .iter()
            .enumerate()
            .map(|(i, setting)| {
                let pick = self.graphics.picks.get(i).copied().flatten();
                let saved = saved.get(i).copied().flatten();
                let mut control = segments();
                for (c, (text, _)) in setting.choices.iter().enumerate() {
                    let on = pick == Some(c);
                    control = control.child(
                        choice(SharedString::from(format!("gfx-{i}-{c}")), *text, on, true)
                            // Picked but not saved yet.
                            .when(on && saved != Some(c), |d| d.text_color(theme::accent()))
                            .on_click(cx.listener(move |this, _, _, cx| this.pick_graphics(i, c, cx))),
                    );
                }
                if pick.is_none() {
                    // A value set elsewhere that Volt has no name for.
                    let id = SharedString::from(format!("gfx-{i}-custom"));
                    control = control.child(choice(id, "Custom", true, true).cursor_default());
                }
                row(setting.name, setting.about, control)
            })
            .collect();

        let changes = self.graphics_changes().len();
        let save = match changes {
            0 => "Save".to_string(),
            1 => "Save 1 change".to_string(),
            n => format!("Save {n} changes"),
        };
        body.child(
            section_with(
                "Global settings",
                button("gfx-defaults", "Driver defaults", Kind::Quiet, true)
                    .on_click(cx.listener(|this, _, _, cx| this.default_graphics(cx))),
            )
            .child(rows(list))
            .child(
                buttons()
                    .child(
                        button("gfx-save", save, primary_when(changes > 0), changes > 0)
                            .child(admin_mark(primary_when(changes > 0)))
                            .when(changes > 0, |b| b.on_click(cx.listener(|this, _, _, cx| this.save_graphics(cx)))),
                    )
                    .child(
                        button("gfx-revert", "Revert", Kind::Plain, changes > 0)
                            .when(changes > 0, |b| b.on_click(cx.listener(|this, _, _, cx| this.revert_graphics(cx)))),
                    ),
            )
            .child(note("A game's own profile in NVIDIA Control Panel still wins over these.")),
        )
    }
}
