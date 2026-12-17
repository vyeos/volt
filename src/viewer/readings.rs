//! The readings along the bottom: CPU and GPU temperature and fan speeds from the
//! ASUS firmware (some models don't report the GPU's), battery from Windows.
//! Read every two seconds while the window is open; none of it wakes the
//! NVIDIA GPU.

use std::time::Duration;

use gpui::*;

use std::sync::atomic::Ordering;

use super::{Console, Readings};
use crate::hw::asus::{Fan, dev};
use crate::hw::{gpu_mode, power};
use crate::profile::{Profile, SAVES_IN_FLIGHT};

const EVERY: Duration = Duration::from_secs(2);

impl Console {
    /// The GPU temperature: from the ASUS firmware where it reports one, else
    /// from NVML while the GPU page polls it. None rather than wake the GPU.
    pub(crate) fn gpu_temp(&self) -> Option<u32> {
        let polled = || self.gpu.poll.as_ref().and(self.gpu.telemetry.as_ref()).and_then(|t| t.temp_c);
        self.readings.gpu_temp.or_else(polled)
    }

    /// Takes in settings another process wrote (the tray), and shows what
    /// the firmware can't be asked: the power profile and charge limit on some
    /// models.
    fn settings_changed_elsewhere(&mut self, disk: Profile, cx: &mut Context<Self>) {
        let before = self.profile.read(cx).clone();
        let merged = before.merged_from_disk(disk);
        if merged == before {
            return;
        }
        self.profile.update(cx, |p, cx| {
            *p = merged.clone();
            cx.notify();
        });
        if merged.perf_mode != before.perf_mode && merged.perf_mode.is_some() {
            self.laptop.perf_mode = merged.perf_mode;
            self.reset_curve_edit(cx);
        }
        if merged.battery_limit != before.battery_limit && merged.battery_limit.is_some() {
            self.laptop.battery_limit = merged.battery_limit;
        }
        if merged.overdrive != before.overdrive && merged.overdrive.is_some() {
            self.laptop.overdrive = merged.overdrive;
        }
        cx.notify();
    }

    pub(crate) fn start_readings(&mut self, cx: &mut Context<Self>) {
        let acpi = self.acpi.clone();
        self._readings_task = Some(cx.spawn(async move |this, cx| {
            // When the settings file last changed, as far as this window knows.
            let mut seen = Profile::modified();
            loop {
                let acpi = acpi.clone();
                let (readings, disk, now_seen) = cx
                    .background_executor()
                    .spawn(async move {
                        // The tray (another process) may have changed the settings.
                        // Not while this window's own save is still being written.
                        let (disk, now_seen) = match Profile::modified() {
                            m if m != seen && SAVES_IN_FLIGHT.load(Ordering::SeqCst) == 0 => (Profile::from_disk(), m),
                            _ => (None, seen),
                        };
                        let mut r = Readings { power: power::status(), ..Default::default() };
                        if let Some(acpi) = acpi {
                            r.cpu_temp = acpi.temp(dev::TEMP_CPU);
                            r.gpu_temp = acpi.temp(dev::TEMP_GPU);
                            r.perf_mode = acpi.perf_mode();
                            r.gpu = gpu_mode::read(&acpi);
                            for fan in [Fan::Cpu, Fan::Gpu, Fan::Mid] {
                                if fan == Fan::Mid && !acpi.has_fan(fan) {
                                    continue;
                                }
                                r.fans.push((fan, acpi.fan_rpm(fan)));
                            }
                        }
                        (r, disk, now_seen)
                    })
                    .await;
                seen = now_seen;
                let alive = this
                    .update(cx, |console, cx| {
                        if let Some(disk) = disk {
                            console.settings_changed_elsewhere(disk, cx);
                        }
                        // The tray (or another app) switched the GPU.
                        if readings.gpu.mode.is_some() {
                            console.gpu_mode_is(readings.gpu, cx);
                        }
                        if console.readings != readings {
                            // A mode changed with the keyboard (Fn F5) shows up here too.
                            if readings.perf_mode.is_some() && readings.perf_mode != console.readings.perf_mode {
                                console.laptop.perf_mode = readings.perf_mode;
                                console.reset_curve_edit(cx);
                            }
                            console.readings = readings;
                            cx.notify();
                        }
                    })
                    .is_ok();
                if !alive {
                    break;
                }
                cx.background_executor().timer(EVERY).await;
            }
        }));
    }
}
