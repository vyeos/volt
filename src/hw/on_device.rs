//! Tests that read the real hardware, for running on an ASUS laptop with an
//! NVIDIA GPU before a release:
//!
//! ```text
//! cargo test --bins -- --ignored --test-threads 1
//! ```
//!
//! They only **read**: nothing here sets a mode, a curve, a limit or a
//! setting. They're ignored by default because CI has neither an ASUS
//! firmware nor an NVIDIA GPU. The NVML ones wake the GPU for a moment.
//! Each checks that the answers are plausible, not particular values, so
//! they pass on any ASUS laptop that has the device in question; one that
//! doesn't is skipped with a note rather than failed.

#![cfg(all(test, windows))]

use super::asus::{Acpi, Fan, GpuSwitch, LIMITS, PerfMode, dev};
use super::{autostart, background, display, driver, nvapi, nvml, power};

fn acpi() -> Option<Acpi> {
    match Acpi::open() {
        Ok(a) => Some(a),
        Err(e) => {
            eprintln!("skipped: {e}");
            None
        }
    }
}

#[test]
#[ignore = "reads the ASUS firmware"]
fn asus_temperatures_and_fans() {
    let Some(acpi) = acpi() else { return };
    let cpu = acpi.temp(dev::TEMP_CPU).expect("the CPU temperature");
    assert!((20..=105).contains(&cpu), "CPU at {cpu}°C");
    let rpm = acpi.fan_rpm(Fan::Cpu).expect("the CPU fan");
    assert!(rpm <= 12_000, "CPU fan at {rpm} rpm");
    for fan in [Fan::Gpu, Fan::Mid] {
        if acpi.has_fan(fan) {
            assert!(acpi.fan_rpm(fan).is_some(), "{} fan answers", fan.name());
        }
    }
}

#[test]
#[ignore = "reads the ASUS firmware"]
fn asus_fan_curves_are_sane() {
    let Some(acpi) = acpi() else { return };
    let mut read = 0;
    for fan in [Fan::Cpu, Fan::Gpu, Fan::Mid] {
        if !acpi.has_fan(fan) {
            continue;
        }
        for mode in PerfMode::ALL {
            let Some(curve) = acpi.fan_curve(fan, mode) else { continue };
            read += 1;
            assert_eq!(curve, curve.sanitized(), "{} fan in {}: temperatures rise, duties don't fall", fan.name(), mode.name());
            assert!(curve.temps.iter().all(|t| (20..=100).contains(t)), "{curve:?}");
            assert!(curve.duty.iter().all(|d| *d <= 100), "{curve:?}");
        }
    }
    if read == 0 {
        eprintln!("skipped: this laptop doesn't report fan curves");
    }
}

#[test]
#[ignore = "reads the ASUS firmware"]
fn asus_gpu_mode_and_limits() {
    let Some(acpi) = acpi() else { return };
    let Some(mode) = acpi.gpu_mode() else {
        eprintln!("skipped: no GPU mode on this laptop");
        return;
    };
    // Whatever it is, picking it again does nothing.
    assert!(GpuSwitch::plan(Some(mode), mode, false).steps.is_empty());
    for limit in LIMITS {
        if acpi.supported(limit.device) {
            assert!(limit.min <= limit.default && limit.default <= limit.max, "{}", limit.name);
        }
    }
    // Reading twice gives the same answer: calls don't disturb each other.
    assert_eq!(acpi.gpu_mode(), Some(mode));
    assert_eq!(acpi.overdrive(), acpi.overdrive());
}

#[test]
#[ignore = "wakes the NVIDIA GPU"]
fn nvml_telemetry_and_tuning() {
    let gpu = match nvml::Nvml::open() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("skipped: {e}");
            return;
        }
    };
    assert!(gpu.name().contains("NVIDIA"), "{}", gpu.name());
    let t = gpu.telemetry();
    let temp = t.temp_c.expect("the GPU temperature");
    assert!((15..=105).contains(&temp), "GPU at {temp}°C");
    assert!(t.vram_total_mb.is_some_and(|m| m >= 1024));
    assert!(t.limiter.is_some());
    let tuning = gpu.tuning();
    if let Some((min, def, max, cur)) = tuning.power {
        assert!(min <= def && def <= max && min <= cur && cur <= max, "{:?}", tuning.power);
    }
    if let (Some(off), Some((lo, hi))) = (tuning.core_offset, tuning.core_range) {
        assert!(lo <= off && off <= hi);
    }
    // The apps on the GPU: real process ids, each once.
    let pids = gpu.processes();
    let mut unique = pids.clone();
    unique.dedup();
    assert_eq!(pids, unique);
    assert!(!pids.contains(&0));
}

#[test]
#[ignore = "reads the NVIDIA driver's settings"]
fn nvapi_reads_every_setting() {
    let values = match nvapi::read_all() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("skipped: {e}");
            return;
        }
    };
    assert_eq!(values.len(), nvapi::SETTINGS.len());
}

#[test]
#[ignore = "reads the registry"]
fn driver_is_found() {
    let Some(installed) = driver::installed() else {
        eprintln!("skipped: no NVIDIA driver");
        return;
    };
    let version = installed.version.expect("a version");
    assert!(version.split('.').count() == 2 && version.len() >= 5, "{version}");
    assert!(installed.device_id != 0);
}

#[test]
#[ignore = "reads Windows"]
fn windows_readings() {
    let d = display::primary().expect("a primary display");
    assert!(d.rates.contains(&d.hz), "{d:?}");
    assert!(d.width >= 640 && d.height >= 480);
    let p = power::status();
    if let Some(pct) = p.battery_pct {
        assert!(pct <= 100);
    }
    // The services Volt knows are listed by their index into KNOWN.
    for s in background::services() {
        assert!(s.index < background::KNOWN.len());
    }
    assert!(!background::processes().is_empty() || background::services().is_empty());
    // Reading the Run key never fails, whatever it holds.
    let _ = autostart::at_sign_in();
    let _ = crate::hw::display_mode::read();
    assert_eq!(background::process_name(std::process::id()).map(|n| n.ends_with(".exe")), Some(true));
}
