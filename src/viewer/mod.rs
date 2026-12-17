//! The console: which page is open, what the hardware last reported, and
//! what you're changing. Drawing lives in [`crate::ui`]; the hardware in
//! [`crate::hw`].
//!
//! Each file adds methods to [`Console`] for one concern:
//!
//! - [`keys`]: actions, key bindings and the shortcut list
//! - [`chrome`]: pages, Settings, the on-screen message, confirmations, Escape
//! - [`readings`]: the temperatures, fans and battery
//! - [`laptop`]: the ASUS controls
//! - [`gpu`]: live GPU readings and tuning
//! - [`graphics`]: the driver's global 3D settings
//! - [`drivers`]: checking, downloading and installing drivers
//! - [`background`]: NVIDIA's and ASUS's services and processes
//! - [`tray`]: what starts at sign-in, the tray, and what its panel shows

mod background;
mod chrome;
mod drivers;
mod gpu;
mod graphics;
pub mod keys;
mod laptop;
mod readings;
mod tray;

use std::sync::{Arc, Mutex};

use gpui::*;

use crate::family::panel::{Closed, Settings};
use crate::hw::asus::{Acpi, Curve, Fan, GpuMode, Limit, PerfMode};
use crate::hw::background::{Process, Service};
use crate::hw::display::Display;
use crate::hw::driver::{Channel, Installed, Options, Progress, Release};
use crate::hw::gpu_mode;
use crate::hw::nvml::{Nvml, Telemetry, Tuning};
use crate::hw::power::Power;
use crate::profile::Profile;

pub use keys::bind_keys;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Gpu,
    Graphics,
    Laptop,
    Drivers,
    Background,
    Tray,
}

impl Page {
    pub const ALL: [Page; 6] = [Page::Gpu, Page::Graphics, Page::Laptop, Page::Drivers, Page::Background, Page::Tray];

    pub fn name(self) -> &'static str {
        match self {
            Page::Gpu => "GPU",
            Page::Graphics => "Graphics",
            Page::Laptop => "Laptop",
            Page::Drivers => "Drivers",
            Page::Background => "Background",
            Page::Tray => "Tray",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Page::Gpu => "gpu",
            Page::Graphics => "graphics",
            Page::Laptop => "laptop",
            Page::Drivers => "driver",
            Page::Background => "background",
            Page::Tray => "tray",
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Page::Gpu => "gpu",
            Page::Graphics => "graphics",
            Page::Laptop => "laptop",
            Page::Drivers => "drivers",
            Page::Background => "background",
            Page::Tray => "tray",
        }
    }
}

/// The numbers along the bottom, read every couple of seconds from the ASUS
/// firmware (which doesn't wake the NVIDIA GPU) and Windows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Readings {
    pub cpu_temp: Option<u32>,
    pub gpu_temp: Option<u32>,
    pub fans: Vec<(Fan, Option<u32>)>,
    pub power: Power,
    pub perf_mode: Option<PerfMode>,
    pub gpu: gpu_mode::Now,
}

/// The ASUS side, read when the window opens and after each change.
#[derive(Clone, Debug, Default)]
pub struct Laptop {
    pub perf_mode: Option<PerfMode>,
    /// The GPU mode, and the one waiting for a restart.
    pub gpu: gpu_mode::Now,
    pub has_mux: bool,
    pub battery_limit: Option<u8>,
    pub overdrive: Option<bool>,
    pub fans: Vec<Fan>,
    /// The firmware's own curves: (fan, mode, curve).
    pub defaults: Vec<(Fan, PerfMode, Curve)>,
    pub limits: Vec<&'static Limit>,
    pub display: Option<Display>,
    /// NVIDIA's display mode as the driver saved it (Advanced Optimus laptops).
    pub display_mode: Option<crate::hw::display_mode::Saved>,
    /// The fan whose curve is on screen, and the curve being edited.
    pub curve_fan: Fan,
    pub curve_edit: Option<Curve>,
    /// Power limits being edited, by device: None leaves it to the firmware.
    pub limit_edits: Vec<(u32, Option<u32>)>,
}

impl Laptop {
    pub fn default_curve(&self, fan: Fan, mode: PerfMode) -> Option<Curve> {
        self.defaults.iter().find(|(f, m, _)| *f == fan && *m == mode).map(|(_, _, c)| *c)
    }
}

/// The NVIDIA GPU page.
#[derive(Default)]
pub struct Gpu {
    pub installed: Option<Installed>,
    pub name: Option<String>,
    pub telemetry: Option<Telemetry>,
    pub tuning: Option<Tuning>,
    /// Why there are no readings (GPU off, no driver).
    pub error: Option<String>,
    /// Offsets and power limit being edited.
    pub core: i32,
    pub mem: i32,
    pub power: Option<u32>,
    /// The NVML session, open only while the GPU page shows (reading wakes the GPU).
    pub session: Arc<Mutex<Option<Nvml>>>,
    pub poll: Option<Task<()>>,
}

/// The Graphics page: what the driver has, and what you've picked.
#[derive(Default)]
pub struct Graphics {
    /// The choice each setting is at in the driver (`None`: a value Volt doesn't list).
    pub saved: Option<Vec<Option<usize>>>,
    pub picks: Vec<Option<usize>>,
    pub error: Option<String>,
    pub loading: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DriverPhase {
    Idle,
    Checking,
    Downloading,
    Unpacking,
    Installing,
    Done(SharedString),
    Failed(SharedString),
}

pub struct Drivers {
    pub channel: Channel,
    pub release: Option<Release>,
    pub phase: DriverPhase,
    pub progress: Progress,
    pub options: Options,
    pub ticker: Option<Task<()>>,
}

#[derive(Default)]
pub struct Background {
    pub services: Vec<Service>,
    pub processes: Vec<Process>,
    pub loaded: bool,
    pub loading: bool,
}

/// What a confirmation dialog does when you agree.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Confirmed {
    GpuMode(GpuMode),
    Restart,
    TrimBackground,
    InstallDriver,
}

/// A question before something that is hard to undo.
#[derive(Clone, Debug)]
pub struct Confirm {
    pub title: SharedString,
    pub body: SharedString,
    pub ok: SharedString,
    pub then: Confirmed,
}

pub struct Console {
    pub focus_handle: FocusHandle,
    pub(crate) window_title: SharedString,
    pub(crate) page: Page,
    pub(crate) sidebar_open: bool,
    pub(crate) profile: Entity<Profile>,
    pub(crate) acpi: Option<Arc<Acpi>>,

    pub(crate) readings: Readings,
    pub(crate) laptop: Laptop,
    pub(crate) gpu: Gpu,
    pub(crate) graphics: Graphics,
    pub(crate) drivers: Drivers,
    pub(crate) background: Background,
    /// Whether the tray is running now (read with the sign-in choice).
    pub(crate) tray_running: bool,
    /// Work that is running: draws the loading line.
    pub(crate) working: usize,
    pub(crate) page_scroll: ScrollHandle,
    pub(crate) curve_drag: Option<usize>,
    /// The switch that was just flipped: its knob slides.
    pub(crate) flipped: Option<&'static str>,
    pub(crate) curve_bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,

    // Settings and chrome.
    pub(crate) settings: Entity<Settings>,
    pub(crate) settings_open: bool,
    pub(crate) confirm: Option<Confirm>,
    pub(crate) osd: Option<SharedString>,
    pub(crate) osd_gen: usize,
    pub(crate) osd_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
    _readings_task: Option<Task<()>>,
}

impl Console {
    pub fn new(page: Option<Page>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = cx.new(|cx| Settings::new(&crate::APP, keys::shortcuts(), cx));
        let profile = cx.new(|_| Profile::load());
        settings.update(cx, |s, cx| s.set_app_page("Volt", "bolt", profile.clone().into(), cx));

        let subscriptions = vec![
            cx.subscribe(&settings, |this, _, _: &Closed, cx| this.close_settings(cx)),
            // The title bar shows the update button.
            cx.observe(&settings, |_, _, cx| cx.notify()),
            cx.observe(&profile, |_, _, cx| cx.notify()),
        ];

        let acpi = Acpi::open().ok().map(Arc::new);
        let page = page.unwrap_or(Page::Gpu);
        let mut console = Self {
            focus_handle: cx.focus_handle(),
            window_title: SharedString::default(),
            page,
            sidebar_open: true,
            profile,
            acpi,
            readings: Readings::default(),
            laptop: Laptop { curve_fan: Fan::Cpu, ..Default::default() },
            gpu: Gpu { installed: crate::hw::driver::installed(), ..Default::default() },
            graphics: Graphics::default(),
            drivers: Drivers {
                channel: Channel::GameReady,
                release: None,
                phase: DriverPhase::Idle,
                progress: Progress::default(),
                options: Options::default(),
                ticker: None,
            },
            background: Background::default(),
            tray_running: false,
            working: 0,
            page_scroll: ScrollHandle::new(),
            curve_drag: None,
            flipped: None,
            curve_bounds: Default::default(),
            settings,
            settings_open: false,
            confirm: None,
            osd: None,
            osd_gen: 0,
            osd_task: None,
            _subscriptions: subscriptions,
            _readings_task: None,
        };
        console.start_readings(cx);
        console.load_laptop(cx);
        console.page_opened(cx);
        console.check_sign_in_task(cx);
        console
    }

    /// The sign-in toggles follow what Windows has: someone may have deleted
    /// the task in Task Scheduler or turned Volt off in Settings > Apps >
    /// Startup, or they may be left from an earlier install.
    pub(crate) fn check_sign_in_task(&mut self, cx: &mut Context<Self>) {
        self.run(
            || (crate::tasks::sign_in_task_exists(), crate::hw::autostart::at_sign_in(), crate::tray::is_running()),
            |this, (task, start, running), cx| {
                this.tray_running = running;
                this.change_profile(
                    |p| {
                        p.apply_at_sign_in = task;
                        p.sign_in = start;
                    },
                    cx,
                )
            },
            cx,
        );
    }

    pub(crate) fn profile(&self, cx: &App) -> Profile {
        self.profile.read(cx).clone()
    }

    /// Changes the saved profile and writes it in the background.
    pub(crate) fn change_profile(&mut self, edit: impl FnOnce(&mut Profile), cx: &mut Context<Self>) {
        self.profile.update(cx, |p, cx| crate::ui::prefs::change(p, edit, cx));
    }

    /// Runs blocking work on its own thread and hands the result back on the UI thread.
    pub(crate) fn run<T: Send + 'static>(
        &mut self,
        work: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let (tx, rx) = flume::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send(work());
        });
        self.working += 1;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = rx.recv_async().await;
            this.update(cx, |this, cx| {
                this.working = this.working.saturating_sub(1);
                if let Ok(result) = result {
                    done(this, result, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}
