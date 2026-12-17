//! The readings along the bottom, read every two seconds. Islands over the page:
//! temperatures and fans, then the power profile and the battery. One bar: the
//! power profile first, and the battery at the far end. Settings can hide them.

use gpui::{prelude::*, *};

use crate::family::kit::{self, icon, mono, tip};
use crate::theme::{self, fs};
use crate::viewer::Console;

impl Console {
    pub(crate) fn render_dock(&self) -> Div {
        let r = &self.readings;
        let item = |id: &'static str, name: &'static str, value: String, about: SharedString| {
            div()
                .id(id)
                .h(px(30.))
                .px(px(9.))
                .flex()
                .items_center()
                .gap(px(7.))
                .tooltip(tip(about, None))
                .child(icon(name, 15., theme::text_muted()))
                .child(mono(12.).child(value))
        };
        let none = || "—".to_string();
        let temp = |t: Option<u32>| t.map_or_else(none, |t| format!("{t}°C"));

        let mut now = kit::group();
        if self.has_asus() {
            now = now.child(item("dock-cpu", "chip", temp(r.cpu_temp), "CPU temperature".into()));
            if let Some(t) = self.gpu_temp() {
                now = now.child(item("dock-gpu", "gpu", temp(Some(t)), "GPU temperature".into()));
            }
            if !r.fans.is_empty() {
                let names: Vec<&str> = r.fans.iter().map(|(fan, _)| fan.name()).collect();
                let speeds: Vec<String> = r.fans.iter().map(|(_, v)| v.map_or_else(none, |v| v.to_string())).collect();
                now = now.child(kit::divider()).child(item(
                    "dock-fans",
                    "fan",
                    format!("{} rpm", speeds.join(" · ")),
                    format!("Fan speeds: {}", names.join(", ")).into(),
                ));
            }
        } else {
            now = now.child(
                div().px(px(9.)).text_size(fs(12.5)).text_color(theme::text_muted()).child("No ASUS controls on this PC"),
            );
        }

        let p = &r.power;
        let battery = p.battery_pct.map_or_else(none, |pct| format!("{pct}%"));
        let (glyph, about) = match (p.charging, p.plugged_in) {
            _ if p.battery_pct.is_none() => ("plug", "No battery"),
            (true, _) => ("plug", "Battery, charging"),
            (false, true) => ("plug", "Battery, plugged in"),
            (false, false) => ("battery", "Battery"),
        };
        let battery = item("dock-battery", glyph, battery, about.into());
        let mode = self.laptop.perf_mode.or(r.perf_mode);
        let mode = mode.map(|m| item("dock-mode", m.icon(), m.name().to_string(), "Power profile".into()));

        let groups = if theme::islands() {
            let state = kit::group().when_some(mode, |d, mode| d.child(mode).child(kit::divider())).child(battery);
            vec![now.into_any_element(), state.into_any_element()]
        } else {
            let mode = mode.map(|mode| kit::group().child(mode).into_any_element());
            mode.into_iter().chain([now.into_any_element(), kit::group().child(battery).into_any_element()]).collect()
        };
        kit::dock(groups, false)
    }
}
