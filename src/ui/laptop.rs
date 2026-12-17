//! The Laptop page: the ASUS controls G-Helper has, from the same firmware
//! interface.

use gpui::{prelude::*, *};

use super::page::{buttons, card, choice, header, note, notice, primary_when, row, rows, section, section_with, stack, stepper};
use crate::family::kit::{Kind, button, segments, tip, toggle};
use crate::hw::asus::{BATTERY_LIMITS, Curve, GpuMode, PerfMode};
use crate::hw::display_mode::{self, DisplayMode, Step};
use crate::viewer::Console;

impl Console {
    pub(crate) fn render_laptop(&self, cx: &mut Context<Self>) -> Div {
        let body = stack().child(header("Laptop", "Power, GPU mode, battery, fans and the screen"));
        if !self.has_asus() {
            return body.child(notice(
                "alert",
                "Volt can't reach the ASUS firmware. These controls need an ASUS laptop with the \
                 \"ASUS System Control Interface\" driver (from ASUS's support site or Windows Update).",
            ));
        }
        let mut body = body.child(self.render_power(cx));
        if let Some(curve) = self.laptop.curve_edit {
            body = body.child(self.render_curve(curve, cx));
        }
        if !self.laptop.limits.is_empty() {
            body = body.child(self.render_limits(cx));
        }
        let screen = self.render_screen(cx);
        body.children(screen)
    }

    /// The power profile, both GPU switches and the charge limit.
    fn render_power(&self, cx: &mut Context<Self>) -> Div {
        let l = &self.laptop;
        let mut list = vec![row(
            "Power profile",
            "Fans, CPU and GPU power together",
            segments().children(PerfMode::ALL.into_iter().map(|m| {
                choice(SharedString::from(format!("mode-{}", m.slug())), m.name(), l.perf_mode == Some(m), true)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_perf_mode(m, cx)))
            })),
        )];

        let shown = l.gpu.shown();
        let about = match (l.gpu.pending, l.gpu.mode) {
            (Some(p), _) => format!("{} after a restart", p.name()),
            (None, Some(GpuMode::Eco)) => "The NVIDIA GPU is off: longest battery life".into(),
            (None, Some(GpuMode::Standard)) => "The NVIDIA GPU wakes for games and sleeps otherwise".into(),
            (None, Some(GpuMode::Ultimate)) => "The screen runs straight from the NVIDIA GPU".into(),
            (None, None) => "This laptop has no switchable NVIDIA GPU".into(),
        };
        let switchable = l.gpu.mode.is_some();
        list.push(row(
            "GPU mode",
            about,
            segments().children(GpuMode::ALL.into_iter().filter(|m| *m != GpuMode::Ultimate || l.has_mux).map(|m| {
                choice(SharedString::from(format!("gpu-{}", m.name())), m.name(), shown == Some(m), switchable)
                    .when(switchable, |d| d.on_click(cx.listener(move |this, _, _, cx| this.pick_gpu_mode(m, cx))))
            })),
        ));

        // NVIDIA's display mode, on laptops with Advanced Optimus.
        if let Some(saved) = l.display_mode {
            let now = display_mode::current(saved, shown);
            let choices = DisplayMode::ALL.into_iter().map(|d| {
                let route = self.display_route(d);
                let enabled = d == now || route.is_ok();
                let why = match route {
                    Err(why) if d != now => Some(why),
                    Ok(Some(Step::Gpu(_))) => Some("Switches the GPU mode, after a restart"),
                    _ => None,
                };
                choice(SharedString::from(format!("dm-{}", d.short())), d.name(), d == now, enabled)
                    .when_some(why, |c, why| c.tooltip(tip(why, None)))
                    .when(enabled && d != now, |c| {
                        c.on_click(cx.listener(move |this, _, _, cx| this.pick_display_mode(d, cx)))
                    })
            });
            list.push(row("Display mode", "Which GPU drives the screen", segments().children(choices)));
        }

        list.push(row(
            "Battery charge limit",
            "Stopping short of full is kinder to a battery that's mostly plugged in",
            segments().children(BATTERY_LIMITS.into_iter().map(|p| {
                choice(SharedString::from(format!("bat-{p}")), format!("{p}%"), l.battery_limit == Some(p), true)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_battery_limit(p, cx)))
            })),
        ));
        section("Power").child(rows(list))
    }

    fn render_curve(&self, curve: Curve, cx: &mut Context<Self>) -> Div {
        let l = &self.laptop;
        let mode = self.curve_mode();
        let changed = self.curve_changed(cx);
        let custom = self.has_custom_curve(cx);
        let fans = segments().children(l.fans.iter().copied().map(|f| {
            choice(SharedString::from(format!("curve-{}", f.name())), format!("{} fan", f.name()), l.curve_fan == f, true)
                .on_click(cx.listener(move |this, _, _, cx| this.pick_curve_fan(f, cx)))
        }));
        let actions = buttons()
            .child(
                button("curve-apply", "Apply curve", primary_when(changed), changed)
                    .when(changed, |b| b.on_click(cx.listener(|this, _, _, cx| this.apply_curve(cx)))),
            )
            .child(
                button("curve-revert", "Revert", Kind::Plain, changed)
                    .when(changed, |b| b.on_click(cx.listener(|this, _, _, cx| this.reset_curve_edit(cx)))),
            )
            .child(div().flex_1())
            .child(
                button("curve-default", "Use the default", Kind::Quiet, custom)
                    .when(custom, |b| b.on_click(cx.listener(|this, _, _, cx| this.reset_curve(cx)))),
            );
        section_with(format!("Fan curve in {}", mode.name()), fans)
            .child(card().p(px(16.)).gap(px(14.)).child(self.render_fan_chart(curve, cx)).child(actions))
            .child(note(format!(
                "Drag a point to set the fan's speed at that temperature. The curve belongs to {} and comes back \
                 each time you pick it in Volt.",
                mode.name()
            )))
    }

    fn render_limits(&self, cx: &mut Context<Self>) -> Div {
        let limits = &self.profile.read(cx).limits;
        let in_effect = |device: u32| limits.iter().find(|(d, _)| *d == device).map(|(_, v)| *v);
        let custom = !limits.is_empty();
        let values: Vec<_> = self
            .laptop
            .limits
            .iter()
            .map(|lim| {
                let edit = self.limit_edit(lim.device);
                (*lim, edit, edit != in_effect(lim.device))
            })
            .collect();
        let mut list = Vec::new();
        for (lim, edit, unsaved) in values {
            let device = lim.device;
            list.push(row(
                lim.name,
                format!("From {} to {} {}", lim.min, lim.max, lim.unit),
                stepper(
                    &format!("lim-{device:x}"),
                    edit.map_or_else(|| "Default".to_string(), |v| format!("{v} {}", lim.unit)),
                    unsaved,
                    cx.listener(move |this, _, _, cx| this.step_limit(device, false, cx)),
                    cx.listener(move |this, _, _, cx| this.step_limit(device, true, cx)),
                ),
            ));
        }
        let changed = self.limits_changed(cx);
        let mine = custom || changed;
        section("Power limits")
            .child(rows(list))
            .child(
                buttons()
                    .child(
                        button("lim-apply", "Apply limits", primary_when(changed), changed)
                            .when(changed, |b| b.on_click(cx.listener(|this, _, _, cx| this.apply_limits(cx)))),
                    )
                    .child(
                        button("lim-reset", "Use defaults", Kind::Plain, mine)
                            .when(mine, |b| b.on_click(cx.listener(|this, _, _, cx| this.reset_limits(cx)))),
                    ),
            )
            .child(note("Higher limits mean more heat and fan noise. The firmware keeps a ceiling of its own."))
    }

    /// The refresh rate and overdrive, where there is a choice.
    fn render_screen(&self, cx: &mut Context<Self>) -> Option<Div> {
        let l = &self.laptop;
        let mut list = Vec::new();
        if let Some(d) = l.display.as_ref().filter(|d| d.rates.len() > 1) {
            let current = d.hz;
            list.push(row(
                "Refresh rate",
                format!("{} × {}. Lower saves battery", d.width, d.height),
                segments().children(d.rates.iter().copied().map(|hz| {
                    choice(SharedString::from(format!("hz-{hz}")), format!("{hz} Hz"), hz == current, true)
                        .on_click(cx.listener(move |this, _, _, cx| this.set_refresh_rate(hz, cx)))
                })),
            ));
        }
        if let Some(on) = l.overdrive {
            let switch = toggle("overdrive", on, self.flipped == Some("overdrive"));
            list.push(row(
                "Panel overdrive",
                "Faster pixels, with a little overshoot on some panels",
                switch.on_click(cx.listener(move |this, _, _, cx| {
                    this.flipped = Some("overdrive");
                    this.set_overdrive(!on, cx);
                })),
            ));
        }
        (!list.is_empty()).then(|| section("Screen").child(rows(list)))
    }
}
