//! The GPU page: live readings through NVML, once a second, only while the
//! page is open (reading keeps a laptop GPU awake), and clock offsets and the
//! power limit, applied as administrator.

use std::time::Duration;

use gpui::*;

use super::Console;
use crate::hw::nvml::Nvml;
use crate::tasks::{self, Task};

const EVERY: Duration = Duration::from_secs(1);
pub const CORE_STEP: i32 = 15;
pub const MEM_STEP: i32 = 50;

impl Console {
    pub(crate) fn start_gpu_polling(&mut self, cx: &mut Context<Self>) {
        if self.laptop.gpu.mode == Some(crate::hw::asus::GpuMode::Eco) {
            self.gpu.poll = None;
            self.gpu.telemetry = None;
            self.gpu.error = Some("The NVIDIA GPU is off (Eco mode).".into());
            return;
        }
        let session = self.gpu.session.clone();
        let first = self.gpu.tuning.is_none();
        self.gpu.poll = Some(cx.spawn(async move |this, cx| {
            loop {
                let session = session.clone();
                let read = cx
                    .background_executor()
                    .spawn(async move {
                        let mut guard = session.lock().unwrap_or_else(|e| e.into_inner());
                        if guard.is_none() {
                            *guard = Some(Nvml::open()?);
                        }
                        let gpu = guard.as_ref().expect("opened above");
                        anyhow::Ok((gpu.name(), gpu.telemetry(), gpu.tuning()))
                    })
                    .await;
                let alive = this
                    .update(cx, |console, cx| {
                        match read {
                            Ok((name, telemetry, tuning)) => {
                                if first && console.gpu.tuning.is_none() {
                                    let p = console.profile.read(cx);
                                    console.gpu.core = tuning.core_offset.unwrap_or(p.nv_core_offset);
                                    console.gpu.mem = tuning.mem_offset.unwrap_or(p.nv_mem_offset);
                                    console.gpu.power = tuning.power.map(|(_, _, _, cur)| cur);
                                }
                                console.gpu.name = Some(name);
                                console.gpu.telemetry = Some(telemetry);
                                console.gpu.tuning = Some(tuning);
                                console.gpu.error = None;
                            }
                            Err(e) => {
                                console.gpu.telemetry = None;
                                console.gpu.error = Some(format!("{e:#}"));
                            }
                        }
                        cx.notify();
                    })
                    .is_ok();
                if !alive {
                    break;
                }
                cx.background_executor().timer(EVERY).await;
            }
        }));
    }

    /// Stops reading and closes NVML, so the GPU can go back to sleep.
    pub(crate) fn stop_gpu_polling(&mut self) {
        self.gpu.poll = None;
        let session = self.gpu.session.clone();
        std::thread::spawn(move || {
            session.lock().unwrap_or_else(|e| e.into_inner()).take();
        });
    }

    pub(crate) fn step_core(&mut self, up: bool, cx: &mut Context<Self>) {
        let (lo, hi) = self.gpu.tuning.as_ref().and_then(|t| t.core_range).unwrap_or((-500, 500));
        self.gpu.core = (self.gpu.core + if up { CORE_STEP } else { -CORE_STEP }).clamp(lo, hi);
        cx.notify();
    }

    pub(crate) fn step_mem(&mut self, up: bool, cx: &mut Context<Self>) {
        let (lo, hi) = self.gpu.tuning.as_ref().and_then(|t| t.mem_range).unwrap_or((-1000, 1500));
        self.gpu.mem = (self.gpu.mem + if up { MEM_STEP } else { -MEM_STEP }).clamp(lo, hi);
        cx.notify();
    }

    pub(crate) fn step_power(&mut self, up: bool, cx: &mut Context<Self>) {
        let Some((min, _, max, cur)) = self.gpu.tuning.as_ref().and_then(|t| t.power) else { return };
        let v = self.gpu.power.unwrap_or(cur);
        self.gpu.power = Some(if up { (v + 5).min(max) } else { v.saturating_sub(5).max(min) });
        cx.notify();
    }

    /// Whether the edits differ from what the GPU runs at.
    pub(crate) fn tuning_changed(&self) -> bool {
        let Some(t) = &self.gpu.tuning else { return false };
        t.core_offset.is_some_and(|c| c != self.gpu.core)
            || t.mem_offset.is_some_and(|m| m != self.gpu.mem)
            || t.power.is_some_and(|(_, _, _, cur)| self.gpu.power.is_some_and(|p| p != cur))
    }

    pub(crate) fn apply_tuning(&mut self, cx: &mut Context<Self>) {
        let (core, mem) = (self.gpu.core, self.gpu.mem);
        let default_power = self.gpu.tuning.as_ref().and_then(|t| t.power).map(|(_, def, _, _)| def);
        let power = self.gpu.power;
        let task = Task::GpuTuning { core, mem, power };
        self.run(
            move || tasks::run(&task),
            move |this, result, cx| {
                if result.is_ok() {
                    this.change_profile(
                        |p| {
                            p.nv_core_offset = core;
                            p.nv_mem_offset = mem;
                            p.nv_power_limit = power.filter(|w| Some(*w) != default_power);
                        },
                        cx,
                    );
                }
                this.report(result, "GPU tuning applied", cx);
            },
            cx,
        );
    }

    /// Offsets to zero and the power limit to its default.
    pub(crate) fn reset_tuning(&mut self, cx: &mut Context<Self>) {
        self.gpu.core = 0;
        self.gpu.mem = 0;
        self.gpu.power = self.gpu.tuning.as_ref().and_then(|t| t.power).map(|(_, def, _, _)| def);
        self.apply_tuning(cx);
    }
}
