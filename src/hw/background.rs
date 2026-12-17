//! What NVIDIA and ASUS keep running in the background: their services, and
//! every process of theirs with the memory it holds. Services can be stopped
//! and kept from starting again; that runs as administrator
//! ([`crate::tasks`]), through the system's `sc` tool.

use anyhow::{Result, bail};

use super::net::system_tool;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Vendor {
    Nvidia,
    Asus,
}

impl Vendor {
    pub fn name(self) -> &'static str {
        match self {
            Vendor::Nvidia => "NVIDIA",
            Vendor::Asus => "ASUS",
        }
    }
}

/// A service Volt knows, with what it is for.
pub struct Known {
    pub name: &'static str,
    pub vendor: Vendor,
    pub about: &'static str,
    /// Leave it running: something you'd miss stops working without it.
    pub keep: bool,
}

pub const KNOWN: &[Known] = &[
    Known {
        name: "NVDisplay.ContainerLocalSystem",
        vendor: Vendor::Nvidia,
        about: "The driver's display features, NVIDIA Control Panel, and Volt's display mode switch",
        keep: true,
    },
    Known {
        name: "NvContainerLocalSystem",
        vendor: Vendor::Nvidia,
        about: "NVIDIA App's service: its overlay, recording and settings. Only if you use NVIDIA App",
        keep: false,
    },
    Known { name: "FvSvc", vendor: Vendor::Nvidia, about: "FrameView: performance stats for NVIDIA's overlay", keep: false },
    Known {
        name: "NvBroadcast.ContainerLocalSystem",
        vendor: Vendor::Nvidia,
        about: "NVIDIA Broadcast. Only if you use it",
        keep: false,
    },
    Known {
        name: "ArmouryCrateControlInterface",
        vendor: Vendor::Asus,
        about: "Armoury Crate's link to the hardware. Volt talks to it directly",
        keep: false,
    },
    Known { name: "ArmouryCrateService", vendor: Vendor::Asus, about: "Armoury Crate", keep: false },
    Known { name: "ArmouryCrateSEService", vendor: Vendor::Asus, about: "Armoury Crate SE", keep: false },
    Known { name: "LightingService", vendor: Vendor::Asus, about: "Aura lighting effects", keep: false },
    Known { name: "AsHidService", vendor: Vendor::Asus, about: "ASUS HID service for Armoury Crate", keep: false },
    Known {
        name: "ASUSOptimization",
        vendor: Vendor::Asus,
        about: "Some Fn keys and their on-screen messages need it",
        keep: true,
    },
    Known { name: "AsusAppService", vendor: Vendor::Asus, about: "MyASUS and Armoury Crate's app service", keep: false },
    Known { name: "ASUSLinkNear", vendor: Vendor::Asus, about: "MyASUS phone link", keep: false },
    Known { name: "ASUSLinkRemote", vendor: Vendor::Asus, about: "MyASUS phone link", keep: false },
    Known { name: "ASUSSoftwareManager", vendor: Vendor::Asus, about: "ASUS app updates", keep: false },
    Known { name: "ASUSLiveUpdateAgent", vendor: Vendor::Asus, about: "ASUS firmware and app updates", keep: false },
    Known { name: "ASUSSwitch", vendor: Vendor::Asus, about: "MyASUS Switch and Recovery", keep: false },
    Known { name: "ASUSSystemAnalysis", vendor: Vendor::Asus, about: "MyASUS diagnostics", keep: false },
    Known { name: "ASUSSystemDiagnosis", vendor: Vendor::Asus, about: "MyASUS diagnostics", keep: false },
    Known { name: "ASUSXGMobileService", vendor: Vendor::Asus, about: "XG Mobile external GPU", keep: false },
    Known { name: "AsusCertService", vendor: Vendor::Asus, about: "Certificates for ASUS apps", keep: false },
    Known { name: "AsusPTPService", vendor: Vendor::Asus, about: "The precision touchpad", keep: true },
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Start {
    Automatic,
    Manual,
    Disabled,
}

impl Start {
    pub const ALL: [Start; 3] = [Start::Automatic, Start::Manual, Start::Disabled];

    pub fn name(self) -> &'static str {
        match self {
            Start::Automatic => "Automatic",
            Start::Manual => "Manual",
            Start::Disabled => "Disabled",
        }
    }

    /// The word `sc config start=` takes, and Volt's task arguments use.
    pub fn sc(self) -> &'static str {
        match self {
            Start::Automatic => "auto",
            Start::Manual => "demand",
            Start::Disabled => "disabled",
        }
    }

    pub fn from_sc(word: &str) -> Option<Start> {
        Start::ALL.into_iter().find(|s| s.sc() == word)
    }
}

/// An installed service and its state.
#[derive(Clone, Debug, PartialEq)]
pub struct Service {
    pub index: usize,
    pub display: String,
    pub running: bool,
    pub start: Option<Start>,
}

impl Service {
    pub fn known(&self) -> &'static Known {
        &KNOWN[self.index]
    }
}

/// The known services that are installed.
#[cfg(windows)]
pub fn services() -> Vec<Service> {
    use windows::Win32::System::Services::{
        CloseServiceHandle, OpenSCManagerW, OpenServiceW, QUERY_SERVICE_CONFIGW, QueryServiceConfigW,
        QueryServiceStatus, SC_MANAGER_CONNECT, SERVICE_AUTO_START, SERVICE_DEMAND_START, SERVICE_DISABLED,
        SERVICE_QUERY_CONFIG, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_STATUS,
    };
    use windows::core::HSTRING;

    let mut out = Vec::new();
    // SAFETY: handles are closed on every path; buffers are sized as passed.
    unsafe {
        let Ok(scm) = OpenSCManagerW(None, None, SC_MANAGER_CONNECT) else { return out };
        for (index, known) in KNOWN.iter().enumerate() {
            let Ok(svc) = OpenServiceW(scm, &HSTRING::from(known.name), SERVICE_QUERY_STATUS | SERVICE_QUERY_CONFIG)
            else {
                continue;
            };
            let mut status = SERVICE_STATUS::default();
            let running = QueryServiceStatus(svc, &mut status).is_ok() && status.dwCurrentState == SERVICE_RUNNING;

            let mut buf = vec![0u64; 1024];
            let mut needed = 0u32;
            let config = buf.as_mut_ptr() as *mut QUERY_SERVICE_CONFIGW;
            let (start, display) = if QueryServiceConfigW(svc, Some(config), (buf.len() * 8) as u32, &mut needed).is_ok() {
                let c = &*config;
                let start = match c.dwStartType {
                    SERVICE_AUTO_START => Some(Start::Automatic),
                    SERVICE_DEMAND_START => Some(Start::Manual),
                    SERVICE_DISABLED => Some(Start::Disabled),
                    _ => None,
                };
                let display = c.lpDisplayName.to_string().unwrap_or_default();
                (start, display)
            } else {
                (None, String::new())
            };
            let _ = CloseServiceHandle(svc);
            out.push(Service {
                index,
                display: if display.is_empty() { known.name.to_string() } else { display },
                running,
                start,
            });
        }
        let _ = CloseServiceHandle(scm);
    }
    out
}

#[cfg(not(windows))]
pub fn services() -> Vec<Service> {
    Vec::new()
}

/// Sets how a service starts and stops or starts it to match. Needs
/// administrator rights; only names in [`KNOWN`] are accepted.
pub fn set_service(name: &str, start: Start) -> Result<()> {
    if !KNOWN.iter().any(|k| k.name == name) {
        bail!("{name} isn't a service Volt manages");
    }
    let config = system_tool("sc").args(["config", name, "start=", start.sc()]).output()?;
    if !config.status.success() {
        bail!("Couldn't change {name}: {}", first_line(&config.stdout));
    }
    let verb = if start == Start::Automatic { "start" } else { "stop" };
    // Already stopped or running is fine.
    let _ = system_tool("sc").args([verb, name]).output();
    Ok(())
}

fn first_line(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_string()
}

/// A running process of NVIDIA's or ASUS's.
#[derive(Clone, Debug, PartialEq)]
pub struct Process {
    pub name: String,
    pub vendor: Vendor,
    pub count: usize,
    pub memory_kb: u64,
}

fn vendor_of(name: &str) -> Option<Vendor> {
    // By name, not by "nv" alone: nvim (Neovim) and nvda (the screen reader)
    // aren't NVIDIA's.
    const NVIDIA: &[&str] = &[
        "nvapp", "nvbackend", "nvbroadcast", "nvcontainer", "nvcpl", "nvcplui", "nvdisplay", "nvfbc", "nvfvsdksvc",
        "nvgwls", "nvnode", "nvoawrapper", "nvpcf", "nvrla", "nvsmartmax", "nvsphelper", "nvstream", "nvtelemetry",
        "nvtray", "nvvsvc", "nvwmi", "nvxdsync",
    ];
    let n = name.to_ascii_lowercase();
    if n.contains("nvidia") || NVIDIA.iter().any(|known| n.starts_with(known)) {
        Some(Vendor::Nvidia)
    } else if n.starts_with("asus")
        || n.starts_with("armoury")
        || n == "lightingservice.exe"
        || n == "ashidservice.exe"
    {
        Some(Vendor::Asus)
    } else {
        None
    }
}

/// NVIDIA's and ASUS's processes, one row per name, most memory first.
/// From `tasklist`, which can see services' memory without admin rights.
pub fn processes() -> Vec<Process> {
    let Ok(out) = system_tool("tasklist").args(["/fo", "csv", "/nh"]).output() else { return Vec::new() };
    let mut rows: Vec<Process> = Vec::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let fields: Vec<&str> = line.split("\",\"").map(|f| f.trim_matches('"')).collect();
        if fields.len() < 5 {
            continue;
        }
        let name = fields[0];
        let Some(vendor) = vendor_of(name) else { continue };
        let kb: u64 = fields[4].chars().filter(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0);
        let display = name.strip_suffix(".exe").unwrap_or(name).to_string();
        match rows.iter_mut().find(|r| r.name == display) {
            Some(r) => {
                r.count += 1;
                r.memory_kb += kb;
            }
            None => rows.push(Process { name: display, vendor, count: 1, memory_kb: kb }),
        }
    }
    rows.sort_by_key(|r| std::cmp::Reverse(r.memory_kb));
    rows
}

/// A running process's exe file name ("brave.exe"), if Windows will say.
#[cfg(windows)]
pub fn process_name(pid: u32) -> Option<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows::core::PWSTR;

    // SAFETY: the handle is closed below; the buffer and its length go together.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(h);
        if !ok {
            return None;
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        Some(path.rsplit(['\\', '/']).next().unwrap_or(&path).to_string())
    }
}

#[cfg(not(windows))]
pub fn process_name(_pid: u32) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vendors() {
        assert_eq!(vendor_of("NVIDIA Overlay.exe"), Some(Vendor::Nvidia));
        assert_eq!(vendor_of("nvcontainer.exe"), Some(Vendor::Nvidia));
        assert_eq!(vendor_of("AsusOptimization.exe"), Some(Vendor::Asus));
        assert_eq!(vendor_of("ArmouryCrate.Service.exe"), Some(Vendor::Asus));
        assert_eq!(vendor_of("explorer.exe"), None);
        assert_eq!(vendor_of("nvim.exe"), None);
        assert_eq!(vendor_of("nvda.exe"), None);
    }

    #[test]
    fn start_words() {
        for s in Start::ALL {
            assert_eq!(Start::from_sc(s.sc()), Some(s));
        }
    }

    #[test]
    fn only_known_services() {
        assert!(set_service("WinDefend", Start::Disabled).is_err());
    }
}
