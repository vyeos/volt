//! The settings Volt applies for you: what you picked on the Laptop and GPU
//! pages, kept so they can be applied again at sign-in (the firmware forgets
//! fan curves and power limits when the mode changes or the laptop restarts,
//! and the driver forgets clock offsets).
//!
//! They live in `volt-settings.txt` in the folder the apps share
//! ([`family::dir`]), as `key = value` lines.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::SystemTime;

use crate::family;
use crate::hw::asus::{Curve, Fan, LIMITS, PerfMode};
use crate::hw::autostart::SignIn;
use crate::tray::menu::Section;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Profile {
    pub perf_mode: Option<PerfMode>,
    pub battery_limit: Option<u8>,
    pub overdrive: Option<bool>,
    /// Custom fan curves: (fan, mode, curve). A mode without one uses the firmware's.
    pub curves: Vec<(Fan, PerfMode, Curve)>,
    /// Power limits by ACPI device id; absent ones are left to the firmware.
    pub limits: Vec<(u32, u32)>,
    pub nv_core_offset: i32,
    pub nv_mem_offset: i32,
    pub nv_power_limit: Option<u32>,
    /// Apply all of this when you sign in (a scheduled task runs `volt --apply`).
    pub apply_at_sign_in: bool,
    /// Delete the downloaded driver after it installs.
    pub delete_downloads: bool,
    /// The window leaves out the readings along the bottom.
    pub hide_readings: bool,
    /// The tray switches the GPU to Eco on battery and Standard when plugged in.
    pub gpu_auto: bool,
    /// The tray's controls you turned off, in its panel and its menu.
    pub tray_hidden: Vec<Section>,
    /// What starts at sign-in. Not saved: the Run key is the truth
    /// ([`crate::hw::autostart`]), read when the window opens.
    pub sign_in: SignIn,
    /// Why the last change in the Settings panel didn't take (not saved).
    pub last_error: Option<String>,
}

/// Saves started and not yet written. While one is out, the file on disk is
/// older than the profile in memory, so it mustn't be read back.
pub static SAVES_IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

fn file() -> Option<PathBuf> {
    Some(family::dir()?.join("volt-settings.txt"))
}

fn fan_slug(fan: Fan) -> &'static str {
    match fan {
        Fan::Cpu => "cpu",
        Fan::Gpu => "gpu",
        Fan::Mid => "mid",
    }
}

impl Profile {
    pub fn load() -> Profile {
        let mut p = Profile { delete_downloads: true, ..Default::default() };
        match file().and_then(|f| std::fs::read_to_string(f).ok()) {
            Some(text) => p.read(&text),
            None => {
                // First run: start from what G-Helper last set, since the
                // firmware on some models (a G14) won't say.
                let ghelper = std::env::var_os("APPDATA")
                    .map(|d| std::path::PathBuf::from(d).join(r"GHelper\config.json"))
                    .and_then(|f| std::fs::read_to_string(f).ok());
                if let Some(json) = ghelper {
                    p.seed_from_ghelper(&json);
                }
            }
        }
        p
    }

    /// The settings file as it is on disk, or None if there isn't one yet.
    pub fn from_disk() -> Option<Profile> {
        let text = std::fs::read_to_string(file()?).ok()?;
        let mut p = Profile { delete_downloads: true, ..Default::default() };
        p.read(&text);
        Some(p)
    }

    /// Takes the power profile and charge limit from G-Helper's `config.json`.
    fn seed_from_ghelper(&mut self, json: &str) {
        let int = |key: &str| -> Option<i32> {
            let at = json.find(&format!("\"{key}\""))? + key.len() + 2;
            let rest = json[at..].trim_start().strip_prefix(':')?.trim_start();
            let end = rest.find(|c: char| !(c.is_ascii_digit() || c == '-')).unwrap_or(rest.len());
            rest[..end].parse().ok()
        };
        self.perf_mode = int("performance_mode").and_then(PerfMode::from_code);
        self.battery_limit = int("charge_limit").and_then(|v| u8::try_from(v).ok()).filter(|v| (40..=100).contains(v));
    }

    fn read(&mut self, text: &str) {
        for (key, value) in family::pairs(text) {
            match key {
                "perf_mode" => self.perf_mode = PerfMode::from_slug(value),
                "battery_limit" => self.battery_limit = value.parse().ok().filter(|v| (40..=100).contains(v)),
                "overdrive" => self.overdrive = Some(value == "on"),
                "nv_core_offset" => self.nv_core_offset = value.parse().unwrap_or(0),
                "nv_mem_offset" => self.nv_mem_offset = value.parse().unwrap_or(0),
                "nv_power_limit" => self.nv_power_limit = value.parse().ok(),
                "apply_at_sign_in" => self.apply_at_sign_in = value == "on",
                "delete_downloads" => self.delete_downloads = value != "off",
                "readings" => self.hide_readings = value == "off",
                "gpu_auto" => self.gpu_auto = value == "on",
                "tray_hide" => {
                    self.tray_hidden = value.split(',').filter_map(|v| Section::from_slug(v.trim())).collect();
                    self.tray_hidden.sort();
                    self.tray_hidden.dedup();
                }
                _ => {
                    if let Some(rest) = key.strip_prefix("fan_")
                        && let Some((fan, mode)) = rest.split_once('_')
                        && let Some(mode) = PerfMode::from_slug(mode)
                        && let Some(curve) = Curve::parse(value)
                    {
                        let fan = match fan {
                            "cpu" => Fan::Cpu,
                            "gpu" => Fan::Gpu,
                            "mid" => Fan::Mid,
                            _ => continue,
                        };
                        self.set_curve(fan, mode, Some(curve));
                    } else if let Some(dev) = key.strip_prefix("limit_")
                        && let Ok(dev) = u32::from_str_radix(dev, 16)
                        && let Some(limit) = LIMITS.iter().find(|l| l.device == dev)
                        && let Ok(v) = value.parse::<u32>()
                    {
                        self.set_limit(dev, Some(v.clamp(limit.min, limit.max)));
                    }
                }
            }
        }
    }

    pub fn text(&self) -> String {
        let on = |b: bool| if b { "on" } else { "off" };
        let mut out = String::from("# Volt's settings. Edited by Volt; safe to delete.\n");
        if let Some(m) = self.perf_mode {
            out.push_str(&format!("perf_mode = {}\n", m.slug()));
        }
        if let Some(b) = self.battery_limit {
            out.push_str(&format!("battery_limit = {b}\n"));
        }
        if let Some(o) = self.overdrive {
            out.push_str(&format!("overdrive = {}\n", on(o)));
        }
        for (fan, mode, curve) in &self.curves {
            out.push_str(&format!("fan_{}_{} = {}\n", fan_slug(*fan), mode.slug(), curve.to_text()));
        }
        for (dev, v) in &self.limits {
            out.push_str(&format!("limit_{dev:08x} = {v}\n"));
        }
        out.push_str(&format!("nv_core_offset = {}\nnv_mem_offset = {}\n", self.nv_core_offset, self.nv_mem_offset));
        if let Some(w) = self.nv_power_limit {
            out.push_str(&format!("nv_power_limit = {w}\n"));
        }
        out.push_str(&format!(
            "apply_at_sign_in = {}\ndelete_downloads = {}\nreadings = {}\ngpu_auto = {}\n",
            on(self.apply_at_sign_in),
            on(self.delete_downloads),
            on(!self.hide_readings),
            on(self.gpu_auto)
        ));
        if !self.tray_hidden.is_empty() {
            let slugs: Vec<&str> = self.tray_hidden.iter().map(|s| s.slug()).collect();
            out.push_str(&format!("tray_hide = {}
", slugs.join(",")));
        }
        out
    }

    pub fn save(&self) -> std::io::Result<()> {
        match file() {
            Some(path) => family::write_file(&path, &self.text()),
            None => Ok(()),
        }
    }

    /// Saves on a thread of its own, counted in [`SAVES_IN_FLIGHT`]. One at a
    /// time, and only the newest: threads don't run in the order they start,
    /// and an older profile must not land on top of a newer one.
    pub fn save_in_background(&self) {
        static NEWEST: AtomicUsize = AtomicUsize::new(0);
        static WRITING: Mutex<()> = Mutex::new(());

        let copy = self.clone();
        SAVES_IN_FLIGHT.fetch_add(1, Ordering::SeqCst);
        let mine = NEWEST.fetch_add(1, Ordering::SeqCst) + 1;
        std::thread::spawn(move || {
            let writing = WRITING.lock().unwrap_or_else(|e| e.into_inner());
            if NEWEST.load(Ordering::SeqCst) == mine {
                let _ = copy.save();
            }
            drop(writing);
            SAVES_IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
        });
    }

    /// Waits for saves still being written, as Volt quits: a change made just
    /// before closing the window isn't lost.
    pub fn finish_saving() {
        for _ in 0..100 {
            if SAVES_IN_FLIGHT.load(Ordering::SeqCst) == 0 {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    /// When the settings file last changed, for noticing the tray's (or the
    /// window's) changes from the other process.
    pub fn modified() -> Option<SystemTime> {
        std::fs::metadata(file()?).ok()?.modified().ok()
    }

    /// The profile as just read from disk, keeping what this process holds
    /// that the file doesn't: what starts at sign-in and the last error.
    pub fn merged_from_disk(&self, mut disk: Profile) -> Profile {
        disk.sign_in = self.sign_in;
        disk.last_error = self.last_error.clone();
        disk
    }

    pub fn curve(&self, fan: Fan, mode: PerfMode) -> Option<Curve> {
        self.curves.iter().find(|(f, m, _)| *f == fan && *m == mode).map(|(_, _, c)| *c)
    }

    pub fn set_curve(&mut self, fan: Fan, mode: PerfMode, curve: Option<Curve>) {
        self.curves.retain(|(f, m, _)| !(*f == fan && *m == mode));
        if let Some(c) = curve {
            self.curves.push((fan, mode, c.sanitized()));
        }
    }

    pub fn limit(&self, device: u32) -> Option<u32> {
        self.limits.iter().find(|(d, _)| *d == device).map(|(_, v)| *v)
    }

    pub fn set_limit(&mut self, device: u32, value: Option<u32>) {
        self.limits.retain(|(d, _)| *d != device);
        if let Some(v) = value {
            self.limits.push((device, v));
        }
    }

    /// Whether the tray shows a control.
    pub fn tray_shows(&self, section: Section) -> bool {
        !self.tray_hidden.contains(&section)
    }

    pub fn set_tray_shows(&mut self, section: Section, show: bool) {
        self.tray_hidden.retain(|s| *s != section);
        if !show {
            self.tray_hidden.push(section);
            self.tray_hidden.sort();
        }
    }

    /// Whether anything on the GPU needs setting (and so waking it at sign-in).
    pub fn has_gpu_tuning(&self) -> bool {
        self.nv_core_offset != 0 || self.nv_mem_offset != 0 || self.nv_power_limit.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_from_ghelper() {
        let mut p = Profile::default();
        p.seed_from_ghelper(r#"{"performance_1": 2, "performance_mode" : 2, "charge_limit": 80, "gpu_mode": 1}"#);
        assert_eq!(p.perf_mode, Some(PerfMode::Silent));
        assert_eq!(p.battery_limit, Some(80));
        let mut p = Profile::default();
        p.seed_from_ghelper("{}");
        assert_eq!((p.perf_mode, p.battery_limit), (None, None));
    }

    #[test]
    fn round_trip() {
        let mut p = Profile {
            perf_mode: Some(PerfMode::Turbo),
            battery_limit: Some(80),
            overdrive: Some(false),
            nv_core_offset: 150,
            nv_mem_offset: -200,
            nv_power_limit: Some(90),
            apply_at_sign_in: true,
            delete_downloads: false,
            hide_readings: true,
            gpu_auto: true,
            tray_hidden: vec![Section::DisplayMode, Section::Readings],
            ..Default::default()
        };
        p.set_curve(
            Fan::Gpu,
            PerfMode::Turbo,
            Some(Curve { temps: [30, 40, 50, 60, 70, 80, 90, 100], duty: [0, 10, 20, 30, 40, 60, 80, 100] }),
        );
        p.set_limit(crate::hw::asus::dev::PPT_SPL, Some(65));
        let mut q = Profile::default();
        q.read(&p.text());
        assert_eq!(p, q);
    }

    #[test]
    fn runtime_fields_stay_out_of_the_file() {
        let p = Profile { sign_in: SignIn::Tray, last_error: Some("x".into()), ..Default::default() };
        let text = p.text();
        assert!(!text.lines().any(|l| l.starts_with("sign_in")));
        assert!(!text.contains("error"));
        // Read back from disk, the window keeps its own copies of them.
        let mut disk = Profile::default();
        disk.read(&text);
        disk.perf_mode = Some(PerfMode::Turbo);
        let merged = p.merged_from_disk(disk);
        assert_eq!(merged.sign_in, SignIn::Tray);
        assert_eq!(merged.last_error.as_deref(), Some("x"));
        assert_eq!(merged.perf_mode, Some(PerfMode::Turbo));
    }

    #[test]
    fn tray_controls() {
        let mut p = Profile::default();
        assert!(p.tray_shows(Section::Gpu));
        p.set_tray_shows(Section::Readings, false);
        p.set_tray_shows(Section::Gpu, false);
        p.set_tray_shows(Section::Gpu, false);
        assert_eq!(p.tray_hidden, vec![Section::Gpu, Section::Readings]);
        assert!(p.text().contains("tray_hide = gpu,readings
"));
        p.set_tray_shows(Section::Gpu, true);
        assert_eq!(p.tray_hidden, vec![Section::Readings]);
        // Unknown names are skipped, repeats kept once.
        let mut q = Profile::default();
        q.read("tray_hide = screen, warp, screen
");
        assert_eq!(q.tray_hidden, vec![Section::Screen]);
    }

    #[test]
    fn unknown_lines_are_ignored() {
        let mut q = Profile::default();
        q.read("# a comment
perf_mode = warp
fan_cpu_turbo = 1:2
battery_limit = 30
nonsense
");
        assert_eq!(q, Profile::default());
    }

    #[test]
    fn clamps_limits() {
        let mut q = Profile::default();
        q.read("limit_001200c2 = 99\nlimit_deadbeef = 5\n");
        assert_eq!(q.limits, vec![(crate::hw::asus::dev::GPU_TEMP_TARGET, 87)]);
    }
}
