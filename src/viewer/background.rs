//! The Background page: NVIDIA's and ASUS's services and processes, and
//! turning off the ones you don't need (as administrator, one prompt).

use gpui::*;

use super::{Confirmed, Console};
use crate::hw::background::{self, Start};
use crate::tasks::{self, Task};

impl Console {
    pub(crate) fn load_background(&mut self, cx: &mut Context<Self>) {
        self.background.loading = true;
        self.run(
            || (background::services(), background::processes()),
            |this, (services, processes), cx| {
                this.background.services = services;
                this.background.processes = processes;
                this.background.loaded = true;
                this.background.loading = false;
                cx.notify();
            },
            cx,
        );
    }

    pub(crate) fn set_service_start(&mut self, name: &'static str, start: Start, cx: &mut Context<Self>) {
        self.change_services(vec![(name.to_string(), start)], &format!("{name}: {}", start.name()), cx);
    }

    /// The services Volt would turn off: installed, not needed, and not already disabled.
    pub(crate) fn trimmable(&self) -> Vec<String> {
        self.background
            .services
            .iter()
            .filter(|s| !s.known().keep && s.start != Some(Start::Disabled))
            .map(|s| s.known().name.to_string())
            .collect()
    }

    pub(crate) fn ask_trim_background(&mut self, cx: &mut Context<Self>) {
        let names = self.trimmable();
        if names.is_empty() {
            return;
        }
        let body = format!(
            "Stops and disables {} service{}: {}. NVIDIA App's overlay and recording, and Armoury Crate, \
             stop working until you set them back to Automatic here.",
            names.len(),
            if names.len() == 1 { "" } else { "s" },
            names.join(", ")
        );
        self.ask("Turn off background services?", &body, "Turn off", Confirmed::TrimBackground, cx);
    }

    pub(crate) fn trim_background(&mut self, cx: &mut Context<Self>) {
        let list = self.trimmable().into_iter().map(|n| (n, Start::Disabled)).collect();
        self.change_services(list, "Background services turned off", cx);
    }

    fn change_services(&mut self, list: Vec<(String, Start)>, done: &str, cx: &mut Context<Self>) {
        let done = done.to_string();
        self.run(
            move || tasks::run(&Task::Services(list)),
            move |this, result, cx| {
                this.report(result, &done, cx);
                this.load_background(cx);
            },
            cx,
        );
    }
}
