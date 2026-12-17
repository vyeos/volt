//! ASUS laptop controls through the ATK ACPI device, `\\.\ATKACPI`, which
//! the "ASUS System Control Interface" driver provides. It is the same
//! interface Armoury Crate and G-Helper use: a method id (`DSTS` to read a
//! device, `DEVS` to set one) and a device id, sent with `DeviceIoControl`.
//!
//! The device ids below are the firmware's, as G-Helper documents them
//! (github.com/seerge/g-helper, app/AsusACPI.cs). Nothing here needs
//! administrator rights.
//!
//! Reads come back as "status": for a plain device the value is the 32-bit
//! answer minus 0x10000, and a negative value means the laptop doesn't have
//! that device.

use std::sync::Mutex;

use anyhow::{Result, bail};

/// `DeviceIoControl` code the ATK driver answers on.
const CONTROL_CODE: u32 = 0x0022_240C;
/// Method ids, in little-endian ASCII.
const DSTS: u32 = 0x5354_5344; // "DSTS": read a device
const DEVS: u32 = 0x5356_4544; // "DEVS": set a device

/// Device ids.
pub mod dev {
    pub const PERFORMANCE_MODE: u32 = 0x0012_0075;
    pub const VIVOBOOK_MODE: u32 = 0x0011_0019;

    pub const GPU_ECO: u32 = 0x0009_0020;
    pub const GPU_MUX: u32 = 0x0009_0016;

    pub const BATTERY_LIMIT: u32 = 0x0012_0057;

    pub const CPU_FAN: u32 = 0x0011_0013;
    pub const GPU_FAN: u32 = 0x0011_0014;
    pub const MID_FAN: u32 = 0x0011_0031;
    pub const CPU_FAN_CURVE: u32 = 0x0011_0024;
    pub const GPU_FAN_CURVE: u32 = 0x0011_0025;
    pub const MID_FAN_CURVE: u32 = 0x0011_0032;

    pub const TEMP_CPU: u32 = 0x0012_0094;
    pub const TEMP_GPU: u32 = 0x0012_0097;

    /// CPU sustained power limit (SPL, PL1), watts.
    pub const PPT_SPL: u32 = 0x0012_00A3;
    /// CPU slow boost limit (sPPT, PL2), watts.
    pub const PPT_SPPT: u32 = 0x0012_00A0;
    /// CPU fast boost limit (fPPT), watts.
    pub const PPT_FPPT: u32 = 0x0012_00C1;
    /// NVIDIA Dynamic Boost on top of the base TGP, watts.
    pub const GPU_BOOST: u32 = 0x0012_00C0;
    /// NVIDIA temperature target, °C.
    pub const GPU_TEMP_TARGET: u32 = 0x0012_00C2;

    pub const PANEL_OVERDRIVE: u32 = 0x0005_0019;
}

/// The firmware's power profiles. The numbers are what `PERFORMANCE_MODE` takes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PerfMode {
    Silent,
    Balanced,
    Turbo,
}

impl PerfMode {
    pub const ALL: [PerfMode; 3] = [PerfMode::Silent, PerfMode::Balanced, PerfMode::Turbo];

    pub fn code(self) -> u32 {
        match self {
            PerfMode::Balanced => 0,
            PerfMode::Turbo => 1,
            PerfMode::Silent => 2,
        }
    }

    pub fn from_code(code: i32) -> Option<PerfMode> {
        match code {
            0 => Some(PerfMode::Balanced),
            1 => Some(PerfMode::Turbo),
            2 => Some(PerfMode::Silent),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            PerfMode::Silent => "Silent",
            PerfMode::Balanced => "Balanced",
            PerfMode::Turbo => "Turbo",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            PerfMode::Silent => "gauge-low",
            PerfMode::Balanced => "gauge-mid",
            PerfMode::Turbo => "gauge-high",
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            PerfMode::Silent => "silent",
            PerfMode::Balanced => "balanced",
            PerfMode::Turbo => "turbo",
        }
    }

    pub fn from_slug(slug: &str) -> Option<PerfMode> {
        PerfMode::ALL.into_iter().find(|m| m.slug() == slug)
    }

    /// The fan-curve tables are numbered differently: Balanced 0, Turbo 1, Silent 2
    /// as for the mode itself, but the curve read swaps Turbo and Silent.
    fn curve_table(self) -> u32 {
        match self {
            PerfMode::Balanced => 0,
            PerfMode::Turbo => 2,
            PerfMode::Silent => 1,
        }
    }
}

/// How the NVIDIA GPU is wired up.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GpuMode {
    /// The NVIDIA GPU is switched off.
    Eco,
    /// Optimus: the integrated GPU drives the panel, the NVIDIA GPU renders on demand.
    Standard,
    /// The MUX switch connects the panel straight to the NVIDIA GPU.
    Ultimate,
}

impl GpuMode {
    pub const ALL: [GpuMode; 3] = [GpuMode::Eco, GpuMode::Standard, GpuMode::Ultimate];

    pub fn name(self) -> &'static str {
        match self {
            GpuMode::Eco => "Eco",
            GpuMode::Standard => "Standard",
            GpuMode::Ultimate => "Ultimate",
        }
    }

    /// Reads the mode from the two flags: the MUX wins over Eco.
    pub fn from_flags(eco: i32, mux: i32) -> GpuMode {
        if mux == 0 {
            GpuMode::Ultimate
        } else if eco == 1 {
            GpuMode::Eco
        } else {
            GpuMode::Standard
        }
    }
}

/// The charge limits offered, in the window and the tray.
pub const BATTERY_LIMITS: [u8; 5] = [60, 70, 80, 90, 100];

/// One firmware call in a GPU mode change.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GpuStep {
    /// The NVIDIA GPU off (`true`) or on.
    Eco(bool),
    /// The MUX to the NVIDIA GPU (`true`) or back to the integrated one.
    Ultimate(bool),
}

/// How to get from one GPU mode to another, shared by the window and the tray
/// ([`super::gpu_mode`]).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct GpuSwitch {
    pub steps: Vec<GpuStep>,
    /// The MUX moves only as the laptop starts: the new mode waits for a restart.
    pub needs_restart: bool,
    /// The mode this ends in: the one asked for, except Eco from Ultimate,
    /// which gets to Standard first.
    pub lands: GpuMode,
}

impl GpuSwitch {
    /// The steps from `from` (None when it couldn't be read) to `to`. Empty
    /// when there's nothing to do. `started_ultimate`: the laptop started with
    /// the panel on the NVIDIA GPU, and it stays there until a restart.
    pub fn plan(from: Option<GpuMode>, to: GpuMode, started_ultimate: bool) -> GpuSwitch {
        use GpuStep::*;
        // The GPU can't be turned off while it drives the panel: that has to
        // wait until the restart has moved the panel off it.
        let lands = if to == GpuMode::Eco && started_ultimate { GpuMode::Standard } else { to };
        let steps = match (from, lands) {
            (Some(f), t) if f == t => vec![],
            // Turn the GPU on first, or the MUX has nothing to switch to.
            (Some(GpuMode::Eco), GpuMode::Ultimate) => vec![Eco(false), Ultimate(true)],
            (_, GpuMode::Ultimate) => vec![Ultimate(true)],
            (Some(GpuMode::Ultimate), GpuMode::Standard) => vec![Ultimate(false)],
            (Some(GpuMode::Ultimate), GpuMode::Eco) => vec![Ultimate(false), Eco(true)],
            (_, GpuMode::Eco) => vec![Eco(true)],
            (_, GpuMode::Standard) => vec![Eco(false)],
        };
        let needs_restart = !steps.is_empty() && (lands == GpuMode::Ultimate) != started_ultimate;
        GpuSwitch { steps, needs_restart, lands }
    }
}

/// A battery limit read: the percentage, or None when the firmware answers
/// something else (a status word on some models).
pub fn decode_battery_limit(v: i32) -> Option<u8> {
    (40..=100).contains(&v).then_some(v as u8)
}

/// A fan speed read: hundreds of rpm in the low word.
pub fn decode_fan_rpm(raw: i32) -> Option<u32> {
    let units = raw & 0xFFFF;
    if units > 120 || (units == 0 && raw < 0) {
        return None;
    }
    Some(units as u32 * 100)
}

/// A temperature read, °C, or None outside what a sensor could say.
pub fn decode_temp(v: i32) -> Option<u32> {
    (1..=120).contains(&v).then_some(v as u32)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Fan {
    #[default]
    Cpu,
    Gpu,
    Mid,
}

impl Fan {
    pub fn name(self) -> &'static str {
        match self {
            Fan::Cpu => "CPU",
            Fan::Gpu => "GPU",
            Fan::Mid => "Mid",
        }
    }

    fn speed_dev(self) -> u32 {
        match self {
            Fan::Cpu => dev::CPU_FAN,
            Fan::Gpu => dev::GPU_FAN,
            Fan::Mid => dev::MID_FAN,
        }
    }

    fn curve_dev(self) -> u32 {
        match self {
            Fan::Cpu => dev::CPU_FAN_CURVE,
            Fan::Gpu => dev::GPU_FAN_CURVE,
            Fan::Mid => dev::MID_FAN_CURVE,
        }
    }
}

/// A fan curve: eight points, each a temperature (°C) and a fan duty (%).
/// The firmware takes it as 16 bytes, the eight temperatures then the eight duties.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Curve {
    pub temps: [u8; 8],
    pub duty: [u8; 8],
}

impl Curve {
    /// Reads the firmware's layout. An all-zero answer means no curve.
    ///
    /// Silent tables end on 255 °C ("never"), which is read as 100 °C: the
    /// step is unreachable either way and the chart labels stay sensible.
    pub fn from_bytes(bytes: &[u8]) -> Option<Curve> {
        if bytes.len() < 16 || bytes[..16].iter().all(|&b| b == 0) {
            return None;
        }
        let mut curve = Curve { temps: [0; 8], duty: [0; 8] };
        curve.temps.copy_from_slice(&bytes[..8]);
        curve.duty.copy_from_slice(&bytes[8..16]);
        for t in &mut curve.temps {
            *t = (*t).min(100);
        }
        Some(curve.sanitized())
    }

    pub fn to_bytes(self) -> [u8; 16] {
        let mut out = [0u8; 16];
        out[..8].copy_from_slice(&self.temps);
        out[8..].copy_from_slice(&self.duty);
        out
    }

    /// Makes the curve safe to send: duties within 0-100 and never falling as
    /// the temperature rises, temperatures strictly rising.
    pub fn sanitized(&self) -> Curve {
        let mut c = *self;
        for i in 0..8 {
            c.duty[i] = c.duty[i].min(100);
            if i > 0 {
                c.duty[i] = c.duty[i].max(c.duty[i - 1]);
                if c.temps[i] <= c.temps[i - 1] {
                    c.temps[i] = c.temps[i - 1].saturating_add(1);
                }
            }
        }
        c
    }

    /// `30:0,40:10,...` for the settings file.
    pub fn to_text(self) -> String {
        (0..8).map(|i| format!("{}:{}", self.temps[i], self.duty[i])).collect::<Vec<_>>().join(",")
    }

    pub fn parse(text: &str) -> Option<Curve> {
        let mut curve = Curve { temps: [0; 8], duty: [0; 8] };
        let mut n = 0;
        for (i, point) in text.split(',').enumerate() {
            let (t, d) = point.trim().split_once(':')?;
            if i >= 8 {
                return None;
            }
            curve.temps[i] = t.trim().parse().ok()?;
            curve.duty[i] = d.trim().parse().ok()?;
            n += 1;
        }
        (n == 8).then(|| curve.sanitized())
    }
}

/// An open handle to the ATK device. Calls are serialized: the driver takes one at a time.
pub struct Acpi {
    handle: Mutex<RawHandle>,
}

struct RawHandle(isize);
// SAFETY: a file handle can be used from any thread; the mutex serializes the calls.
unsafe impl Send for RawHandle {}

impl Acpi {
    /// Opens the device. Fails on a laptop without the ASUS driver (or not an ASUS).
    #[cfg(windows)]
    pub fn open() -> Result<Acpi> {
        use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE};
        use windows::Win32::Storage::FileSystem::{
            CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        };
        use windows::core::w;

        // SAFETY: a constant path and no security attributes or template.
        let handle = unsafe {
            CreateFileW(
                w!(r"\\.\ATKACPI"),
                (GENERIC_READ | GENERIC_WRITE).0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
        };
        match handle {
            Ok(h) if !h.is_invalid() => Ok(Acpi { handle: Mutex::new(RawHandle(h.0 as isize)) }),
            _ => bail!("The ASUS System Control Interface isn't installed"),
        }
    }

    #[cfg(not(windows))]
    pub fn open() -> Result<Acpi> {
        bail!("ASUS controls need Windows")
    }

    /// One call: the method id, the argument length, the arguments; 16 bytes back.
    #[cfg(windows)]
    fn call(&self, method: u32, args: &[u8]) -> [u8; 16] {
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::IO::DeviceIoControl;

        let input = encode_call(method, args);
        // Buffer reads (fan curves) need room for more than their 16 bytes: with
        // exactly 16 the driver answers "insufficient buffer" and copies nothing.
        let mut out = [0u8; 32];
        let mut returned = 0u32;
        let guard = self.handle.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: the buffers outlive the call and their lengths are passed with them.
        //
        // The result is ignored: some calls report a failure yet fill the buffer.
        // An unanswered read leaves zeros, which read as "not supported".
        let _ = unsafe {
            DeviceIoControl(
                HANDLE(guard.0 as *mut _),
                CONTROL_CODE,
                Some(input.as_ptr() as *const _),
                input.len() as u32,
                Some(out.as_mut_ptr() as *mut _),
                out.len() as u32,
                Some(&mut returned),
                None,
            )
        };
        let mut first = [0u8; 16];
        first.copy_from_slice(&out[..16]);
        first
    }

    #[cfg(not(windows))]
    fn call(&self, _method: u32, _args: &[u8]) -> [u8; 16] {
        [0; 16]
    }

    /// Reads a device's status; negative when the laptop doesn't have it.
    pub fn get(&self, device: u32) -> i32 {
        let out = self.call(DSTS, &args(device, 0));
        i32::from_le_bytes([out[0], out[1], out[2], out[3]]).wrapping_sub(0x1_0000)
    }

    /// Reads a device that answers with a buffer (fan curves); `arg` picks a table.
    pub fn get_buffer(&self, device: u32, arg: u32) -> [u8; 16] {
        self.call(DSTS, &args(device, arg))
    }

    /// Sets a device to a value. True when the firmware says it took it.
    pub fn set(&self, device: u32, value: u32) -> bool {
        let out = self.call(DEVS, &args(device, value));
        i32::from_le_bytes([out[0], out[1], out[2], out[3]]) == 1
    }

    /// Sets a device that takes several bytes (a fan curve).
    pub fn set_bytes(&self, device: u32, params: &[u8]) -> bool {
        let mut a = Vec::with_capacity(4 + params.len());
        a.extend_from_slice(&device.to_le_bytes());
        a.extend_from_slice(params);
        let out = self.call(DEVS, &a);
        i32::from_le_bytes([out[0], out[1], out[2], out[3]]) == 1
    }

    pub fn supported(&self, device: u32) -> bool {
        self.get(device) >= 0
    }

    // Typed controls.

    /// The current power profile, where the firmware reports it. Most don't
    /// (a G14 answers 3 whatever the mode), so Volt remembers what it last set.
    pub fn perf_mode(&self) -> Option<PerfMode> {
        PerfMode::from_code(self.get(dev::PERFORMANCE_MODE))
    }

    pub fn set_perf_mode(&self, mode: PerfMode) -> bool {
        if self.supported(dev::PERFORMANCE_MODE) || !self.supported(dev::VIVOBOOK_MODE) {
            return self.set(dev::PERFORMANCE_MODE, mode.code());
        }
        // Vivobooks number Turbo and Silent the other way round.
        let vivo = match mode {
            PerfMode::Balanced => 0,
            PerfMode::Turbo => 2,
            PerfMode::Silent => 1,
        };
        self.set(dev::VIVOBOOK_MODE, vivo)
    }

    /// The GPU mode, or `None` on a laptop without a switchable NVIDIA GPU.
    pub fn gpu_mode(&self) -> Option<GpuMode> {
        let eco = self.get(dev::GPU_ECO);
        if eco < 0 {
            return None;
        }
        Some(GpuMode::from_flags(eco, self.get(dev::GPU_MUX)))
    }

    pub fn has_mux(&self) -> bool {
        self.supported(dev::GPU_MUX)
    }

    /// Turns the NVIDIA GPU off (Eco) or on (Standard). Apps using the GPU must
    /// be closed first, or the firmware refuses.
    pub fn set_eco(&self, eco: bool) -> bool {
        self.set(dev::GPU_ECO, eco as u32)
    }

    /// Sets the MUX: `true` for Ultimate (panel on the NVIDIA GPU). Takes effect after a restart.
    pub fn set_ultimate(&self, ultimate: bool) -> bool {
        self.set(dev::GPU_MUX, if ultimate { 0 } else { 1 })
    }

    /// Switches the GPU mode by [`GpuSwitch::plan`]. True when every step took.
    pub fn switch_gpu_mode(&self, switch: &GpuSwitch) -> bool {
        switch.steps.iter().all(|step| match *step {
            GpuStep::Eco(on) => self.set_eco(on),
            GpuStep::Ultimate(on) => self.set_ultimate(on),
        })
    }

    pub fn battery_limit(&self) -> Option<u8> {
        decode_battery_limit(self.get(dev::BATTERY_LIMIT))
    }

    pub fn set_battery_limit(&self, percent: u8) -> bool {
        self.set(dev::BATTERY_LIMIT, percent.clamp(40, 100) as u32)
    }

    /// A fan's speed in rpm, or `None` if there's no such fan.
    pub fn fan_rpm(&self, fan: Fan) -> Option<u32> {
        decode_fan_rpm(self.get(fan.speed_dev()))
    }

    pub fn has_fan(&self, fan: Fan) -> bool {
        fan == Fan::Cpu || self.supported(fan.speed_dev())
    }

    /// A temperature sensor in °C, where the firmware has it.
    pub fn temp(&self, device: u32) -> Option<u32> {
        decode_temp(self.get(device))
    }

    /// The firmware's curve for a fan in a power profile (what a reset returns to).
    pub fn fan_curve(&self, fan: Fan, mode: PerfMode) -> Option<Curve> {
        Curve::from_bytes(&self.get_buffer(fan.curve_dev(), mode.curve_table()))
    }

    /// Sends a custom curve. It lasts until the power profile changes.
    pub fn set_fan_curve(&self, fan: Fan, curve: &Curve) -> bool {
        self.set_bytes(fan.curve_dev(), &curve.sanitized().to_bytes())
    }

    pub fn overdrive(&self) -> Option<bool> {
        let v = self.get(dev::PANEL_OVERDRIVE);
        (v >= 0).then_some(v == 1)
    }

    pub fn set_overdrive(&self, on: bool) -> bool {
        self.set(dev::PANEL_OVERDRIVE, on as u32)
    }
}

impl Drop for Acpi {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            let h = self.handle.lock().unwrap_or_else(|e| e.into_inner());
            // SAFETY: the handle came from CreateFileW and is closed once.
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(windows::Win32::Foundation::HANDLE(h.0 as *mut _));
            }
        }
    }
}

/// Eight bytes of arguments: the device id, then a value.
fn args(device: u32, value: u32) -> [u8; 8] {
    let mut a = [0u8; 8];
    a[..4].copy_from_slice(&device.to_le_bytes());
    a[4..].copy_from_slice(&value.to_le_bytes());
    a
}

/// The buffer the driver reads: method id, argument length, arguments.
fn encode_call(method: u32, args: &[u8]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(8 + args.len());
    buf.extend_from_slice(&method.to_le_bytes());
    buf.extend_from_slice(&(args.len() as u32).to_le_bytes());
    buf.extend_from_slice(args);
    buf
}

/// A power limit the firmware takes, with the range offered for it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Limit {
    pub device: u32,
    pub name: &'static str,
    pub unit: &'static str,
    pub min: u32,
    pub max: u32,
    pub step: u32,
    /// What it's set to when the user hasn't chosen.
    pub default: u32,
}

/// The limits Volt offers, in the order shown. Ranges follow G-Helper's for
/// AMD Zephyrus models; the firmware clamps anything outside its own range.
pub const LIMITS: &[Limit] = &[
    Limit { device: dev::PPT_SPL, name: "CPU sustained (SPL)", unit: "W", min: 5, max: 150, step: 5, default: 80 },
    Limit { device: dev::PPT_SPPT, name: "CPU slow boost (sPPT)", unit: "W", min: 5, max: 150, step: 5, default: 80 },
    Limit { device: dev::PPT_FPPT, name: "CPU fast boost (fPPT)", unit: "W", min: 5, max: 150, step: 5, default: 80 },
    Limit { device: dev::GPU_BOOST, name: "GPU Dynamic Boost", unit: "W", min: 5, max: 25, step: 5, default: 25 },
    Limit { device: dev::GPU_TEMP_TARGET, name: "GPU temperature target", unit: "°C", min: 75, max: 87, step: 1, default: 87 },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn call_layout() {
        let buf = encode_call(DEVS, &args(dev::BATTERY_LIMIT, 80));
        assert_eq!(&buf[..4], b"DEVS");
        assert_eq!(&buf[4..8], &8u32.to_le_bytes());
        assert_eq!(&buf[8..12], &dev::BATTERY_LIMIT.to_le_bytes());
        assert_eq!(&buf[12..16], &80u32.to_le_bytes());
        assert_eq!(&DSTS.to_le_bytes(), b"DSTS");
    }

    #[test]
    fn gpu_mode_flags() {
        assert_eq!(GpuMode::from_flags(1, 1), GpuMode::Eco);
        assert_eq!(GpuMode::from_flags(0, 1), GpuMode::Standard);
        assert_eq!(GpuMode::from_flags(0, 0), GpuMode::Ultimate);
        assert_eq!(GpuMode::from_flags(1, 0), GpuMode::Ultimate);
        // No MUX on the laptop: the read is negative.
        assert_eq!(GpuMode::from_flags(0, -2), GpuMode::Standard);
    }

    #[test]
    fn curve_round_trip() {
        let bytes = [30, 40, 50, 60, 70, 80, 90, 100, 0, 5, 10, 20, 35, 55, 65, 65];
        let curve = Curve::from_bytes(&bytes).unwrap();
        assert_eq!(curve.to_bytes(), bytes);
        assert_eq!(Curve::parse(&curve.to_text()), Some(curve));
        assert!(Curve::from_bytes(&[0; 16]).is_none());
    }

    #[test]
    fn curve_reads_silent_table() {
        // A G14's CPU fan in Silent: the last step is at 255 °C.
        let bytes = [0x2B, 0x44, 0x46, 0x48, 0x4A, 0x4C, 0x4E, 0xFF, 1, 6, 8, 13, 18, 22, 32, 32];
        let curve = Curve::from_bytes(&bytes).unwrap();
        assert_eq!(curve.temps, [43, 68, 70, 72, 74, 76, 78, 100]);
        assert_eq!(curve.duty[7], 32);
    }

    #[test]
    fn curve_sanitizes() {
        let c = Curve { temps: [30, 30, 50, 60, 70, 80, 90, 100], duty: [10, 5, 120, 20, 30, 40, 50, 60] }.sanitized();
        assert_eq!(c.temps[1], 31);
        assert_eq!(c.duty[1], 10);
        assert_eq!(c.duty[2], 100);
        assert_eq!(c.duty[3], 100);
    }

    #[test]
    fn gpu_switch_plans() {
        use GpuMode::*;
        use GpuStep as S;
        let plan = |from, to, started| {
            let p = GpuSwitch::plan(from, to, started);
            (p.steps, p.needs_restart, p.lands)
        };
        assert_eq!(plan(Some(Standard), Standard, false), (vec![], false, Standard));
        assert_eq!(plan(Some(Standard), Eco, false), (vec![S::Eco(true)], false, Eco));
        assert_eq!(plan(Some(Eco), Standard, false), (vec![S::Eco(false)], false, Standard));
        assert_eq!(plan(Some(Standard), Ultimate, false), (vec![S::Ultimate(true)], true, Ultimate));
        assert_eq!(plan(Some(Eco), Ultimate, false), (vec![S::Eco(false), S::Ultimate(true)], true, Ultimate));
        assert_eq!(plan(Some(Ultimate), Standard, true), (vec![S::Ultimate(false)], true, Standard));
        // Never the GPU off while it drives the panel: Standard first.
        assert_eq!(plan(Some(Ultimate), Eco, true), (vec![S::Ultimate(false)], true, Standard));
        assert_eq!(plan(Some(Standard), Eco, true), (vec![], false, Standard));
        // Unknown start: do the one step that reaches the mode.
        assert_eq!(plan(None, Eco, false).0, vec![S::Eco(true)]);
        assert_eq!(plan(None, Ultimate, false).0, vec![S::Ultimate(true)]);
        for from in [None, Some(Eco), Some(Standard), Some(Ultimate)] {
            for to in GpuMode::ALL {
                assert!(!plan(from, to, true).0.contains(&S::Eco(true)));
            }
        }
    }

    #[test]
    fn decodes_reads() {
        // A G14's answers, as `get` returns them (minus 0x10000).
        assert_eq!(decode_fan_rpm(0x0019), Some(2500));
        assert_eq!(decode_fan_rpm(0), Some(0));
        assert_eq!(decode_fan_rpm(-2), None);
        assert_eq!(decode_fan_rpm(0x00FF), None);
        assert_eq!(decode_temp(52), Some(52));
        assert_eq!(decode_temp(-65536), None);
        assert_eq!(decode_temp(0), None);
        assert_eq!(decode_battery_limit(80), Some(80));
        assert_eq!(decode_battery_limit(25_690_112), None);
        assert_eq!(decode_battery_limit(-1), None);
        // The firmware's answer to a read it doesn't know.
        assert!(PerfMode::from_code(3).is_none());
    }

    #[test]
    fn modes_round_trip() {
        for m in PerfMode::ALL {
            assert_eq!(PerfMode::from_code(m.code() as i32), Some(m));
            assert_eq!(PerfMode::from_slug(m.slug()), Some(m));
        }
    }
}
