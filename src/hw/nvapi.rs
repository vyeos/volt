//! NVAPI, `nvapi64.dll`: the driver's settings database (DRS), where NVIDIA
//! Control Panel keeps its "Manage 3D settings". Volt reads and writes the
//! base (global) profile, the one under "Global Settings".
//!
//! NVAPI hands out its functions through one export, `nvapi_QueryInterface`,
//! by id. The ids and the structure layouts are from NVIDIA's public SDK
//! (github.com/NVIDIA/nvapi: nvapi_interface.h, nvapi.h,
//! NvApiDriverSettings.h).
//!
//! Saving the database needs administrator rights on most systems; a save
//! that is refused for that reason comes back as [`NeedsAdmin`].

use std::ffi::{CStr, c_char, c_void};

use anyhow::{Context as _, Result, anyhow, bail};

use super::dll::Library;

type Status = i32;
type Handle = *mut c_void;

const OK: Status = 0;
const NO_GPU: Status = -6;
const INVALID_USER_PRIVILEGE: Status = -137;
const SETTING_NOT_FOUND: Status = -160;
const ACCESS_DENIED: Status = -175;

mod id {
    pub const INITIALIZE: u32 = 0x0150_E828;
    pub const UNLOAD: u32 = 0xD22B_DD7E;
    pub const GET_ERROR_MESSAGE: u32 = 0x6C2D_048C;
    pub const DRS_CREATE_SESSION: u32 = 0x0694_D52E;
    pub const DRS_DESTROY_SESSION: u32 = 0xDAD9_CFF8;
    pub const DRS_LOAD_SETTINGS: u32 = 0x375D_BD6B;
    pub const DRS_SAVE_SETTINGS: u32 = 0xFCBC_7E14;
    pub const DRS_GET_BASE_PROFILE: u32 = 0xDA84_66A0;
    pub const DRS_GET_SETTING: u32 = 0x73BF_8338;
    pub const DRS_SET_SETTING: u32 = 0x577D_D202;
    pub const DRS_RESTORE_PROFILE_DEFAULT_SETTING: u32 = 0x53F0_381E;
}

/// `NVDRS_SETTING_V1`, packed to 4 as in nvapi.h. Only DWORD settings are used,
/// so the value unions are kept as raw bytes.
#[repr(C, packed(4))]
struct DrsSetting {
    version: u32,
    name: [u16; 2048],
    setting_id: u32,
    setting_type: u32,
    location: u32,
    is_current_predefined: u32,
    is_predefined_valid: u32,
    predefined: [u8; 4100],
    current: [u8; 4100],
}

const DRS_SETTING_SIZE: usize = 12320;
const _: () = assert!(size_of::<DrsSetting>() == DRS_SETTING_SIZE);
/// `MAKE_NVAPI_VERSION(NVDRS_SETTING_V1, 1)`: the size, and the version in the high word.
const DRS_SETTING_VER: u32 = DRS_SETTING_SIZE as u32 | (1 << 16);
const DWORD_TYPE: u32 = 0;

impl DrsSetting {
    fn boxed() -> Box<DrsSetting> {
        // SAFETY: all-zero bytes are a valid DrsSetting (integers and byte arrays).
        let mut s: Box<DrsSetting> = unsafe { Box::new(std::mem::zeroed()) };
        s.version = DRS_SETTING_VER;
        s
    }

    fn current_u32(&self) -> u32 {
        u32::from_le_bytes([self.current[0], self.current[1], self.current[2], self.current[3]])
    }
}

type QueryInterface = unsafe extern "C" fn(u32) -> *mut c_void;

struct Api {
    _lib: Library,
    query: QueryInterface,
}

impl Api {
    fn load() -> Result<Api> {
        let lib = Library::system("nvapi64.dll").context("The NVIDIA driver isn't installed")?;
        // SAFETY: nvapi_QueryInterface takes an id and returns a function pointer or null.
        let query: QueryInterface = unsafe { lib.sym("nvapi_QueryInterface")? };
        Ok(Api { _lib: lib, query })
    }

    /// # Safety
    /// `T` must be the function's signature in nvapi.h.
    unsafe fn func<T: Copy>(&self, id: u32) -> Result<T> {
        // SAFETY: as promised by the caller.
        unsafe {
            let p = (self.query)(id);
            if p.is_null() {
                bail!("This driver's NVAPI lacks function {id:#010x}");
            }
            Ok(std::mem::transmute_copy(&p))
        }
    }

    fn message(&self, status: Status) -> String {
        // SAFETY: GetErrorMessage writes a short string into a 64-byte buffer.
        unsafe {
            let Ok(f) = self.func::<unsafe extern "C" fn(Status, *mut c_char) -> Status>(id::GET_ERROR_MESSAGE) else {
                return format!("NVAPI error {status}");
            };
            let mut buf = [0 as c_char; 64];
            if f(status, buf.as_mut_ptr()) == OK {
                CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()
            } else {
                format!("NVAPI error {status}")
            }
        }
    }
}

/// The save was refused because Volt isn't running as administrator.
#[derive(Debug)]
pub struct NeedsAdmin;

impl std::fmt::Display for NeedsAdmin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Saving NVIDIA settings needs administrator rights")
    }
}

impl std::error::Error for NeedsAdmin {}

/// An open DRS session with the settings loaded and the base profile picked.
pub struct Drs {
    api: Api,
    session: Handle,
    profile: Handle,
}

// SAFETY: used from one thread at a time; the handles are opaque ids.
unsafe impl Send for Drs {}

impl Drs {
    pub fn open() -> Result<Drs> {
        let api = Api::load()?;
        // SAFETY: each function is cast to its nvapi.h signature, and the
        // out-pointers are locals.
        unsafe {
            let init: unsafe extern "C" fn() -> Status = api.func(id::INITIALIZE)?;
            match init() {
                OK => {}
                NO_GPU => bail!("The NVIDIA GPU is off (Eco mode) or its driver isn't running"),
                s => bail!("Couldn't start NVAPI: {}", api.message(s)),
            }
            let create: unsafe extern "C" fn(*mut Handle) -> Status = api.func(id::DRS_CREATE_SESSION)?;
            let load: unsafe extern "C" fn(Handle) -> Status = api.func(id::DRS_LOAD_SETTINGS)?;
            let base: unsafe extern "C" fn(Handle, *mut Handle) -> Status = api.func(id::DRS_GET_BASE_PROFILE)?;

            let mut session = std::ptr::null_mut();
            let s = create(&mut session);
            if s != OK {
                bail!("Couldn't open the driver settings: {}", api.message(s));
            }
            let mut drs = Drs { api, session, profile: std::ptr::null_mut() };
            let s = load(session);
            if s != OK {
                bail!("Couldn't load the driver settings: {}", drs.api.message(s));
            }
            let mut profile = std::ptr::null_mut();
            let s = base(session, &mut profile);
            if s != OK {
                bail!("Couldn't find the global profile: {}", drs.api.message(s));
            }
            drs.profile = profile;
            Ok(drs)
        }
    }

    /// The setting's value in the global profile, or `None` when it is at the driver's default.
    pub fn get(&self, setting: u32) -> Result<Option<u32>> {
        let mut s = DrsSetting::boxed();
        // SAFETY: the setting buffer is the size its version says.
        unsafe {
            let get: unsafe extern "C" fn(Handle, Handle, u32, *mut DrsSetting) -> Status =
                self.api.func(id::DRS_GET_SETTING)?;
            match get(self.session, self.profile, setting, &mut *s) {
                OK if s.setting_type == DWORD_TYPE => Ok(Some(s.current_u32())),
                OK => Ok(None),
                SETTING_NOT_FOUND => Ok(None),
                st => bail!("Couldn't read setting {setting:#x}: {}", self.api.message(st)),
            }
        }
    }

    /// Sets a DWORD setting in the global profile (saved by [`Drs::save`]).
    pub fn set(&self, setting: u32, value: u32) -> Result<()> {
        let mut s = DrsSetting::boxed();
        s.setting_id = setting;
        s.setting_type = DWORD_TYPE;
        s.current[..4].copy_from_slice(&value.to_le_bytes());
        // SAFETY: as in `get`.
        unsafe {
            let set: unsafe extern "C" fn(Handle, Handle, *mut DrsSetting) -> Status =
                self.api.func(id::DRS_SET_SETTING)?;
            match set(self.session, self.profile, &mut *s) {
                OK => Ok(()),
                st => bail!("Couldn't change setting {setting:#x}: {}", self.api.message(st)),
            }
        }
    }

    /// Puts a setting back to the driver's default.
    pub fn restore(&self, setting: u32) -> Result<()> {
        // SAFETY: plain call with the session's handles.
        unsafe {
            let restore: unsafe extern "C" fn(Handle, Handle, u32) -> Status =
                self.api.func(id::DRS_RESTORE_PROFILE_DEFAULT_SETTING)?;
            match restore(self.session, self.profile, setting) {
                OK | SETTING_NOT_FOUND => Ok(()),
                st => bail!("Couldn't reset setting {setting:#x}: {}", self.api.message(st)),
            }
        }
    }

    /// Writes the changes to the driver's database.
    pub fn save(&self) -> Result<()> {
        // SAFETY: plain call with the session handle.
        unsafe {
            let save: unsafe extern "C" fn(Handle) -> Status = self.api.func(id::DRS_SAVE_SETTINGS)?;
            match save(self.session) {
                OK => Ok(()),
                INVALID_USER_PRIVILEGE | ACCESS_DENIED => Err(anyhow!(NeedsAdmin)),
                st => bail!("Couldn't save the driver settings: {}", self.api.message(st)),
            }
        }
    }

    /// Applies a batch of changes (`None` restores the default) and saves.
    pub fn apply(&self, changes: &[(u32, Option<u32>)]) -> Result<()> {
        for &(setting, value) in changes {
            match value {
                Some(v) => self.set(setting, v)?,
                None => self.restore(setting)?,
            }
        }
        self.save()
    }
}

impl Drop for Drs {
    fn drop(&mut self) {
        // SAFETY: paired with CreateSession and Initialize in `open`.
        unsafe {
            if let Ok(destroy) = self.api.func::<unsafe extern "C" fn(Handle) -> Status>(id::DRS_DESTROY_SESSION) {
                destroy(self.session);
            }
            if let Ok(unload) = self.api.func::<unsafe extern "C" fn() -> Status>(id::UNLOAD) {
                unload();
            }
        }
    }
}

/// One choice of a setting: its label and the value written.
/// `None` means "the driver's default" (the setting is reset, not written).
pub type Choice = (&'static str, Option<u32>);

/// A global 3D setting Volt shows.
pub struct Setting {
    pub id: u32,
    pub name: &'static str,
    pub about: &'static str,
    /// The value the driver uses when nothing is set, to mark the default choice.
    pub default: u32,
    pub choices: &'static [Choice],
}

impl Setting {
    /// Which choice a read value matches (`None` read means the default).
    pub fn choice_of(&self, value: Option<u32>) -> Option<usize> {
        let value = value.unwrap_or(self.default);
        self.choices.iter().position(|(_, v)| v.unwrap_or(self.default) == value)
    }
}

/// The settings on the Graphics page, in order. Values are from NvApiDriverSettings.h.
pub const SETTINGS: &[Setting] = &[
    Setting {
        id: 0x1057_EB71,
        name: "Power management mode",
        about: "How the GPU picks its clocks under load",
        default: 5,
        choices: &[("Optimal", None), ("Adaptive", Some(0)), ("Max performance", Some(1))],
    },
    Setting {
        id: 0x007B_A09E,
        name: "Low latency mode",
        about: "On queues one frame at most, so input reaches the screen sooner",
        default: 0,
        choices: &[("Off", None), ("On", Some(1))],
    },
    Setting {
        id: 0x00A8_79CF,
        name: "Vertical sync",
        about: "Fast sync lets the game run unlocked without tearing",
        default: 0x6092_5292,
        choices: &[
            ("Game decides", None),
            ("Off", Some(0x0841_6747)),
            ("On", Some(0x4781_4940)),
            ("Fast", Some(0x1888_8888)),
        ],
    },
    Setting {
        id: 0x1194_F158,
        name: "G-SYNC",
        about: "Variable refresh on displays that support it",
        default: 1,
        choices: &[("Off", Some(0)), ("Full screen", None), ("Full screen and windowed", Some(2))],
    },
    Setting {
        id: 0x1083_5002,
        name: "Max frame rate",
        about: "Caps every game's frame rate. Saves power and heat",
        default: 0,
        choices: &[
            ("Off", None),
            ("30", Some(30)),
            ("60", Some(60)),
            ("90", Some(90)),
            ("120", Some(120)),
            ("144", Some(144)),
            ("165", Some(165)),
            ("240", Some(240)),
        ],
    },
    Setting {
        id: 0x1083_5016,
        name: "Background max frame rate",
        about: "Caps a game while it isn't the window in front",
        default: 0,
        choices: &[("Off", None), ("20", Some(20)), ("30", Some(30)), ("60", Some(60))],
    },
    Setting {
        id: 0x1011_5C8C,
        name: "Battery max frame rate",
        about: "Battery Boost: caps games on battery to make it last",
        default: 0,
        choices: &[("Off", None), ("30", Some(30)), ("40", Some(40)), ("60", Some(60))],
    },
    Setting {
        id: 0x00CE_2691,
        name: "Texture filtering quality",
        about: "Trades texture sharpness for speed",
        default: 0,
        choices: &[
            ("High quality", Some(0xFFFF_FFF6)),
            ("Quality", None),
            ("Performance", Some(10)),
            ("High performance", Some(20)),
        ],
    },
    Setting {
        id: 0x20C1_221E,
        name: "Threaded optimization",
        about: "Spreads OpenGL driver work over more CPU cores",
        default: 0,
        choices: &[("Auto", None), ("On", Some(1)), ("Off", Some(2))],
    },
    Setting {
        id: 0x00AC_8497,
        name: "Shader cache size",
        about: "Disk space for compiled shaders, so games stutter less after the first run",
        default: 0x4000,
        choices: &[
            ("Default", None),
            ("5 GB", Some(5 * 1024)),
            ("10 GB", Some(10 * 1024)),
            ("100 GB", Some(100 * 1024)),
            ("Unlimited", Some(0xFFFF_FFFF)),
        ],
    },
    Setting {
        id: 0x20FD_D1F9,
        name: "Triple buffering",
        about: "OpenGL only. Smoother with V-Sync on, at a frame of latency",
        default: 0,
        choices: &[("Off", None), ("On", Some(1))],
    },
    Setting {
        id: 0x1074_C972,
        name: "FXAA",
        about: "Cheap anti-aliasing the driver adds to every game",
        default: 0,
        choices: &[("Off", None), ("On", Some(1))],
    },
];

/// Reads every setting on the page: `None` where the driver couldn't say.
pub fn read_all() -> Result<Vec<Option<u32>>> {
    let drs = Drs::open()?;
    SETTINGS.iter().map(|s| drs.get(s.id)).collect()
}

/// The ids and values a choice list writes: `(id, Some(value))` or `(id, None)` to reset.
pub fn changes(picks: &[(usize, usize)]) -> Vec<(u32, Option<u32>)> {
    picks
        .iter()
        .filter_map(|&(setting, choice)| {
            let s = SETTINGS.get(setting)?;
            Some((s.id, s.choices.get(choice)?.1))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setting_version() {
        assert_eq!(DRS_SETTING_VER, 0x0001_3020);
    }

    #[test]
    fn every_setting_marks_its_default() {
        for s in SETTINGS {
            assert!(s.choice_of(None).is_some(), "{} has no default choice", s.name);
            for (i, (_, v)) in s.choices.iter().enumerate() {
                assert_eq!(s.choice_of(*v), Some(i), "{}: choices must not repeat", s.name);
            }
        }
    }
}
