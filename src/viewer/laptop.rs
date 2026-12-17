//! The ASUS controls: power profile, GPU mode, battery limit, fan curves,
//! power limits and the panel. Each change goes to the firmware on a worker
//! thread and is saved in the [`crate::profile::Profile`] so sign-in can
//! apply it again.

use gpui::*;

use super::{Confirmed, Console, Laptop};
use crate::hw::asus::{Acpi, Fan, GpuMode, LIMITS, PerfMode};
use crate::hw::gpu_mode;
use crate::hw::display;
use crate::hw::display_mode::{self, DisplayMode, Step};

impl Console {
    /// Reads everything the Laptop page shows.
    pub(crate) fn load_laptop(&mut self, cx: &mut Context<Self>) {
        let acpi = self.acpi.clone();
        let saved_mode = self.profile.read(cx).perf_mode;
        self.run(
            move || {
                let mut l = Laptop {
                    display: display::primary(),
                    display_mode: display_mode::read(),
                    curve_fan: Fan::Cpu,
                    ..Default::default()
                };
                let Some(acpi) = acpi else { return l };
                l.perf_mode = acpi.perf_mode().or(saved_mode);
                l.gpu = gpu_mode::read(&acpi);
                l.has_mux = acpi.has_mux();
                l.battery_limit = acpi.battery_limit();
                l.overdrive = acpi.overdrive();
                l.fans = [Fan::Cpu, Fan::Gpu, Fan::Mid].into_iter().filter(|f| acpi.has_fan(*f)).collect();
                for fan in &l.fans {
                    for mode in PerfMode::ALL {
                        if let Some(c) = acpi.fan_curve(*fan, mode) {
                            l.defaults.push((*fan, mode, c));
                        }
                    }
                }
                l.limits = LIMITS.iter().filter(|lim| acpi.supported(lim.device)).collect();
                l
            },
            |this, mut l, cx| {
                let p = this.profile.read(cx);
                if l.battery_limit.is_none() {
                    l.battery_limit = p.battery_limit;
                }
                l.limit_edits = l.limits.iter().map(|lim| (lim.device, p.limit(lim.device))).collect();
                l.curve_fan = this.laptop.curve_fan;
                let gpu = std::mem::replace(&mut l.gpu, this.laptop.gpu);
                this.laptop = l;
                this.gpu_mode_is(gpu, cx);
                this.reset_curve_edit(cx);
            },
            cx,
        );
    }

    fn with_acpi<T: Send + 'static>(
        &mut self,
        work: impl FnOnce(&Acpi) -> T + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(acpi) = self.acpi.clone() else {
            self.show_osd("The ASUS System Control Interface isn't installed", cx);
            return;
        };
        self.run(move || work(&acpi), done, cx);
    }

    pub(crate) fn set_perf_mode(&mut self, mode: PerfMode, cx: &mut Context<Self>) {
        self.change_profile(|p| p.perf_mode = Some(mode), cx);
        let profile = self.profile(cx);
        self.laptop.perf_mode = Some(mode);
        self.with_acpi(
            move |acpi| crate::tasks::apply_laptop(acpi, &profile),
            move |this, failed, cx| {
                if failed.is_empty() {
                    this.show_osd(format!("{} mode", mode.name()), cx);
                } else {
                    this.show_osd(format!("Didn't take: {}", failed.join(", ")), cx);
                }
                this.reset_curve_edit(cx);
            },
            cx,
        );
    }

    /// NVIDIA's display mode: its own switch for Automatic Select and Optimus,
    /// or the GPU mode that gives it (asking first, as for any GPU mode), or
    /// why Volt can't.
    pub(crate) fn pick_display_mode(&mut self, want: DisplayMode, cx: &mut Context<Self>) {
        match self.display_route(want) {
            Ok(Some(Step::Gpu(mode))) => self.pick_gpu_mode(mode, cx),
            Ok(Some(Step::Nvidia(mode))) => self.run(
                move || crate::tasks::run_apart(&crate::tasks::Task::DisplayMode(mode)),
                move |this, result, cx| {
                    this.laptop.display_mode = display_mode::read();
                    match result {
                        Ok(()) => this.show_osd(format!("Display mode: {}", mode.name()), cx),
                        Err(e) => this.show_osd(format!("{e:#}"), cx),
                    }
                },
                cx,
            ),
            Ok(None) => {}
            Err(why) => self.show_osd(why, cx),
        }
    }

    pub(crate) fn display_route(&self, want: DisplayMode) -> Result<Option<Step>, &'static str> {
        let saved = self.laptop.display_mode.ok_or("This laptop has no NVIDIA display mode.")?;
        let step = display_mode::route(saved, self.laptop.gpu.shown(), want)?;
        if step == Some(Step::Gpu(GpuMode::Ultimate)) && !self.laptop.has_mux {
            return Err("This laptop has no MUX switch.");
        }
        Ok(step)
    }

    /// The GPU mode as just read. The GPU page's readings start or stop with the GPU.
    pub(crate) fn gpu_mode_is(&mut self, now: gpu_mode::Now, cx: &mut Context<Self>) {
        let before = std::mem::replace(&mut self.laptop.gpu, now);
        if before == now {
            return;
        }
        let off = |n: gpu_mode::Now| n.mode == Some(GpuMode::Eco);
        if off(before) != off(now) && self.page == super::Page::Gpu {
            self.stop_gpu_polling();
            self.start_gpu_polling(cx);
        }
        cx.notify();
    }

    /// Asks first: Eco closes what runs on the GPU, Ultimate needs a restart.
    pub(crate) fn pick_gpu_mode(&mut self, mode: GpuMode, cx: &mut Context<Self>) {
        let now = self.laptop.gpu;
        if now.shown() == Some(mode) {
            return;
        }
        let plan = now.plan(mode);
        if plan.steps.is_empty() {
            return self.show_osd("The laptop started in Ultimate. Restart into Standard first, then pick Eco.", cx);
        }
        let title = format!("Switch to {}?", plan.lands.name());
        match plan.lands {
            _ if plan.needs_restart => {
                let body = match plan.lands {
                    GpuMode::Ultimate => {
                        "The panel connects straight to the NVIDIA GPU: smoother games, shorter battery life. \
                         It takes effect after a restart."
                    }
                    lands if lands != mode => {
                        "The panel goes back to the integrated GPU after a restart, in Standard. \
                         You can pick Eco then."
                    }
                    _ => "The panel goes back to the integrated GPU. It takes effect after a restart.",
                };
                self.ask(&title, body, "Switch after restart", Confirmed::GpuMode(mode), cx)
            }
            GpuMode::Eco => self.ask(
                "Turn the NVIDIA GPU off?",
                "Eco saves the most battery. Close games and apps using the NVIDIA GPU first, \
                 or the firmware refuses.",
                "Turn off",
                Confirmed::GpuMode(mode),
                cx,
            ),
            _ => self.set_gpu_mode(mode, cx),
        }
    }

    pub(crate) fn set_gpu_mode(&mut self, mode: GpuMode, cx: &mut Context<Self>) {
        self.with_acpi(
            move |acpi| {
                let plan = gpu_mode::read(acpi).plan(mode);
                let ok = gpu_mode::switch(acpi, &plan);
                (plan, ok, gpu_mode::read(acpi))
            },
            move |this, (plan, ok, now), cx| {
                this.gpu_mode_is(now, cx);
                let name = plan.lands.name();
                if !ok {
                    let why = if plan.lands == GpuMode::Eco {
                        "The firmware kept the GPU on. Close apps using it and try again."
                    } else {
                        "The firmware didn't take the change."
                    };
                    this.show_osd(why, cx);
                } else if plan.needs_restart {
                    this.ask(
                        "Restart now?",
                        &format!("{name} mode starts after a restart. Save your work first."),
                        "Restart now",
                        Confirmed::Restart,
                        cx,
                    );
                } else {
                    this.show_osd(format!("{name} mode"), cx);
                }
            },
            cx,
        );
    }

    pub(crate) fn set_battery_limit(&mut self, percent: u8, cx: &mut Context<Self>) {
        self.with_acpi(
            move |acpi| acpi.set_battery_limit(percent),
            move |this, ok, cx| {
                if ok {
                    this.change_profile(|p| p.battery_limit = Some(percent), cx);
                    this.laptop.battery_limit = Some(percent);
                    this.show_osd(format!("Charging stops at {percent}%"), cx);
                } else {
                    this.show_osd("The firmware didn't take the battery limit", cx);
                }
            },
            cx,
        );
    }

    pub(crate) fn set_overdrive(&mut self, on: bool, cx: &mut Context<Self>) {
        self.with_acpi(
            move |acpi| acpi.set_overdrive(on),
            move |this, ok, cx| {
                if ok {
                    this.change_profile(|p| p.overdrive = Some(on), cx);
                    this.laptop.overdrive = Some(on);
                    this.show_osd(if on { "Panel overdrive on" } else { "Panel overdrive off" }, cx);
                } else {
                    this.show_osd("The panel didn't take the change", cx);
                }
            },
            cx,
        );
    }

    pub(crate) fn set_refresh_rate(&mut self, hz: u32, cx: &mut Context<Self>) {
        let Some(device) = self.laptop.display.as_ref().map(|d| d.device.clone()) else { return };
        self.run(
            move || display::set_rate(&device, hz).map(|_| display::primary()),
            move |this, result, cx| match result {
                Ok(d) => {
                    this.laptop.display = d;
                    this.show_osd(format!("{hz} Hz"), cx);
                }
                Err(e) => this.show_osd(format!("{e:#}"), cx),
            },
            cx,
        );
    }

    // Fan curves.

    /// The mode whose curves are shown: the current one.
    pub(crate) fn curve_mode(&self) -> PerfMode {
        self.laptop.perf_mode.unwrap_or(PerfMode::Balanced)
    }

    /// The curve on screen: yours if you made one for this mode, else the firmware's.
    pub(crate) fn reset_curve_edit(&mut self, cx: &mut Context<Self>) {
        let (fan, mode) = (self.laptop.curve_fan, self.curve_mode());
        self.laptop.curve_edit = self.profile.read(cx).curve(fan, mode).or_else(|| self.laptop.default_curve(fan, mode));
        cx.notify();
    }

    pub(crate) fn pick_curve_fan(&mut self, fan: Fan, cx: &mut Context<Self>) {
        self.laptop.curve_fan = fan;
        self.reset_curve_edit(cx);
    }

    /// Whether the curve on screen differs from what is in effect.
    pub(crate) fn curve_changed(&self, cx: &App) -> bool {
        let (fan, mode) = (self.laptop.curve_fan, self.curve_mode());
        let in_effect = self.profile.read(cx).curve(fan, mode).or_else(|| self.laptop.default_curve(fan, mode));
        self.laptop.curve_edit != in_effect
    }

    pub(crate) fn has_custom_curve(&self, cx: &App) -> bool {
        self.profile.read(cx).curve(self.laptop.curve_fan, self.curve_mode()).is_some()
    }

    /// Moves one point of the edited curve to a duty (0-100), keeping it rising.
    pub(crate) fn drag_curve_point(&mut self, point: usize, duty: u8, cx: &mut Context<Self>) {
        let Some(curve) = self.laptop.curve_edit.as_mut() else { return };
        curve.duty[point] = duty.min(100);
        for i in point + 1..8 {
            curve.duty[i] = curve.duty[i].max(curve.duty[point]);
        }
        for i in (0..point).rev() {
            curve.duty[i] = curve.duty[i].min(curve.duty[point]);
        }
        cx.notify();
    }

    pub(crate) fn apply_curve(&mut self, cx: &mut Context<Self>) {
        let Some(curve) = self.laptop.curve_edit.map(|c| c.sanitized()) else { return };
        let (fan, mode) = (self.laptop.curve_fan, self.curve_mode());
        self.with_acpi(
            move |acpi| acpi.set_fan_curve(fan, &curve),
            move |this, ok, cx| {
                if ok {
                    this.change_profile(|p| p.set_curve(fan, mode, Some(curve)), cx);
                    this.show_osd(format!("{} fan curve set for {}", fan.name(), mode.name()), cx);
                } else {
                    this.show_osd("The firmware didn't take the curve", cx);
                }
            },
            cx,
        );
    }

    /// Back to the firmware's curve: forget ours and set the mode again,
    /// which reloads the firmware's.
    pub(crate) fn reset_curve(&mut self, cx: &mut Context<Self>) {
        let (fan, mode) = (self.laptop.curve_fan, self.curve_mode());
        self.change_profile(|p| p.set_curve(fan, mode, None), cx);
        self.set_perf_mode(mode, cx);
    }

    /// The fan duty at a window y, from the chart's last painted bounds.
    fn duty_at(&self, y: Pixels) -> u8 {
        use crate::ui::fan_chart::PAD;
        let b = self.curve_bounds.get();
        let h = (f32::from(b.size.height) - 2.0 * PAD).max(1.0);
        let t = 1.0 - (f32::from(y - b.origin.y) - PAD) / h;
        (t.clamp(0.0, 1.0) * 100.0).round() as u8
    }

    /// A press on the chart grabs the nearest point across and moves it there.
    pub(crate) fn curve_pointer_down(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let b = self.curve_bounds.get();
        let w = f32::from(b.size.width).max(1.0);
        let x = f32::from(position.x - b.origin.x);
        let i = ((x / w * 8.0).floor() as isize).clamp(0, 7) as usize;
        self.curve_drag = Some(i);
        let duty = self.duty_at(position.y);
        self.drag_curve_point(i, duty, cx);
    }

    pub(crate) fn curve_pointer_moved(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(i) = self.curve_drag else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            self.curve_drag = None;
            cx.notify();
            return;
        }
        let duty = self.duty_at(event.position.y);
        self.drag_curve_point(i, duty, cx);
    }

    pub(crate) fn curve_pointer_up(&mut self, cx: &mut Context<Self>) {
        if self.curve_drag.take().is_some() {
            cx.notify();
        }
    }

    // Power limits.

    /// The limit as edited; None is the firmware's own.
    pub(crate) fn limit_edit(&self, device: u32) -> Option<u32> {
        self.laptop.limit_edits.iter().find(|(d, _)| *d == device).and_then(|(_, v)| *v)
    }

    /// One step up or down. The firmware won't say what its own limit is, so
    /// the first step starts from the usual value.
    pub(crate) fn step_limit(&mut self, device: u32, up: bool, cx: &mut Context<Self>) {
        let Some(lim) = LIMITS.iter().find(|l| l.device == device) else { return };
        if let Some((_, edit)) = self.laptop.limit_edits.iter_mut().find(|(d, _)| *d == device) {
            *edit = Some(match *edit {
                None => lim.default,
                Some(v) if up => (v + lim.step).min(lim.max),
                Some(v) => v.saturating_sub(lim.step).max(lim.min),
            });
        }
        cx.notify();
    }

    /// The limits you changed. The others stay as they are: applying one
    /// mustn't put Volt's guesses over the firmware's own for the rest.
    fn changed_limits(&self, cx: &App) -> Vec<(u32, u32)> {
        let p = self.profile.read(cx);
        let edits = self.laptop.limit_edits.iter();
        edits.filter_map(|(d, v)| v.filter(|v| p.limit(*d) != Some(*v)).map(|v| (*d, v))).collect()
    }

    pub(crate) fn limits_changed(&self, cx: &App) -> bool {
        !self.changed_limits(cx).is_empty()
    }

    pub(crate) fn apply_limits(&mut self, cx: &mut Context<Self>) {
        let edits = self.changed_limits(cx);
        self.with_acpi(
            move |acpi| edits.into_iter().partition::<Vec<_>, _>(|(d, v)| acpi.set(*d, *v)),
            move |this, (took, refused), cx| {
                this.change_profile(
                    |p| {
                        for (d, v) in took {
                            p.set_limit(d, Some(v));
                        }
                    },
                    cx,
                );
                let names: Vec<&str> =
                    LIMITS.iter().filter(|l| refused.iter().any(|(d, _)| *d == l.device)).map(|l| l.name).collect();
                if names.is_empty() {
                    this.show_osd("Power limits set", cx);
                } else {
                    this.show_osd(format!("Didn't take: {}", names.join(", ")), cx);
                }
            },
            cx,
        );
    }

    /// Forgets your limits and sets the mode again, which restores the firmware's.
    pub(crate) fn reset_limits(&mut self, cx: &mut Context<Self>) {
        self.change_profile(|p| p.limits.clear(), cx);
        self.laptop.limit_edits = self.laptop.limits.iter().map(|l| (l.device, None)).collect();
        let mode = self.curve_mode();
        self.set_perf_mode(mode, cx);
    }

    pub(crate) fn has_asus(&self) -> bool {
        self.acpi.is_some()
    }
}
