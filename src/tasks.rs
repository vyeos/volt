//! The jobs that need administrator rights, and Volt's windowless modes.
//!
//! - [`run`]: does a [`Task`] here if Volt is already elevated, or in a second
//!   copy started through UAC (`volt --task …`), which reports back through a file.
//! - [`run_apart`]: does a [`Task`] that needs no administrator rights in a
//!   plain second copy, to keep what it loads out of this process.
//! - [`task_main`]: that second copy.
//! - [`apply_main`]: `volt --apply`, run by the sign-in task: applies the saved
//!   [`Profile`] and exits.
//! - [`probe_main`]: `volt --probe`, a read-only report of what Volt can see.

use anyhow::{Context as _, Result, anyhow, bail};

use crate::hw::display_mode::{self, DisplayMode};
use crate::hw::{asus, background, elevate, nvapi, nvml};
use crate::profile::Profile;

/// Name of the scheduled task that applies the profile at sign-in.
pub const SIGN_IN_TASK: &str = r"Volt\Apply settings";

#[derive(Clone, Debug, PartialEq)]
pub enum Task {
    /// Clock offsets (MHz) and an optional power limit (W).
    GpuTuning { core: i32, mem: i32, power: Option<u32> },
    /// Global 3D settings: id and value, `None` for the driver default.
    Graphics(Vec<(u32, Option<u32>)>),
    Services(Vec<(String, background::Start)>),
    /// Create or remove the sign-in task, for this user.
    SignIn { on: bool, user: String },
    /// NVIDIA's display mode, Automatic Select or Optimus. Needs no
    /// administrator rights: it runs in a plain second copy ([`run_apart`]) only
    /// to keep NVIDIA's library out of the window and the tray.
    DisplayMode(DisplayMode),
}

impl Task {
    pub fn to_args(&self) -> Vec<String> {
        let mut a = vec!["--task".to_string()];
        match self {
            Task::GpuTuning { core, mem, power } => {
                a.push("gpu".into());
                a.push(format!("core={core}"));
                a.push(format!("mem={mem}"));
                if let Some(w) = power {
                    a.push(format!("power={w}"));
                }
            }
            Task::Graphics(changes) => {
                a.push("graphics".into());
                for (id, v) in changes {
                    a.push(match v {
                        Some(v) => format!("{id:x}={v}"),
                        None => format!("{id:x}=default"),
                    });
                }
            }
            Task::Services(list) => {
                a.push("services".into());
                for (name, start) in list {
                    a.push(format!("{name}={}", start.sc()));
                }
            }
            Task::SignIn { on, user } => {
                a.push("sign-in".into());
                a.push(if *on { "on" } else { "off" }.into());
                a.push(format!("user={user}"));
            }
            Task::DisplayMode(mode) => {
                a.push("display-mode".into());
                a.push(display_mode_slug(*mode).into());
            }
        }
        a
    }

    /// Reads the arguments after `--task`.
    pub fn parse(args: &[String]) -> Result<Task> {
        let (kind, rest) = args.split_first().ok_or_else(|| anyhow!("No task given"))?;
        let pairs = || rest.iter().filter_map(|a| a.split_once('='));
        let get = |key: &str| pairs().find(|(k, _)| *k == key).map(|(_, v)| v.to_string());
        Ok(match kind.as_str() {
            "gpu" => Task::GpuTuning {
                core: get("core").and_then(|v| v.parse().ok()).unwrap_or(0),
                mem: get("mem").and_then(|v| v.parse().ok()).unwrap_or(0),
                power: get("power").and_then(|v| v.parse().ok()),
            },
            "graphics" => Task::Graphics(
                pairs()
                    .map(|(k, v)| {
                        let id = u32::from_str_radix(k, 16).map_err(|_| anyhow!("Bad setting id {k}"))?;
                        let value = if v == "default" { None } else { Some(v.parse().map_err(|_| anyhow!("Bad value {v}"))?) };
                        Ok((id, value))
                    })
                    .collect::<Result<_>>()?,
            ),
            "services" => Task::Services(
                pairs()
                    .map(|(k, v)| {
                        let start = background::Start::from_sc(v).ok_or_else(|| anyhow!("Bad start type {v}"))?;
                        Ok((k.to_string(), start))
                    })
                    .collect::<Result<_>>()?,
            ),
            "sign-in" => Task::SignIn {
                on: rest.first().is_some_and(|v| v == "on"),
                user: get("user").unwrap_or_default(),
            },
            "display-mode" => {
                let slug = rest.first().map(String::as_str).unwrap_or_default();
                let mode = DisplayMode::ALL.into_iter().find(|m| display_mode_slug(*m) == slug);
                Task::DisplayMode(mode.ok_or_else(|| anyhow!("Bad display mode {slug}"))?)
            }
            other => bail!("Unknown task {other}"),
        })
    }

    /// Does the job in this process (which must be elevated).
    fn execute(&self) -> Result<()> {
        match self {
            Task::GpuTuning { core, mem, power } => {
                let gpu = nvml::Nvml::open()?;
                gpu.set_offsets(*core, *mem)?;
                if let Some(w) = power {
                    gpu.set_power_limit(*w)?;
                }
                Ok(())
            }
            Task::Graphics(changes) => nvapi::Drs::open()?.apply(changes),
            Task::Services(list) => {
                for (name, start) in list {
                    background::set_service(name, *start)?;
                }
                Ok(())
            }
            Task::SignIn { on, user } => set_sign_in_task(*on, user),
            Task::DisplayMode(mode) => display_mode::set(*mode),
        }
    }
}

fn display_mode_slug(mode: DisplayMode) -> &'static str {
    match mode {
        DisplayMode::Automatic => "automatic",
        DisplayMode::NvidiaOnly => "nvidia",
        DisplayMode::Optimus => "optimus",
    }
}

/// Runs a task that needs no administrator rights in a second, plain copy of
/// Volt, which exits when it's done, so what it loads never stays in this
/// process. Blocks until the copy reports: NVIDIA's library can take seconds
/// to let the copy exit after the work is done, and that wait isn't Volt's.
pub fn run_apart(task: &Task) -> Result<()> {
    use std::time::{Duration, Instant};

    let exe = std::env::current_exe().context("Couldn't find Volt's own path")?;
    let out = std::env::temp_dir().join(format!("volt-task-{}-{}.txt", std::process::id(), elevate::nonce()));
    let _ = std::fs::remove_file(&out);
    let mut cmd = std::process::Command::new(&exe);
    cmd.args(task.to_args()).arg("--out").arg(&out);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window flashing up in debug builds.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn().context("Couldn't start Volt's helper")?;
    let read = || std::fs::read_to_string(&out).unwrap_or_default().trim().to_string();
    let started = Instant::now();
    let report = loop {
        let report = read();
        if report == "ok" || report.starts_with("error: ") {
            break report;
        }
        if let Some(status) = child.try_wait()? {
            // It may have written the report just before exiting.
            let report = read();
            if report.is_empty() {
                bail!("Volt's helper stopped without a report ({status})");
            }
            break report;
        }
        if started.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            bail!("Volt's helper didn't finish");
        }
        std::thread::sleep(Duration::from_millis(30));
    };
    // The copy goes away on its own; its report file goes now.
    let _ = std::fs::remove_file(&out);
    match report.as_str() {
        "ok" => Ok(()),
        err => bail!("{}", err.strip_prefix("error: ").unwrap_or(err)),
    }
}

/// Runs a task as administrator: here if already elevated, otherwise
/// through UAC (one prompt). Blocks until it's done.
pub fn run(task: &Task) -> Result<()> {
    if elevate::is_admin() {
        task.execute()
    } else {
        elevate::run_task_elevated(&task.to_args())
    }
}

/// Saves global 3D settings, through UAC only if the driver asks for it.
pub fn save_graphics(changes: Vec<(u32, Option<u32>)>) -> Result<()> {
    let direct = nvapi::Drs::open().and_then(|drs| drs.apply(&changes));
    match direct {
        Err(e) if e.is::<nvapi::NeedsAdmin>() => run(&Task::Graphics(changes)),
        other => other,
    }
}

/// `volt --task … --out <file>`: the elevated copy. Returns the exit code.
pub fn task_main(args: &[String]) -> i32 {
    let (args, out) = match args.iter().position(|a| a == "--out") {
        Some(i) => (&args[..i], args.get(i + 1).cloned()),
        None => (args, None),
    };
    let result = Task::parse(args).and_then(|t| t.execute());
    let report = match &result {
        Ok(()) => "ok".to_string(),
        Err(e) => format!("error: {e:#}"),
    };
    if let Some(out) = out {
        let _ = std::fs::write(out, report);
    } else {
        eprintln!("{report}");
    }
    if result.is_ok() { 0 } else { 1 }
}

fn set_sign_in_task(on: bool, user: &str) -> Result<()> {
    use crate::hw::net::system_tool;

    let output = if on {
        let exe = std::env::current_exe().context("Couldn't find Volt's own path")?;
        let run = format!("\"{}\" --apply", exe.display());
        let mut cmd = system_tool("schtasks");
        cmd.args(["/Create", "/F", "/TN", SIGN_IN_TASK, "/TR", &run, "/SC", "ONLOGON", "/RL", "HIGHEST", "/DELAY", "0000:15"]);
        if !user.is_empty() {
            cmd.args(["/RU", user, "/IT"]);
        }
        cmd.output()?
    } else {
        system_tool("schtasks").args(["/Delete", "/F", "/TN", SIGN_IN_TASK]).output()?
    };
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        // Removing a task that isn't there is fine.
        if !on && err.contains("cannot find") {
            return Ok(());
        }
        bail!("Task Scheduler: {}", err.trim());
    }
    Ok(())
}

/// Whether the sign-in task exists.
pub fn sign_in_task_exists() -> bool {
    crate::hw::net::system_tool("schtasks")
        .args(["/Query", "/TN", SIGN_IN_TASK])
        .output()
        .is_ok_and(|o| o.status.success())
}

/// This user as Task Scheduler names them: `DOMAIN\user`.
pub fn current_user() -> String {
    let user = std::env::var("USERNAME").unwrap_or_default();
    match std::env::var("USERDOMAIN") {
        Ok(domain) if !domain.is_empty() && !user.is_empty() => format!("{domain}\\{user}"),
        _ => user,
    }
}

/// Applies the laptop side of a profile. Returns what didn't take.
pub fn apply_laptop(acpi: &asus::Acpi, p: &Profile) -> Vec<String> {
    let mut failed = Vec::new();
    if let Some(mode) = p.perf_mode
        && !acpi.set_perf_mode(mode)
    {
        failed.push(format!("{} mode", mode.name()));
    }
    let mode = p.perf_mode.or_else(|| acpi.perf_mode());
    if let Some(mode) = mode {
        for fan in [asus::Fan::Cpu, asus::Fan::Gpu, asus::Fan::Mid] {
            if let Some(curve) = p.curve(fan, mode)
                && !acpi.set_fan_curve(fan, &curve)
            {
                failed.push(format!("{} fan curve", fan.name()));
            }
        }
    }
    for &(dev, value) in &p.limits {
        if acpi.supported(dev) && !acpi.set(dev, value) {
            let name = asus::LIMITS.iter().find(|l| l.device == dev).map(|l| l.name).unwrap_or("A power limit");
            failed.push(name.to_string());
        }
    }
    if let Some(limit) = p.battery_limit
        && !acpi.set_battery_limit(limit)
    {
        failed.push("Battery limit".into());
    }
    if let Some(on) = p.overdrive
        && !acpi.set_overdrive(on)
    {
        failed.push("Panel overdrive".into());
    }
    failed
}

/// `volt --apply`: applies the saved profile and exits.
pub fn apply_main() -> i32 {
    let p = Profile::load();
    let mut ok = true;
    if let Ok(acpi) = asus::Acpi::open() {
        ok &= apply_laptop(&acpi, &p).is_empty();
    }
    if p.has_gpu_tuning()
        && let Ok(gpu) = nvml::Nvml::open()
    {
        ok &= gpu.set_offsets(p.nv_core_offset, p.nv_mem_offset).is_ok();
        if let Some(w) = p.nv_power_limit {
            ok &= gpu.set_power_limit(w).is_ok();
        }
    }
    if ok { 0 } else { 1 }
}

/// `volt --probe`: prints what Volt can read, changing nothing.
pub fn probe_main() -> i32 {
    use crate::hw::{display, driver, power};

    println!("Administrator: {}", elevate::is_admin());
    match asus::Acpi::open() {
        Ok(acpi) => {
            println!("ASUS ACPI: open");
            println!("  performance mode: {:?} (raw {})", acpi.perf_mode(), acpi.get(asus::dev::PERFORMANCE_MODE));
            println!(
                "  GPU mode: {:?} (eco {}, mux {})",
                acpi.gpu_mode(),
                acpi.get(asus::dev::GPU_ECO),
                acpi.get(asus::dev::GPU_MUX)
            );
            println!("  battery limit: {:?} (raw {})", acpi.battery_limit(), acpi.get(asus::dev::BATTERY_LIMIT));
            for fan in [asus::Fan::Cpu, asus::Fan::Gpu, asus::Fan::Mid] {
                println!("  {} fan: {:?} rpm (has {})", fan.name(), acpi.fan_rpm(fan), acpi.has_fan(fan));
            }
            println!(
                "  temps: CPU {:?} (raw {}), GPU {:?} (raw {})",
                acpi.temp(asus::dev::TEMP_CPU),
                acpi.get(asus::dev::TEMP_CPU),
                acpi.temp(asus::dev::TEMP_GPU),
                acpi.get(asus::dev::TEMP_GPU)
            );
            for mode in asus::PerfMode::ALL {
                for fan in [asus::Fan::Cpu, asus::Fan::Gpu] {
                    println!("  {} curve in {}: {:?}", fan.name(), mode.name(), acpi.fan_curve(fan, mode));
                }
            }
            for l in asus::LIMITS {
                println!("  {}: supported {} (raw {})", l.name, acpi.supported(l.device), acpi.get(l.device));
            }
            println!("  overdrive: {:?}", acpi.overdrive());
        }
        Err(e) => println!("ASUS ACPI: {e}"),
    }
    println!("Driver (registry): {:?}", driver::installed());
    println!("Display: {:?}", display::primary());
    println!("Power: {:?}", power::status());
    for s in background::services() {
        println!("Service {}: running {} start {:?}", s.known().name, s.running, s.start);
    }
    for p in background::processes() {
        println!("Process {} x{}: {} MB", p.name, p.count, p.memory_kb / 1024);
    }
    if std::env::args().any(|a| a == "--gpu") {
        match nvml::Nvml::open() {
            Ok(gpu) => {
                println!("NVML: {} driver {:?}", gpu.name(), gpu.driver_version());
                println!("  {:?}", gpu.telemetry());
                println!("  {:?}", gpu.tuning());
            }
            Err(e) => println!("NVML: {e}"),
        }
        match nvapi::read_all() {
            Ok(values) => {
                for (s, v) in nvapi::SETTINGS.iter().zip(values) {
                    println!("  {}: {:?} -> {:?}", s.name, v, s.choice_of(v).map(|i| s.choices[i].0));
                }
            }
            Err(e) => println!("NVAPI: {e}"),
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tasks_round_trip() {
        let tasks = [
            Task::GpuTuning { core: -15, mem: 200, power: Some(80) },
            Task::GpuTuning { core: 0, mem: 0, power: None },
            Task::Graphics(vec![(0x1057_EB71, Some(1)), (0x00A8_79CF, None)]),
            Task::Services(vec![("NvContainerLocalSystem".into(), background::Start::Disabled)]),
            Task::SignIn { on: true, user: "PC\\me".into() },
            Task::DisplayMode(DisplayMode::Optimus),
            Task::DisplayMode(DisplayMode::Automatic),
        ];
        for t in tasks {
            let args = t.to_args();
            assert_eq!(args[0], "--task");
            assert_eq!(Task::parse(&args[1..]).unwrap(), t);
        }
    }
}
