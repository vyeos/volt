//! The Drivers page: what's installed, the newest driver on the chosen
//! channel, and downloading, unpacking and installing it. The long steps run
//! on their own thread; a timer redraws the progress four times a second.

use std::sync::atomic::Ordering;
use std::time::Duration;

use gpui::*;

use super::{Confirmed, Console, DriverPhase};
use crate::hw::driver::{self, Channel, Progress};

const TICK: Duration = Duration::from_millis(250);

impl Console {
    pub(crate) fn driver_busy(&self) -> bool {
        matches!(
            self.drivers.phase,
            DriverPhase::Checking | DriverPhase::Downloading | DriverPhase::Unpacking | DriverPhase::Installing
        )
    }

    /// NVIDIA's installer is running: the one step that can't be cancelled.
    pub(crate) fn installing_driver(&self) -> bool {
        self.drivers.phase == DriverPhase::Installing
    }

    pub(crate) fn check_drivers(&mut self, cx: &mut Context<Self>) {
        let Some(device) = self.gpu.installed.as_ref().map(|i| i.device_id).filter(|d| *d != 0) else {
            self.drivers.phase = DriverPhase::Failed("No NVIDIA GPU found in this PC".into());
            return;
        };
        let channel = self.drivers.channel;
        self.drivers.phase = DriverPhase::Checking;
        self.run(
            move || driver::latest(device, channel),
            move |this, result, cx| {
                if this.drivers.channel != channel {
                    return;
                }
                match result {
                    Ok(release) => {
                        this.drivers.release = Some(release);
                        this.drivers.phase = DriverPhase::Idle;
                    }
                    Err(e) => {
                        // "Try again" checks again instead of offering the older answer.
                        this.drivers.release = None;
                        this.drivers.phase = DriverPhase::Failed(format!("{e:#}").into());
                    }
                }
                cx.notify();
            },
            cx,
        );
    }

    pub(crate) fn pick_channel(&mut self, channel: Channel, cx: &mut Context<Self>) {
        if self.drivers.channel == channel || self.driver_busy() {
            return;
        }
        self.drivers.channel = channel;
        self.drivers.release = None;
        self.check_drivers(cx);
    }

    pub(crate) fn ask_install_driver(&mut self, cx: &mut Context<Self>) {
        let Some(release) = &self.drivers.release else { return };
        let o = self.drivers.options;
        let what = if o.driver_only { "only the driver" } else { "the full package, NVIDIA App included" };
        let clean = if o.clean { " It removes the current driver and resets NVIDIA settings first." } else { "" };
        let body = format!(
            "Volt downloads {} {} from NVIDIA, checks its signature, and installs {what}.{clean} \
             Windows asks for permission, and the screen goes dark a few times while it installs.",
            release.name, release.version
        );
        self.ask(&format!("Install {}?", release.version), &body, "Download and install", Confirmed::InstallDriver, cx);
    }

    /// Download, unpack, install: each step on a worker thread, in turn.
    pub(crate) fn install_driver(&mut self, cx: &mut Context<Self>) {
        let Some(release) = self.drivers.release.clone() else { return };
        let options = self.drivers.options;
        let progress = Progress::default();
        self.drivers.progress = progress.clone();
        self.drivers.phase = DriverPhase::Downloading;
        self.start_ticker(cx);

        let (tx, rx) = flume::unbounded::<DriverPhase>();
        let delete_after = self.profile.read(cx).delete_downloads;
        std::thread::spawn(move || {
            let result = (|| {
                let package = driver::download(&release, &progress)?;
                let _ = tx.send(DriverPhase::Unpacking);
                let folder = driver::unpack(&package, &options, &progress)?;
                // Cancelled between the last file and here.
                if progress.cancel.load(Ordering::Relaxed) {
                    anyhow::bail!("Cancelled");
                }
                let _ = tx.send(DriverPhase::Installing);
                let code = driver::install(&folder, &options)?;
                if code != 0 {
                    anyhow::bail!("NVIDIA's installer stopped with code {code}. The unpacked driver is in {}.", folder.display());
                }
                if delete_after {
                    driver::clean_up();
                }
                anyhow::Ok(())
            })();
            let _ = tx.send(match result {
                Ok(()) => DriverPhase::Done(
                    format!("{} {} is installed. Restart if Windows asks.", release.name, release.version).into(),
                ),
                Err(_) if progress.cancel.load(Ordering::Relaxed) => DriverPhase::Failed("Cancelled".into()),
                Err(e) if e.to_string() == "Cancelled" => DriverPhase::Failed("Cancelled".into()),
                Err(e) => DriverPhase::Failed(format!("{e:#}").into()),
            });
        });

        self.working += 1;
        cx.spawn(async move |this, cx| {
            while let Ok(phase) = rx.recv_async().await {
                let finished = matches!(phase, DriverPhase::Done(_) | DriverPhase::Failed(_));
                let alive = this
                    .update(cx, |this, cx| {
                        this.drivers.phase = phase;
                        if finished {
                            this.working = this.working.saturating_sub(1);
                            this.drivers.ticker = None;
                            this.gpu.installed = driver::installed();
                        }
                        cx.notify();
                    })
                    .is_ok();
                if finished || !alive {
                    break;
                }
            }
        })
        .detach();
    }

    pub(crate) fn cancel_driver(&mut self, cx: &mut Context<Self>) {
        self.drivers.progress.cancel.store(true, Ordering::Relaxed);
        self.show_osd("Cancelling…", cx);
    }

    fn start_ticker(&mut self, cx: &mut Context<Self>) {
        self.drivers.ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        }));
    }

    /// Whether the offered driver is newer than the installed one.
    pub(crate) fn driver_is_newer(&self) -> bool {
        match (&self.drivers.release, self.gpu.installed.as_ref().and_then(|i| i.version.as_ref())) {
            (Some(r), Some(installed)) => driver::newer(&r.version, installed),
            (Some(_), None) => true,
            _ => false,
        }
    }

    pub(crate) fn set_driver_options(&mut self, edit: impl FnOnce(&mut driver::Options), cx: &mut Context<Self>) {
        if self.driver_busy() {
            return;
        }
        edit(&mut self.drivers.options);
        cx.notify();
    }
}
