//! The NVIDIA Management Library, `nvml.dll`, which every NVIDIA driver
//! installs in System32. Loaded at run time, so Volt starts on machines
//! without an NVIDIA GPU.
//!
//! Reading anything through NVML wakes a sleeping laptop GPU (Optimus keeps it
//! powered off while nothing renders), so the viewer only polls while the GPU
//! page is on screen.
//!
//! Setting clock offsets or the power limit needs administrator rights: those
//! run in the elevated helper ([`super::elevate`]).

use std::ffi::{CStr, c_char, c_void};

use anyhow::{Context as _, Result, anyhow, bail};

use super::dll::Library;

type Ret = i32;
type Device = *mut c_void;

const SUCCESS: Ret = 0;
const INSUFFICIENT_SIZE: Ret = 7;
const NO_PERMISSION: Ret = 4;
const NOT_SUPPORTED: Ret = 3;

const TEMPERATURE_GPU: u32 = 0;
const CLOCK_GRAPHICS: u32 = 0;
const CLOCK_MEM: u32 = 2;

#[repr(C)]
#[derive(Default)]
struct Memory {
    total: u64,
    free: u64,
    used: u64,
}

/// `nvmlClockOffset_v1`: one clock's offset at one performance state.
#[repr(C)]
#[derive(Default)]
struct ClockOffset {
    version: u32,
    clock: u32,
    pstate: u32,
    offset: i32,
    min: i32,
    max: i32,
}

impl ClockOffset {
    /// P0, the state the GPU runs games in, which is where an offset matters.
    fn p0(clock: u32, offset: i32) -> ClockOffset {
        let version = size_of::<ClockOffset>() as u32 | (1 << 24);
        ClockOffset { version, clock, pstate: 0, offset, ..Default::default() }
    }
}

/// `nvmlProcessInfo_t` (v2 layout, as the `_v3` calls take it).
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ProcessInfo {
    pid: u32,
    used_memory: u64,
    gpu_instance: u32,
    compute_instance: u32,
}

#[repr(C)]
#[derive(Default)]
struct Utilization {
    gpu: u32,
    memory: u32,
}

/// Every NVML entry point Volt calls, resolved once.
struct Api {
    _lib: Library,
    init: unsafe extern "C" fn() -> Ret,
    shutdown: unsafe extern "C" fn() -> Ret,
    error_string: unsafe extern "C" fn(Ret) -> *const c_char,
    driver_version: unsafe extern "C" fn(*mut c_char, u32) -> Ret,
    count: unsafe extern "C" fn(*mut u32) -> Ret,
    by_index: unsafe extern "C" fn(u32, *mut Device) -> Ret,
    name: unsafe extern "C" fn(Device, *mut c_char, u32) -> Ret,
    temperature: unsafe extern "C" fn(Device, u32, *mut u32) -> Ret,
    clock: unsafe extern "C" fn(Device, u32, *mut u32) -> Ret,
    max_clock: unsafe extern "C" fn(Device, u32, *mut u32) -> Ret,
    power_usage: unsafe extern "C" fn(Device, *mut u32) -> Ret,
    enforced_limit: unsafe extern "C" fn(Device, *mut u32) -> Ret,
    limit_constraints: unsafe extern "C" fn(Device, *mut u32, *mut u32) -> Ret,
    default_limit: unsafe extern "C" fn(Device, *mut u32) -> Ret,
    utilization: unsafe extern "C" fn(Device, *mut Utilization) -> Ret,
    memory: unsafe extern "C" fn(Device, *mut Memory) -> Ret,
    pstate: unsafe extern "C" fn(Device, *mut i32) -> Ret,
    fan_speed: unsafe extern "C" fn(Device, *mut u32) -> Ret,
    throttle: Option<unsafe extern "C" fn(Device, *mut u64) -> Ret>,
    graphics_procs: Option<unsafe extern "C" fn(Device, *mut u32, *mut ProcessInfo) -> Ret>,
    compute_procs: Option<unsafe extern "C" fn(Device, *mut u32, *mut ProcessInfo) -> Ret>,
    // Drivers from 555 on: what Windows answers. The VF calls below it are
    // older and say "not supported" on Windows laptops.
    get_offsets: Option<unsafe extern "C" fn(Device, *mut ClockOffset) -> Ret>,
    set_offsets: Option<unsafe extern "C" fn(Device, *mut ClockOffset) -> Ret>,
    gpc_offset: Option<unsafe extern "C" fn(Device, *mut i32) -> Ret>,
    mem_offset: Option<unsafe extern "C" fn(Device, *mut i32) -> Ret>,
    gpc_range: Option<unsafe extern "C" fn(Device, *mut i32, *mut i32) -> Ret>,
    mem_range: Option<unsafe extern "C" fn(Device, *mut i32, *mut i32) -> Ret>,
    set_gpc_offset: Option<unsafe extern "C" fn(Device, i32) -> Ret>,
    set_mem_offset: Option<unsafe extern "C" fn(Device, i32) -> Ret>,
    set_limit: unsafe extern "C" fn(Device, u32) -> Ret,
}

impl Api {
    fn load() -> Result<Api> {
        let lib = Library::system("nvml.dll").context("The NVIDIA driver isn't installed")?;
        // SAFETY: each symbol is cast to the signature nvml.h gives it.
        unsafe {
            Ok(Api {
                init: lib.sym("nvmlInit_v2")?,
                shutdown: lib.sym("nvmlShutdown")?,
                error_string: lib.sym("nvmlErrorString")?,
                driver_version: lib.sym("nvmlSystemGetDriverVersion")?,
                count: lib.sym("nvmlDeviceGetCount_v2")?,
                by_index: lib.sym("nvmlDeviceGetHandleByIndex_v2")?,
                name: lib.sym("nvmlDeviceGetName")?,
                temperature: lib.sym("nvmlDeviceGetTemperature")?,
                clock: lib.sym("nvmlDeviceGetClockInfo")?,
                max_clock: lib.sym("nvmlDeviceGetMaxClockInfo")?,
                power_usage: lib.sym("nvmlDeviceGetPowerUsage")?,
                enforced_limit: lib.sym("nvmlDeviceGetEnforcedPowerLimit")?,
                limit_constraints: lib.sym("nvmlDeviceGetPowerManagementLimitConstraints")?,
                default_limit: lib.sym("nvmlDeviceGetPowerManagementDefaultLimit")?,
                utilization: lib.sym("nvmlDeviceGetUtilizationRates")?,
                memory: lib.sym("nvmlDeviceGetMemoryInfo")?,
                pstate: lib.sym("nvmlDeviceGetPerformanceState")?,
                fan_speed: lib.sym("nvmlDeviceGetFanSpeed")?,
                throttle: lib
                    .sym("nvmlDeviceGetCurrentClocksEventReasons")
                    .or_else(|_| lib.sym("nvmlDeviceGetCurrentClocksThrottleReasons"))
                    .ok(),
                graphics_procs: lib.sym("nvmlDeviceGetGraphicsRunningProcesses_v3").ok(),
                compute_procs: lib.sym("nvmlDeviceGetComputeRunningProcesses_v3").ok(),
                get_offsets: lib.sym("nvmlDeviceGetClockOffsets").ok(),
                set_offsets: lib.sym("nvmlDeviceSetClockOffsets").ok(),
                gpc_offset: lib.sym("nvmlDeviceGetGpcClkVfOffset").ok(),
                mem_offset: lib.sym("nvmlDeviceGetMemClkVfOffset").ok(),
                gpc_range: lib.sym("nvmlDeviceGetGpcClkMinMaxVfOffset").ok(),
                mem_range: lib.sym("nvmlDeviceGetMemClkMinMaxVfOffset").ok(),
                set_gpc_offset: lib.sym("nvmlDeviceSetGpcClkVfOffset").ok(),
                set_mem_offset: lib.sym("nvmlDeviceSetMemClkVfOffset").ok(),
                set_limit: lib.sym("nvmlDeviceSetPowerManagementLimit")?,
                _lib: lib,
            })
        }
    }

    fn error(&self, code: Ret) -> String {
        // SAFETY: nvmlErrorString returns a static C string for any code.
        unsafe {
            let p = (self.error_string)(code);
            if p.is_null() { format!("NVML error {code}") } else { CStr::from_ptr(p).to_string_lossy().into_owned() }
        }
    }

    fn check(&self, code: Ret, what: &str) -> Result<()> {
        match code {
            SUCCESS => Ok(()),
            NO_PERMISSION => bail!("{what}: Windows needs administrator rights for this"),
            NOT_SUPPORTED => bail!("{what}: this GPU doesn't support it"),
            _ => bail!("{what}: {}", self.error(code)),
        }
    }
}

/// An initialised NVML session on the first NVIDIA GPU.
pub struct Nvml {
    api: Api,
    device: Device,
}

// SAFETY: NVML is thread-safe; the handle is only an opaque id.
unsafe impl Send for Nvml {}

/// What the GPU is doing right now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Telemetry {
    pub temp_c: Option<u32>,
    pub core_mhz: Option<u32>,
    pub mem_mhz: Option<u32>,
    pub max_core_mhz: Option<u32>,
    pub max_mem_mhz: Option<u32>,
    pub power_w: Option<f32>,
    pub power_limit_w: Option<f32>,
    pub load_pct: Option<u32>,
    pub vram_used_mb: Option<u64>,
    pub vram_total_mb: Option<u64>,
    pub pstate: Option<i32>,
    pub fan_pct: Option<u32>,
    /// What is holding the clocks back, in a word or two.
    pub limiter: Option<&'static str>,
}

/// The tuning the GPU allows and what it's set to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tuning {
    pub core_offset: Option<i32>,
    pub core_range: Option<(i32, i32)>,
    pub mem_offset: Option<i32>,
    pub mem_range: Option<(i32, i32)>,
    /// Watts: (min, default, max, current).
    pub power: Option<(u32, u32, u32, u32)>,
}

impl Nvml {
    pub fn open() -> Result<Nvml> {
        let api = Api::load()?;
        // SAFETY: plain C calls with out-pointers to locals.
        unsafe {
            api.check((api.init)(), "Couldn't start NVML").map_err(|_| anyhow!("The NVIDIA GPU is off or not responding"))?;
            let mut count = 0;
            api.check((api.count)(&mut count), "Couldn't list GPUs")?;
            if count == 0 {
                (api.shutdown)();
                bail!("No NVIDIA GPU found");
            }
            let mut device = std::ptr::null_mut();
            if let Err(e) = api.check((api.by_index)(0, &mut device), "Couldn't open the GPU") {
                (api.shutdown)();
                return Err(e);
            }
            Ok(Nvml { api, device })
        }
    }

    pub fn name(&self) -> String {
        let mut buf = [0 as c_char; 96];
        // SAFETY: the buffer and its length go together.
        unsafe {
            if (self.api.name)(self.device, buf.as_mut_ptr(), buf.len() as u32) != SUCCESS {
                return "NVIDIA GPU".into();
            }
            CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()
        }
    }

    /// "621.47"
    pub fn driver_version(&self) -> Option<String> {
        let mut buf = [0 as c_char; 80];
        // SAFETY: the buffer and its length go together.
        unsafe {
            ((self.api.driver_version)(buf.as_mut_ptr(), buf.len() as u32) == SUCCESS)
                .then(|| CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned())
        }
    }

    pub fn telemetry(&self) -> Telemetry {
        let a = &self.api;
        let d = self.device;
        let u32_of = |f: &dyn Fn(*mut u32) -> Ret| {
            let mut v = 0u32;
            (f(&mut v) == SUCCESS).then_some(v)
        };
        // SAFETY: each call writes only to the out-pointer it's given.
        unsafe {
            let mut util = Utilization::default();
            let mut mem = Memory::default();
            let mut pstate = -1i32;
            let mut reasons = 0u64;
            let util_ok = (a.utilization)(d, &mut util) == SUCCESS;
            let mem_ok = (a.memory)(d, &mut mem) == SUCCESS;
            let pstate_ok = (a.pstate)(d, &mut pstate) == SUCCESS && pstate >= 0;
            let reasons_ok = a.throttle.is_some_and(|f| f(d, &mut reasons) == SUCCESS);
            // A laptop GPU sitting in a low power state with nothing to do
            // reports only the power cap, without the idle bit.
            if util_ok && util.gpu < 5 && pstate_ok && pstate >= 5 {
                reasons |= 0x01;
            }
            Telemetry {
                temp_c: u32_of(&|p| (a.temperature)(d, TEMPERATURE_GPU, p)),
                core_mhz: u32_of(&|p| (a.clock)(d, CLOCK_GRAPHICS, p)),
                mem_mhz: u32_of(&|p| (a.clock)(d, CLOCK_MEM, p)),
                max_core_mhz: u32_of(&|p| (a.max_clock)(d, CLOCK_GRAPHICS, p)),
                max_mem_mhz: u32_of(&|p| (a.max_clock)(d, CLOCK_MEM, p)),
                power_w: u32_of(&|p| (a.power_usage)(d, p)).map(|mw| mw as f32 / 1000.0),
                power_limit_w: u32_of(&|p| (a.enforced_limit)(d, p)).map(|mw| mw as f32 / 1000.0),
                load_pct: util_ok.then_some(util.gpu),
                vram_used_mb: mem_ok.then_some(mem.used / (1 << 20)),
                vram_total_mb: mem_ok.then_some(mem.total / (1 << 20)),
                pstate: pstate_ok.then_some(pstate),
                fan_pct: u32_of(&|p| (a.fan_speed)(d, p)),
                limiter: reasons_ok.then(|| limiter(reasons)).flatten(),
            }
        }
    }

    pub fn tuning(&self) -> Tuning {
        let a = &self.api;
        let d = self.device;
        // SAFETY: each call writes only to the out-pointers it's given.
        unsafe {
            // The current offset and its range for one clock, new call first.
            let read = |clock: u32,
                        get: Option<unsafe extern "C" fn(Device, *mut i32) -> Ret>,
                        range: Option<unsafe extern "C" fn(Device, *mut i32, *mut i32) -> Ret>| {
                if let Some(f) = a.get_offsets {
                    let mut info = ClockOffset::p0(clock, 0);
                    if f(d, &mut info) == SUCCESS && info.max > info.min {
                        return (Some(info.offset), Some((info.min, info.max)));
                    }
                }
                let mut v = 0;
                let offset = get.and_then(|f| (f(d, &mut v) == SUCCESS).then_some(v));
                let (mut lo, mut hi) = (0, 0);
                let range = range.and_then(|f| (f(d, &mut lo, &mut hi) == SUCCESS && hi > lo).then_some((lo, hi)));
                (offset, range)
            };
            let (core_offset, core_range) = read(CLOCK_GRAPHICS, a.gpc_offset, a.gpc_range);
            let (mem_offset, mem_range) = read(CLOCK_MEM, a.mem_offset, a.mem_range);
            let (mut min, mut max, mut def, mut cur) = (0u32, 0u32, 0u32, 0u32);
            let power = ((a.limit_constraints)(d, &mut min, &mut max) == SUCCESS
                && (a.default_limit)(d, &mut def) == SUCCESS
                && (a.enforced_limit)(d, &mut cur) == SUCCESS
                && max > min)
                .then_some((min / 1000, def / 1000, max / 1000, cur / 1000));
            Tuning { core_offset, core_range, mem_offset, mem_range, power }
        }
    }

    /// Sets the core and memory clock offsets, MHz. Needs administrator rights.
    pub fn set_offsets(&self, core: i32, mem: i32) -> Result<()> {
        let a = &self.api;
        // SAFETY: plain C calls on a valid device handle; `info` outlives them.
        unsafe {
            if let Some(set) = a.set_offsets {
                let mut info = ClockOffset::p0(CLOCK_GRAPHICS, core);
                let first = set(self.device, &mut info);
                if first != NOT_SUPPORTED {
                    a.check(first, "Couldn't set the core offset")?;
                    let mut info = ClockOffset::p0(CLOCK_MEM, mem);
                    return a.check(set(self.device, &mut info), "Couldn't set the memory offset");
                }
            }
            let set_gpc = a.set_gpc_offset.ok_or_else(|| anyhow!("This driver can't set clock offsets"))?;
            let set_mem = a.set_mem_offset.ok_or_else(|| anyhow!("This driver can't set clock offsets"))?;
            a.check(set_gpc(self.device, core), "Couldn't set the core offset")?;
            a.check(set_mem(self.device, mem), "Couldn't set the memory offset")?;
        }
        Ok(())
    }

    /// The process ids with work on the GPU (graphics or compute), each once.
    /// On Windows this includes the desktop compositor; see [`is_bystander`].
    pub fn processes(&self) -> Vec<u32> {
        let mut pids = Vec::new();
        for f in [self.api.graphics_procs, self.api.compute_procs].into_iter().flatten() {
            // SAFETY: NVML writes at most `count` entries into a buffer that long.
            unsafe {
                let mut count = 0u32;
                let first = f(self.device, &mut count, std::ptr::null_mut());
                if first != INSUFFICIENT_SIZE || count == 0 {
                    continue;
                }
                // Room for a few that start between the two calls.
                count += 8;
                let mut infos = vec![ProcessInfo::default(); count as usize];
                if f(self.device, &mut count, infos.as_mut_ptr()) == SUCCESS {
                    pids.extend(infos[..count.min(infos.len() as u32) as usize].iter().map(|p| p.pid));
                }
            }
        }
        pids.sort_unstable();
        pids.dedup();
        pids
    }

    /// Sets the board power limit, watts. Needs administrator rights.
    pub fn set_power_limit(&self, watts: u32) -> Result<()> {
        // SAFETY: a plain C call on a valid device handle.
        unsafe { self.api.check((self.api.set_limit)(self.device, watts * 1000), "Couldn't set the power limit") }
    }
}

impl Drop for Nvml {
    fn drop(&mut self) {
        // SAFETY: paired with the nvmlInit_v2 in open.
        unsafe {
            (self.api.shutdown)();
        }
    }
}

/// Processes that show up on the GPU without being something you'd close:
/// Windows' compositor and NVIDIA's own services. `name` is the exe's file name.
pub fn is_bystander(name: &str) -> bool {
    const BYSTANDERS: &[&str] = &["dwm.exe", "csrss.exe", "nvdisplay.container.exe", "nvcontainer.exe", "system"];
    BYSTANDERS.contains(&name.to_ascii_lowercase().as_str())
}

/// The most telling reason the clocks are held back, from NVML's bit field.
fn limiter(reasons: u64) -> Option<&'static str> {
    const ORDER: &[(u64, &str)] = &[
        (0x40, "Hardware thermal"),
        (0x80, "Power brake"),
        (0x08, "Hardware slowdown"),
        (0x20, "Thermal"),
        (0x04, "Power limit"),
        (0x100, "Display clock"),
        (0x02, "App clocks"),
        (0x01, "Idle"),
    ];
    if reasons == 0 {
        return Some("None");
    }
    // An idle GPU also reports the software power cap; idle is the real story.
    if reasons & 0x01 != 0 && reasons & !(0x01 | 0x04) == 0 {
        return Some("Idle");
    }
    ORDER.iter().find(|(bit, _)| reasons & bit != 0).map(|(_, name)| *name)
}

#[cfg(test)]
mod tests {
    use super::{ClockOffset, limiter};

    #[test]
    fn process_info_layout() {
        // nvml.h: unsigned int pid; unsigned long long usedGpuMemory; two unsigned ints.
        assert_eq!(std::mem::size_of::<super::ProcessInfo>(), 24);
    }

    #[test]
    fn bystanders() {
        assert!(super::is_bystander("dwm.exe"));
        assert!(super::is_bystander("NVDisplay.Container.exe"));
        assert!(!super::is_bystander("brave.exe"));
        assert!(!super::is_bystander("NVIDIA Overlay.exe"));
    }

    #[test]
    fn clock_offset_layout() {
        // nvml.h: NVML_STRUCT_VERSION(ClockOffset, 1) on a 24-byte struct.
        assert_eq!(ClockOffset::p0(2, 0).version, 0x0100_0018);
    }

    #[test]
    fn limiter_prefers_the_hard_limits() {
        assert_eq!(limiter(0), Some("None"));
        assert_eq!(limiter(0x01), Some("Idle"));
        assert_eq!(limiter(0x04 | 0x01), Some("Idle"));
        assert_eq!(limiter(0x04), Some("Power limit"));
        assert_eq!(limiter(0x40 | 0x04), Some("Hardware thermal"));
    }
}
