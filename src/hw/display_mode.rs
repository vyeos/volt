//! NVIDIA's laptop display mode (NVIDIA App > System > Displays, or NVIDIA
//! Control Panel > Manage display mode): Automatic Select, NVIDIA GPU only,
//! or Optimus, on laptops with Advanced Optimus.
//!
//! NVIDIA publishes no way for another app to set it: NvAPI has no call for
//! it. What Volt does:
//!
//! - Reads it. The driver keeps it under
//!   `HKLM\SYSTEM\CurrentControlSet\Services\nvlddmkm\Parameters\Global\NvHybrid\Persistence\ACE`:
//!   `InternalMuxIsAutomaticMode` (1: Automatic Select) and `InternalMuxState`
//!   (which GPU it put the panel on: 1 the integrated one, 2 the NVIDIA one).
//! - Asks Windows which GPU drives the built-in panel now ([`panel_on_nvidia`]).
//!   `InternalMuxState` only says where the driver last put it, and can be
//!   out of date in Automatic Select.
//! - Switches between all three right away ([`set`]), through the driver's
//!   own control library, System32's `nvcpl.dll`, and the driver's service
//!   (NVIDIA Display Container LS). NVIDIA App isn't needed. The function is
//!   exported but not documented, `NvCplApiInternalTesting(&request)`, with
//!   `request` four u32s: `_, _, mux state (1 the integrated GPU, 2 the
//!   NVIDIA one), flags (1: the built-in panel, 2: automatic)`. It returns 0
//!   when the switch is done.
//!
//!   It works on the calling thread, with COM objects the library made on a
//!   single-threaded-apartment thread of its own, so called plainly it dies
//!   with `RPC_E_WRONG_THREAD`. [`set`] therefore has the library start COM
//!   multithreaded, by pointing its imports of `CoInitialize(Ex)` at Volt's.
//! - If a driver drops that function, uses NVIDIA App's `nvcpl.dll`, if it's
//!   installed: the calls its display plugin (`NvCplDisplayPlugin.dll`)
//!   makes, through NVIDIA App's service:
//!   - `NvCplApiGetInfo(23, 0, &status, &16)`: Dynamic Display Switching's
//!     status: `supported: u8, automatic: u8, _: u16, kmd_response: u32,
//!     mux_state: u32, sr_type: u32`.
//!   - `NvCplApiSetSetting(1, &0u64, 0x332, &request, 16)`: the request is
//!     `1u8, automatic: u8, _: u16, mux_state: u32`, then
//!     `NvCplApiExecute(0x10000, 0, -1)` applies it.
//! - With neither, gets "NVIDIA GPU only" from the laptop's own MUX:
//!   ASUS's Ultimate mode, through the firmware ([`super::asus`]), after a
//!   restart. Leaving Ultimate (Standard) hands the panel back to NVIDIA's
//!   setting, Automatic Select or Optimus, whichever it was.

use super::asus::GpuMode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayMode {
    /// Advanced Optimus switches the panel to the NVIDIA GPU for games.
    Automatic,
    /// The panel always runs from the NVIDIA GPU.
    NvidiaOnly,
    /// The panel always runs from the integrated GPU.
    Optimus,
}

impl DisplayMode {
    pub const ALL: [DisplayMode; 3] = [DisplayMode::Automatic, DisplayMode::NvidiaOnly, DisplayMode::Optimus];

    /// NVIDIA's own names.
    pub fn name(self) -> &'static str {
        match self {
            DisplayMode::Automatic => "Automatic Select",
            DisplayMode::NvidiaOnly => "NVIDIA GPU only",
            DisplayMode::Optimus => "Optimus",
        }
    }

    /// Shorter, for a tile.
    pub fn short(self) -> &'static str {
        match self {
            DisplayMode::Automatic => "Automatic",
            DisplayMode::NvidiaOnly => "NVIDIA only",
            DisplayMode::Optimus => "Optimus",
        }
    }
}

/// What the driver has saved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Saved {
    pub automatic: bool,
    /// Which GPU drives the panel now: Some(true) the NVIDIA one.
    pub on_nvidia: Option<bool>,
    /// Whether NVIDIA's own switch is there for Volt to use ([`set`]): the
    /// driver's, or NVIDIA App's.
    pub switchable: bool,
}

/// What it takes to get a display mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// A GPU mode, through the ASUS firmware (to or from Ultimate: after a restart).
    Gpu(GpuMode),
    /// NVIDIA's own setting, right away ([`set`]).
    Nvidia(DisplayMode),
}

/// Why Volt can't switch between NVIDIA's two modes when it finds no switch.
pub const NO_SWITCH: &str = "This NVIDIA driver has no display mode switch Volt can use. Update the driver, or \
     install NVIDIA App.";

/// The driver's function that switches, in System32's `nvcpl.dll`.
const DRIVER_SWITCH: &str = "NvCplApiInternalTesting";

fn driver_library() -> Option<std::path::PathBuf> {
    let root = std::env::var_os("SystemRoot")?;
    Some(std::path::Path::new(&root).join(r"System32\nvcpl.dll"))
}

/// Whether the driver's library has the switch. Looks for the name in the
/// file rather than loading it: it's large, and [`read`] runs every two
/// seconds in the window and the tray. Looks once a run.
fn driver_can_switch() -> bool {
    static FOUND: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FOUND.get_or_init(|| {
        let bytes = driver_library().and_then(|p| std::fs::read(p).ok()).unwrap_or_default();
        bytes.windows(DRIVER_SWITCH.len()).any(|w| w == DRIVER_SWITCH.as_bytes())
    })
}

/// NVIDIA App's copy of `nvcpl.dll`, if installed.
fn app_library() -> Option<std::path::PathBuf> {
    let root = std::env::var_os("ProgramW6432").or_else(|| std::env::var_os("ProgramFiles"))?;
    let path = std::path::Path::new(&root).join(r"NVIDIA Corporation\NVIDIA App\NvCpl\nvcpl.dll");
    path.is_file().then_some(path)
}

/// The mode in effect: Ultimate (the MUX) wins over what NVIDIA saved.
pub fn current(saved: Saved, gpu: Option<GpuMode>) -> DisplayMode {
    if gpu == Some(GpuMode::Ultimate) {
        DisplayMode::NvidiaOnly
    } else if saved.automatic {
        DisplayMode::Automatic
    } else if saved.on_nvidia == Some(true) {
        DisplayMode::NvidiaOnly
    } else {
        DisplayMode::Optimus
    }
}

/// How to get `want` from here: the step to take, or why Volt can't.
pub fn route(saved: Saved, gpu: Option<GpuMode>, want: DisplayMode) -> Result<Option<Step>, &'static str> {
    let now = current(saved, gpu);
    if now == want {
        return Ok(None);
    }
    let in_ultimate = gpu == Some(GpuMode::Ultimate);
    match want {
        // NVIDIA's own switch moves the panel right away;
        // it needs the NVIDIA GPU on.
        DisplayMode::NvidiaOnly if saved.switchable && gpu == Some(GpuMode::Eco) => {
            Err("The NVIDIA GPU is off in Eco. Pick Standard GPU mode first.")
        }
        DisplayMode::NvidiaOnly if saved.switchable => Ok(Some(Step::Nvidia(want))),
        // Without it, the laptop's MUX: Ultimate, after a restart.
        DisplayMode::NvidiaOnly if gpu.is_some() => Ok(Some(Step::Gpu(GpuMode::Ultimate))),
        DisplayMode::NvidiaOnly => Err("This laptop has no GPU switch Volt can reach."),
        // Leaving Ultimate gives the panel back to NVIDIA's own setting.
        DisplayMode::Automatic if in_ultimate && saved.automatic => Ok(Some(Step::Gpu(GpuMode::Standard))),
        DisplayMode::Optimus if in_ultimate && !saved.automatic => Ok(Some(Step::Gpu(GpuMode::Standard))),
        // NVIDIA's other mode, while the MUX holds the panel: one restart at a time.
        _ if in_ultimate => Err("Leave Ultimate first (Standard GPU mode, after a restart), then pick this."),
        _ if saved.switchable => Ok(Some(Step::Nvidia(want))),
        _ => Err(NO_SWITCH),
    }
}

/// What NVIDIA's request for `want` holds: (automatic, mux state). Optimus
/// keeps the panel on the integrated GPU; Automatic Select starts there too
/// and lets the driver move it for games; NVIDIA GPU only moves it to the
/// NVIDIA GPU and keeps it there.
fn request(want: DisplayMode) -> (u8, u32) {
    match want {
        DisplayMode::Automatic => (1, MUX_INTEGRATED),
        DisplayMode::Optimus => (0, MUX_INTEGRATED),
        DisplayMode::NvidiaOnly => (0, MUX_NVIDIA),
    }
}

/// Whether what the driver saved is `want`. Automatic Select may have the
/// panel on either GPU, so only the others say which.
fn took(saved: Saved, want: DisplayMode) -> bool {
    match want {
        DisplayMode::Automatic => saved.automatic,
        DisplayMode::Optimus => !saved.automatic && saved.on_nvidia != Some(true),
        DisplayMode::NvidiaOnly => !saved.automatic && saved.on_nvidia == Some(true),
    }
}

const MUX_INTEGRATED: u32 = 1;
const MUX_NVIDIA: u32 = 2;
const INFO_DDS_STATUS: u32 = 23;
const SETTING_DDS_STATE: u32 = 0x332;
const EXECUTE_APPLY: u32 = 0x10000;

/// The driver's request: the built-in panel, on the GPU `mux` names.
fn driver_request(want: DisplayMode) -> [u32; 4] {
    const BUILT_IN_PANEL: u32 = 1;
    const AUTOMATIC: u32 = 2;
    let (automatic, mux) = request(want);
    [16, 0, mux, BUILT_IN_PANEL | if automatic == 1 { AUTOMATIC } else { 0 }]
}

/// Switches NVIDIA's display mode right away and checks the driver took it.
/// Moving the panel to the other GPU takes several seconds. Loads NVIDIA's
/// library, and an error inside it can end the process, so it runs in a
/// short-lived copy of Volt ([`crate::tasks`]), not in the window or the tray.
#[cfg(windows)]
pub fn set(want: DisplayMode) -> anyhow::Result<()> {
    use anyhow::bail;

    if driver_can_switch() {
        set_by_driver(want)?;
    } else if let Some(path) = app_library() {
        set_by_app(want, &path)?;
    } else {
        bail!(NO_SWITCH);
    }
    // What the driver saved, as Volt reads it everywhere else. It writes it
    // a moment after applying.
    for _ in 0..20 {
        match read() {
            Some(saved) if took(saved, want) => return Ok(()),
            Some(_) => std::thread::sleep(std::time::Duration::from_millis(150)),
            None => bail!("Couldn't read the display mode back."),
        }
    }
    bail!("The driver kept its display mode. An app that holds the screen (some games and capture tools) can block the switch.")
}

/// Has NVIDIA's library start COM multithreaded, so what its own thread makes
/// also works on the thread that calls the switch.
#[cfg(windows)]
mod com {
    use std::ffi::c_void;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

    pub unsafe extern "system" fn initialize_ex(_reserved: *const c_void, _mode: u32) -> i32 {
        // SAFETY: no pointers passed; any thread may call it.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).0 }
    }

    pub unsafe extern "system" fn initialize(_reserved: *const c_void) -> i32 {
        // SAFETY: as above.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).0 }
    }
}

/// Through the driver's own library and service.
#[cfg(windows)]
fn set_by_driver(want: DisplayMode) -> anyhow::Result<()> {
    use anyhow::{Context as _, bail};

    type Switch = unsafe extern "system" fn(*mut u32) -> u32;

    let path = driver_library().context(NO_SWITCH)?;
    // Not unloaded: the library's own thread is still running in it.
    let lib = std::mem::ManuallyDrop::new(super::dll::Library::nvidia_at(&path)?);
    // SAFETY: the replacements have the signatures of what they replace; the
    // request is the four u32s the function reads and writes.
    let r = unsafe {
        com::initialize_ex(std::ptr::null(), 0);
        let replaced = lib.replace_import("CoInitializeEx", com::initialize_ex as *const _)?
            + lib.replace_import("CoInitialize", com::initialize as *const _)?;
        if replaced == 0 {
            bail!(NO_SWITCH);
        }
        let switch: Switch = lib.sym(DRIVER_SWITCH)?;
        switch(driver_request(want).as_mut_ptr())
    };
    if r != 0 {
        bail!(
            "The driver refused the display mode (error {r}). In Eco GPU mode the NVIDIA GPU is off: try Standard. \
             An app that holds the screen can also block it."
        );
    }
    Ok(())
}

/// Through NVIDIA App's library and service.
#[cfg(windows)]
fn set_by_app(want: DisplayMode, path: &std::path::Path) -> anyhow::Result<()> {
    use anyhow::bail;
    use std::ffi::c_void;

    type Init = unsafe extern "system" fn(usize, usize) -> u32;
    type GetInfo = unsafe extern "system" fn(u32, usize, *mut c_void, *mut u64) -> u32;
    type SetSetting = unsafe extern "system" fn(u32, *mut u64, u32, *const c_void, u64) -> u32;
    type Execute = unsafe extern "system" fn(u32, usize, i32) -> u32;

    let (automatic, mux) = request(want);
    let lib = super::dll::Library::nvidia_at(path)?;
    // SAFETY: the signatures NVIDIA App's display plugin calls them with.
    unsafe {
        let init: Init = lib.sym("NvCplApiInit")?;
        let get_info: GetInfo = lib.sym("NvCplApiGetInfo")?;
        let set_setting: SetSetting = lib.sym("NvCplApiSetSetting")?;
        let execute: Execute = lib.sym("NvCplApiExecute")?;

        let r = init(0, 0);
        if r != 0 {
            bail!(
                "NVIDIA's control library didn't start (error {r}). It needs NVIDIA App's service, NVIDIA \
                 LocalSystem Container: start it on the Background page."
            );
        }
        let mut status = [0u8; 16];
        let mut size = status.len() as u64;
        let r = get_info(INFO_DDS_STATUS, 0, status.as_mut_ptr().cast(), &mut size);
        if r != 0 || status[0] == 0 {
            bail!("The driver can't switch display modes now (error {r}). In Eco GPU mode the NVIDIA GPU is off: try Standard.");
        }

        let mut request = [0u8; 16];
        request[0] = 1;
        request[1] = automatic;
        request[4..8].copy_from_slice(&mux.to_le_bytes());
        let mut target = 0u64;
        let r = set_setting(1, &mut target, SETTING_DDS_STATE, request.as_ptr().cast(), request.len() as u64);
        if r != 0 {
            bail!("The driver refused the display mode (error {r}).");
        }
        let r = execute(EXECUTE_APPLY, 0, -1);
        if r != 0 {
            bail!("The driver didn't apply the display mode (error {r}).");
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn set(_want: DisplayMode) -> anyhow::Result<()> {
    anyhow::bail!("Needs Windows")
}

/// The laptop's two GPUs, short ("Radeon 880M", "RTX 5060"), to say which
/// one drives the screen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GpuNames {
    pub integrated: Option<String>,
    pub nvidia: Option<String>,
}

impl GpuNames {
    /// The GPU driving the screen, by [`Saved::on_nvidia`].
    pub fn driving(&self, on_nvidia: bool) -> Option<&str> {
        if on_nvidia { self.nvidia.as_deref() } else { self.integrated.as_deref() }
    }
}

/// Reads the names from the display adapters Windows has installed (the
/// display class's `DriverDesc`), which lists the NVIDIA GPU even while Eco
/// has it off.
#[cfg(windows)]
pub fn gpu_names() -> GpuNames {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::HSTRING;

    const CLASS: &str = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    let text = |key: &str, name: &str| -> Option<String> {
        let mut buf = [0u16; 512];
        let mut len = (buf.len() * 2) as u32;
        // SAFETY: the buffer and its byte length go together.
        let r = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                &HSTRING::from(key),
                &HSTRING::from(name),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr() as *mut _),
                Some(&mut len),
            )
        };
        r.is_ok().then(|| String::from_utf16_lossy(&buf[..(len as usize / 2).saturating_sub(1)]))
    };
    let mut names = GpuNames::default();
    for i in 0..32 {
        let key = format!(r"{CLASS}\{i:04}");
        let (Some(desc), Some(id)) = (text(&key, "DriverDesc"), text(&key, "MatchingDeviceId")) else { continue };
        let id = id.to_ascii_lowercase();
        if id.contains("ven_10de") {
            names.nvidia.get_or_insert(short_name(&desc));
        } else if id.contains("ven_1002") || id.contains("ven_8086") {
            names.integrated.get_or_insert(short_name(&desc));
        }
    }
    names
}

#[cfg(not(windows))]
pub fn gpu_names() -> GpuNames {
    GpuNames::default()
}

/// "AMD Radeon(TM) 880M Graphics" → "Radeon 880M",
/// "NVIDIA GeForce RTX 5060 Laptop GPU" → "RTX 5060".
pub fn short_name(full: &str) -> String {
    const DROP: [&str; 6] = ["amd", "nvidia", "geforce", "graphics", "laptop", "gpu"];
    let clean = full.replace("(TM)", "").replace("(tm)", "").replace("(R)", "").replace("(r)", "");
    let words: Vec<&str> = clean.split_whitespace().filter(|w| !DROP.contains(&w.to_ascii_lowercase().as_str())).collect();
    if words.is_empty() { full.trim().to_string() } else { words.join(" ") }
}

#[cfg(windows)]
pub fn read() -> Option<Saved> {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::core::HSTRING;

    const KEY: &str = r"SYSTEM\CurrentControlSet\Services\nvlddmkm\Parameters\Global\NvHybrid\Persistence\ACE";
    let dword = |name: &str| -> Option<u32> {
        let mut value = 0u32;
        let mut len = 4u32;
        // SAFETY: a u32 and its byte length.
        let r = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                &HSTRING::from(KEY),
                &HSTRING::from(name),
                RRF_RT_REG_DWORD,
                None,
                Some(&mut value as *mut u32 as *mut _),
                Some(&mut len),
            )
        };
        r.is_ok().then_some(value)
    };
    let automatic = dword("InternalMuxIsAutomaticMode")?;
    let saved = decode(automatic, dword("InternalMuxState"));
    Some(Saved {
        on_nvidia: panel_on_nvidia().or(saved.on_nvidia),
        switchable: driver_can_switch() || app_library().is_some(),
        ..saved
    })
}

/// Whether the built-in panel runs from the NVIDIA GPU now, from Windows'
/// active displays. `None` if none of them says it's built in: the lid is
/// closed, or the panel is on the NVIDIA GPU, which reports it as an ordinary
/// DisplayPort screen. What the driver saved is right then.
#[cfg(windows)]
fn panel_on_nvidia() -> Option<bool> {
    use windows::Win32::Devices::Display::{
        DISPLAYCONFIG_ADAPTER_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_ADAPTER_NAME, DISPLAYCONFIG_DEVICE_INFO_HEADER,
        DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS, DISPLAYCONFIG_PATH_INFO,
        DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
    };

    let (mut paths, mut modes) = (0u32, 0u32);
    // SAFETY: the buffers are as long as the counts say, and the request's
    // header gives its real size.
    unsafe {
        GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes).ok().ok()?;
        let mut path = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
        let mut mode = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
        QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut paths, path.as_mut_ptr(), &mut modes, mode.as_mut_ptr(), None)
            .ok()
            .ok()?;
        path.truncate(paths as usize);
        let built_in = path.iter().find(|p| {
            [
                DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL,
                DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED,
                DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS,
            ]
            .contains(&p.targetInfo.outputTechnology)
        })?;
        let mut name = DISPLAYCONFIG_ADAPTER_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_ADAPTER_NAME,
                size: size_of::<DISPLAYCONFIG_ADAPTER_NAME>() as u32,
                adapterId: built_in.sourceInfo.adapterId,
                id: 0,
            },
            ..Default::default()
        };
        if DisplayConfigGetDeviceInfo(&mut name.header) != 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&name.adapterDevicePath).to_ascii_uppercase().contains("VEN_10DE"))
    }
}

#[cfg(not(windows))]
pub fn read() -> Option<Saved> {
    None
}

fn decode(automatic: u32, state: Option<u32>) -> Saved {
    Saved {
        automatic: automatic != 0,
        on_nvidia: match state {
            Some(1) => Some(false),
            Some(2) => Some(true),
            _ => None,
        },
        switchable: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use DisplayMode::*;
    use GpuMode::*;

    const AUTO: Saved = Saved { automatic: true, on_nvidia: Some(false), switchable: true };
    const OPTIMUS: Saved = Saved { automatic: false, on_nvidia: Some(false), switchable: true };

    #[test]
    fn reads_the_driver() {
        // A G14 at the desktop: Automatic Select, panel on the Radeon.
        assert_eq!(decode(1, Some(1)), Saved { switchable: false, ..AUTO });
        assert_eq!(decode(0, Some(2)), Saved { automatic: false, on_nvidia: Some(true), switchable: false });
        assert_eq!(decode(0, None).on_nvidia, None);
    }

    #[test]
    fn requests() {
        // What NVIDIA App sends: Optimus is "not automatic, integrated GPU".
        assert_eq!(request(Automatic), (1, 1));
        assert_eq!(request(Optimus), (0, 1));
        assert_eq!(request(NvidiaOnly), (0, 2));
        // The same three, as the driver's own function takes them.
        assert_eq!(driver_request(Automatic)[2..], [1, 3]);
        assert_eq!(driver_request(Optimus)[2..], [1, 1]);
        assert_eq!(driver_request(NvidiaOnly)[2..], [2, 1]);
    }

    #[test]
    fn checks_what_took() {
        let on_nvidia = Saved { automatic: false, on_nvidia: Some(true), switchable: true };
        assert!(took(AUTO, Automatic));
        assert!(took(Saved { on_nvidia: Some(true), ..AUTO }, Automatic));
        assert!(took(OPTIMUS, Optimus) && !took(OPTIMUS, NvidiaOnly));
        assert!(took(on_nvidia, NvidiaOnly) && !took(on_nvidia, Optimus));
        assert!(!took(AUTO, Optimus) && !took(AUTO, NvidiaOnly));
    }

    #[test]
    fn short_gpu_names() {
        assert_eq!(short_name("AMD Radeon(TM) 880M Graphics"), "Radeon 880M");
        assert_eq!(short_name("NVIDIA GeForce RTX 5060 Laptop GPU"), "RTX 5060");
        assert_eq!(short_name("Intel(R) UHD Graphics"), "Intel UHD");
        assert_eq!(short_name("NVIDIA RTX 2000 Ada Generation Laptop GPU"), "RTX 2000 Ada Generation");
        assert_eq!(short_name("Graphics"), "Graphics");
        let names = GpuNames { integrated: Some("Radeon 880M".into()), nvidia: Some("RTX 5060".into()) };
        assert_eq!(names.driving(false), Some("Radeon 880M"));
        assert_eq!(names.driving(true), Some("RTX 5060"));
    }

    #[test]
    fn the_mode_in_effect() {
        assert_eq!(current(AUTO, Some(Standard)), Automatic);
        assert_eq!(current(AUTO, Some(Eco)), Automatic);
        assert_eq!(current(OPTIMUS, Some(Standard)), Optimus);
        assert_eq!(current(AUTO, Some(Ultimate)), NvidiaOnly);
        assert_eq!(current(Saved { automatic: false, on_nvidia: Some(true), switchable: false }, None), NvidiaOnly);
    }

    #[test]
    fn routes() {
        assert_eq!(route(AUTO, Some(Standard), Automatic), Ok(None));
        // NVIDIA GPU only: NVIDIA's switch, right away, with the NVIDIA GPU on.
        assert_eq!(route(AUTO, Some(Standard), NvidiaOnly), Ok(Some(Step::Nvidia(NvidiaOnly))));
        assert_eq!(route(OPTIMUS, None, NvidiaOnly), Ok(Some(Step::Nvidia(NvidiaOnly))));
        assert!(route(AUTO, Some(Eco), NvidiaOnly).is_err());
        assert_eq!(route(AUTO, Some(Ultimate), NvidiaOnly), Ok(None));
        // And back from it.
        let on_nvidia = Saved { automatic: false, on_nvidia: Some(true), switchable: true };
        assert_eq!(route(on_nvidia, Some(Standard), Optimus), Ok(Some(Step::Nvidia(Optimus))));
        assert_eq!(route(on_nvidia, Some(Standard), Automatic), Ok(Some(Step::Nvidia(Automatic))));
        // Without NVIDIA's switch: the MUX, after a restart.
        let bare = Saved { switchable: false, ..AUTO };
        assert_eq!(route(bare, Some(Standard), NvidiaOnly), Ok(Some(Step::Gpu(Ultimate))));
        assert_eq!(route(bare, Some(Eco), NvidiaOnly), Ok(Some(Step::Gpu(Ultimate))));
        // Out of Ultimate: back to NVIDIA's saved choice, and only to that.
        assert_eq!(route(AUTO, Some(Ultimate), Automatic), Ok(Some(Step::Gpu(Standard))));
        assert_eq!(route(OPTIMUS, Some(Ultimate), Optimus), Ok(Some(Step::Gpu(Standard))));
        assert!(route(AUTO, Some(Ultimate), Optimus).is_err());
        // Between NVIDIA's two: NVIDIA's own switch, in any GPU mode but Ultimate.
        assert_eq!(route(AUTO, Some(Standard), Optimus), Ok(Some(Step::Nvidia(Optimus))));
        assert_eq!(route(AUTO, Some(Eco), Optimus), Ok(Some(Step::Nvidia(Optimus))));
        assert_eq!(route(OPTIMUS, Some(Standard), Automatic), Ok(Some(Step::Nvidia(Automatic))));
        assert_eq!(route(AUTO, None, Optimus), Ok(Some(Step::Nvidia(Optimus))));
        // Without NVIDIA's switch, only NVIDIA's apps can.
        let bare = Saved { switchable: false, ..AUTO };
        assert_eq!(route(bare, Some(Standard), Optimus), Err(NO_SWITCH));
        // Neither NVIDIA's switch nor an ASUS MUX: nothing to reach it with.
        assert!(route(bare, None, NvidiaOnly).is_err());
    }
}
