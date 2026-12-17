//! The GPU page: live readings and tuning.

use gpui::{prelude::*, *};

use super::page::{admin_mark, buttons, header, note, notice, primary_when, row, rows, section, stack, stat, stepper};
use crate::family::kit::{Kind, button};
use crate::viewer::Console;

impl Console {
    pub(crate) fn render_gpu(&self, cx: &mut Context<Self>) -> Div {
        let installed = self.gpu.installed.as_ref();
        let name =
            self.gpu.name.clone().or_else(|| installed.map(|i| i.name.clone())).unwrap_or_else(|| "NVIDIA GPU".into());
        let about = match installed.and_then(|i| i.version.as_ref()) {
            Some(v) => format!("Driver {v}"),
            None => "No driver".into(),
        };
        let mut body = stack().child(header(name, about));

        if installed.is_none() {
            return body.child(notice("alert", "No NVIDIA GPU or driver found."));
        }
        if let Some(err) = &self.gpu.error {
            body = body.child(notice("alert", err.clone()));
        }
        if let Some(t) = &self.gpu.telemetry {
            let dash = || "—".to_string();
            let num = |v: Option<u32>| v.map_or_else(dash, |v| v.to_string());
            let of = |max: Option<u32>| max.map(|m| format!("of {m} MHz"));
            let gb = |mb: u64| mb as f32 / 1024.;
            let tiles = div()
                .flex()
                .flex_wrap()
                .gap(px(10.))
                .child(stat("Core clock", num(t.core_mhz), "MHz", of(t.max_core_mhz)))
                .child(stat("Memory clock", num(t.mem_mhz), "MHz", of(t.max_mem_mhz)))
                .child(stat("Temperature", num(t.temp_c), "°C", None))
                .child(stat(
                    "Power",
                    t.power_w.map_or_else(dash, |w| format!("{w:.1}")),
                    "W",
                    t.power_limit_w.map(|l| format!("limit {l:.0} W")),
                ))
                .child(stat("Load", num(t.load_pct), "%", t.pstate.map(|p| format!("state P{p}"))))
                .child(stat(
                    "Video memory",
                    t.vram_used_mb.map_or_else(dash, |m| format!("{:.1}", gb(m))),
                    "GB",
                    t.vram_total_mb.map(|m| format!("of {:.1} GB", gb(m))),
                ))
                .when_some(t.fan_pct, |d, f| d.child(stat("Fan", f.to_string(), "%", None)))
                .child(stat("Held back by", t.limiter.unwrap_or("—"), "", None));
            body = body.child(section("Now").child(tiles).child(note(
                "Read every second while this page is open. That keeps a laptop's NVIDIA GPU awake; it can sleep \
                 again when you leave the page.",
            )));
        }
        if self.gpu.error.is_none() && self.gpu.tuning.is_some() {
            body = body.child(self.render_tuning(cx));
        }
        body
    }

    fn render_tuning(&self, cx: &mut Context<Self>) -> Div {
        let tuning = self.gpu.tuning.clone().unwrap_or_default();
        let changed = self.tuning_changed();
        let signed = |v: i32| if v > 0 { format!("+{v} MHz") } else { format!("{v} MHz") };
        let range = |r: Option<(i32, i32)>| r.map(|(lo, hi)| format!("From {lo} to +{hi} MHz")).unwrap_or_default();

        let mut list = Vec::new();
        if tuning.core_offset.is_some() {
            list.push(row(
                "Core clock offset",
                range(tuning.core_range),
                stepper(
                    "core",
                    signed(self.gpu.core),
                    tuning.core_offset != Some(self.gpu.core),
                    cx.listener(|this, _, _, cx| this.step_core(false, cx)),
                    cx.listener(|this, _, _, cx| this.step_core(true, cx)),
                ),
            ));
        }
        if tuning.mem_offset.is_some() {
            list.push(row(
                "Memory clock offset",
                range(tuning.mem_range),
                stepper(
                    "mem",
                    signed(self.gpu.mem),
                    tuning.mem_offset != Some(self.gpu.mem),
                    cx.listener(|this, _, _, cx| this.step_mem(false, cx)),
                    cx.listener(|this, _, _, cx| this.step_mem(true, cx)),
                ),
            ));
        }
        if let Some((min, def, max, cur)) = tuning.power {
            let v = self.gpu.power.unwrap_or(cur);
            list.push(row(
                "Power limit",
                format!("From {min} to {max} W; it comes with {def} W"),
                stepper(
                    "power",
                    format!("{v} W"),
                    v != cur,
                    cx.listener(|this, _, _, cx| this.step_power(false, cx)),
                    cx.listener(|this, _, _, cx| this.step_power(true, cx)),
                ),
            ));
        }
        if list.is_empty() {
            return section("Tuning").child(notice("alert", "This GPU doesn't let its clocks or power limit be changed."));
        }
        let kept = if self.profile.read(cx).apply_at_sign_in {
            "Offsets last until a restart. Volt sets them again when you sign in."
        } else {
            "Offsets last until a restart. To keep them, turn on \"Apply my settings when I sign in\" in Settings."
        };

        section("Tuning")
            .child(rows(list))
            .child(
                buttons()
                    .child(
                        button("tuning-apply", "Apply", primary_when(changed), changed)
                            .child(admin_mark(primary_when(changed)))
                            .when(changed, |b| b.on_click(cx.listener(|this, _, _, cx| this.apply_tuning(cx)))),
                    )
                    .child(
                        button("tuning-reset", "Reset", Kind::Plain, true)
                            .child(admin_mark(Kind::Plain))
                            .on_click(cx.listener(|this, _, _, cx| this.reset_tuning(cx))),
                    ),
            )
            .child(note(kept))
    }
}
