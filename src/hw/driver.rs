//! The NVIDIA driver: which one is installed, the newest NVIDIA offers for
//! this GPU, and downloading, unpacking and installing it.
//!
//! 1. [`installed`] reads the display adapter's registry key, so it works with
//!    the GPU asleep or switched off (Eco mode) and doesn't wake it.
//! 2. [`latest`] asks the service NVIDIA's own apps ask, by PCI device id,
//!    for the newest Game Ready or Studio driver.
//! 3. [`download`] fetches the package with curl, then checks its size and
//!    Authenticode signature.
//! 4. [`unpack`] opens the package (a 7-Zip archive behind a small .exe) and
//!    writes out either everything or only the driver: no NVIDIA App, overlay,
//!    telemetry or containers.
//! 5. [`install`] runs NVIDIA's `setup.exe` silently, as administrator.
//!
//! Everything here blocks: run it off the UI thread.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, bail};

use super::net;

/// The installed NVIDIA display adapter, as the registry has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Installed {
    pub name: String,
    /// PCI device id, e.g. 0x2D59.
    pub device_id: u16,
    /// NVIDIA's version, "621.47", from Windows' "32.0.16.2147".
    pub version: Option<String>,
    /// "2026-12-01"
    pub date: Option<String>,
}

const DISPLAY_CLASS: &str = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";

/// The first NVIDIA adapter in the display class.
pub fn installed() -> Option<Installed> {
    #[cfg(windows)]
    for i in 0..32 {
        let key = format!(r"{DISPLAY_CLASS}\{i:04}");
        let Some(matching) = reg::string(&key, "MatchingDeviceId") else { continue };
        let lower = matching.to_ascii_lowercase();
        if !lower.contains("ven_10de") {
            continue;
        }
        let device_id = lower
            .split("dev_")
            .nth(1)
            .and_then(|rest| u16::from_str_radix(rest.get(..4)?, 16).ok())
            .unwrap_or(0);
        return Some(Installed {
            name: reg::string(&key, "DriverDesc").unwrap_or_else(|| "NVIDIA GPU".into()),
            device_id,
            version: reg::string(&key, "DriverVersion").and_then(|v| nvidia_version(&v)),
            date: reg::string(&key, "DriverDate").and_then(|d| iso_date(&d)),
        });
    }
    None
}

/// "32.0.16.2147" → "621.47": the last five digits of the last two parts.
pub fn nvidia_version(windows: &str) -> Option<String> {
    let parts: Vec<&str> = windows.trim().split('.').collect();
    if parts.len() != 4 {
        return None;
    }
    let digits = format!("{}{:0>4}", parts[2], parts[3]);
    let tail = digits.get(digits.len().checked_sub(5)?..)?;
    if !tail.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(format!("{}.{}", tail[..3].trim_start_matches('0'), &tail[3..]))
}

/// "12-1-2026" → "2026-12-01"
fn iso_date(us: &str) -> Option<String> {
    let mut it = us.split('-').map(|p| p.parse::<u32>().ok());
    let (m, d, y) = (it.next()??, it.next()??, it.next()??);
    Some(format!("{y:04}-{m:02}-{d:02}"))
}

/// Compares "621.47" and "620.3": by number, part by part.
pub fn newer(a: &str, b: &str) -> bool {
    let parse = |v: &str| v.split('.').map(|p| p.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>();
    parse(a) > parse(b)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Channel {
    GameReady,
    Studio,
}

impl Channel {
    pub fn name(self) -> &'static str {
        match self {
            Channel::GameReady => "Game Ready",
            Channel::Studio => "Studio",
        }
    }
}

/// A driver NVIDIA offers.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub name: String,
    pub version: String,
    pub date: Option<String>,
    pub url: String,
    pub details: Option<String>,
    pub bytes: Option<u64>,
}

/// The newest driver for this GPU on a channel.
pub fn latest(device_id: u16, channel: Channel) -> Result<Release> {
    let studio = if channel == Channel::Studio { "1" } else { "0" };
    let query = format!(
        r#"{{"dIDa":["{device_id:04X}_10DE"],"osC":"10.0","osB":"{build}","is6":"1","lg":"1033","iLp":"1","prvMd":"0","gcV":"3.27.0.112","gIsB":"0","dch":"1","upCRD":"{studio}","isCRD":"{studio}"}}"#,
        build = windows_build().unwrap_or(19041),
    );
    let url = format!(
        "https://gfwsl.geforce.com/nvidia_web_services/controller.gfeclientcontent.NG.php/\
         com.nvidia.services.GFEClientContent_NG.getDispDrvrByDevid/{}",
        net::encode(&query)
    );
    let body = net::get_text(&url).map_err(|_| anyhow!("Couldn't reach NVIDIA"))?;
    let release = parse_release(&body).ok_or_else(|| anyhow!("NVIDIA has no driver listed for this GPU"))?;
    Ok(Release { bytes: net::content_length(&release.url), ..release })
}

fn parse_release(body: &str) -> Option<Release> {
    let attrs = &body[body.find("\"DriverAttributes\"")?..];
    let url = json_field(attrs, "DownloadURLAdmin").or_else(|| json_field(attrs, "DownloadURL"))?;
    if !is_nvidia_url(&url) {
        return None;
    }
    Some(Release {
        name: json_field(attrs, "Name").unwrap_or_else(|| "NVIDIA driver".into()),
        version: json_field(attrs, "Version")?,
        date: json_field(attrs, "ReleaseDateTime").and_then(|d| d.get(..10).map(str::to_string)),
        url,
        details: json_field(attrs, "DetailsURL").filter(|u| u.starts_with("https://")),
        bytes: None,
    })
}

/// Only NVIDIA's own download hosts, over HTTPS.
fn is_nvidia_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split('/').next().unwrap_or("");
    host == "nvidia.com" || host.ends_with(".nvidia.com")
}

/// The value of `"key": value` in JSON text: a string (unescaped) or a bare number.
fn json_field(text: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let at = text.find(&needle)? + needle.len();
    let rest = text[at..].trim_start().strip_prefix(':')?.trim_start();
    if let Some(s) = rest.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = s.chars();
        while let Some(c) = chars.next() {
            match c {
                '"' => return Some(out),
                '\\' => match chars.next()? {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'u' => {
                        let hex: String = chars.by_ref().take(4).collect();
                        out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                    }
                    other => out.push(other),
                },
                c => out.push(c),
            }
        }
        None
    } else {
        let end = rest.find(|c: char| c == ',' || c == '}' || c.is_whitespace()).unwrap_or(rest.len());
        let v = &rest[..end];
        (!v.is_empty() && v != "null").then(|| v.to_string())
    }
}

fn windows_build() -> Option<u32> {
    #[cfg(windows)]
    return reg::string(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuildNumber")?.parse().ok();
    #[cfg(not(windows))]
    None
}

/// Where packages are downloaded and unpacked: `%LOCALAPPDATA%\vyeos\Volt\Drivers`.
pub fn work_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("vyeos")
        .join("Volt")
        .join("Drivers")
}

/// Progress shared with the UI: bytes done of a total, and a cancel flag.
#[derive(Clone, Default)]
pub struct Progress {
    pub done: Arc<AtomicU64>,
    pub total: Arc<AtomicU64>,
    pub cancel: Arc<AtomicBool>,
}

impl Progress {
    pub fn fraction(&self) -> Option<f32> {
        let total = self.total.load(Ordering::Relaxed);
        (total > 0).then(|| (self.done.load(Ordering::Relaxed) as f32 / total as f32).min(1.0))
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

/// Downloads a release into [`work_dir`], resuming a partial download, then
/// checks the size and the signature. Returns the package's path.
pub fn download(release: &Release, progress: &Progress) -> Result<PathBuf> {
    if !is_nvidia_url(&release.url) {
        bail!("That download isn't from nvidia.com");
    }
    let dir = work_dir();
    std::fs::create_dir_all(&dir).context("Couldn't make the download folder")?;
    let name = release.url.rsplit('/').next().filter(|n| n.ends_with(".exe")).unwrap_or("driver.exe");
    let dest = dir.join(name);
    let total = release.bytes.or_else(|| net::content_length(&release.url));
    progress.total.store(total.unwrap_or(0), Ordering::Relaxed);

    let finished = |path: &Path| total.is_some_and(|t| std::fs::metadata(path).is_ok_and(|m| m.len() == t));
    if !finished(&dest) {
        let mut child = net::start_download(&release.url, &dest)?;
        loop {
            if progress.cancelled() {
                let _ = child.kill();
                let _ = child.wait();
                bail!("Download cancelled");
            }
            progress.done.store(std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0), Ordering::Relaxed);
            if let Some(status) = child.try_wait()? {
                if !status.success() {
                    let mut err = String::new();
                    if let Some(mut e) = child.stderr.take() {
                        let _ = e.read_to_string(&mut err);
                    }
                    bail!("The download failed{}", err.lines().next().map(|l| format!(": {l}")).unwrap_or_default());
                }
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    let len = std::fs::metadata(&dest)?.len();
    progress.done.store(len, Ordering::Relaxed);
    if let Some(t) = total
        && len != t
    {
        let _ = std::fs::remove_file(&dest);
        bail!("The download came out the wrong size ({len} of {t} bytes); try again");
    }
    super::trust::verify(&dest).inspect_err(|_| {
        let _ = std::fs::remove_file(&dest);
    })?;
    Ok(dest)
}

/// What to install from the package.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Options {
    /// Only the driver and what it needs, without NVIDIA App and its services.
    pub driver_only: bool,
    /// HDMI and DisplayPort audio (driver-only installs).
    pub hd_audio: bool,
    /// PhysX for older games (driver-only installs).
    pub physx: bool,
    /// Reset NVIDIA settings and remove the old driver first.
    pub clean: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { driver_only: true, hd_audio: true, physx: true, clean: false }
    }
}

/// Folders a driver-only install keeps: the driver, the installer, and on
/// laptops the platform controller (Dynamic Boost) and USB-C controller.
const CORE: &[&str] = &["Display.Driver", "NVI2", "NVPCF", "PPC", "Display.Optimus", "MSVCRT"];

/// Whether a path in the package is unpacked.
pub fn keep(entry: &str, options: &Options) -> bool {
    if !options.driver_only {
        return true;
    }
    let entry = entry.replace('\\', "/");
    let Some((top, _)) = entry.split_once('/') else {
        // Files at the top: setup.exe, setup.cfg, the EULA and device list.
        return true;
    };
    CORE.iter().any(|c| c.eq_ignore_ascii_case(top))
        || (options.hd_audio && top.eq_ignore_ascii_case("HDAudio"))
        || (options.physx && top.eq_ignore_ascii_case("PhysX"))
}

/// Unpacks the package into a folder beside it and returns the folder.
pub fn unpack(package: &Path, options: &Options, progress: &Progress) -> Result<PathBuf> {
    use sevenz_rust2::{ArchiveReader, EntryDecision, Password};

    let out = package.with_extension("");
    if out.exists() {
        std::fs::remove_dir_all(&out).context("Couldn't clear the old unpacked driver")?;
    }
    std::fs::create_dir_all(&out)?;

    let file = File::open(package).context("Couldn't open the package")?;
    let start = find_7z(&file).ok_or_else(|| anyhow!("The package isn't a 7-Zip installer"))?;
    let reader = Offset::new(BufReader::with_capacity(1 << 20, file), start)?;
    let mut archive =
        ArchiveReader::new(reader, Password::empty()).map_err(|e| anyhow!("Couldn't read the package: {e}"))?;

    let total: u64 = archive.archive().files.iter().filter(|f| keep(&f.name, options)).map(|f| f.size).sum();
    progress.total.store(total, Ordering::Relaxed);
    progress.done.store(0, Ordering::Relaxed);

    let mut failure: Option<anyhow::Error> = None;
    archive
        .for_each_entries_with_decision(|entry, data| {
            if progress.cancelled() {
                failure = Some(anyhow!("Cancelled"));
                return Ok(EntryDecision::Stop);
            }
            if !keep(&entry.name, options) {
                return Ok(EntryDecision::Continue);
            }
            let Some(dest) = safe_join(&out, &entry.name) else {
                failure = Some(anyhow!("The package has an unsafe path: {}", entry.name));
                return Ok(EntryDecision::Stop);
            };
            if entry.is_directory {
                std::fs::create_dir_all(&dest)?;
                return Ok(EntryDecision::Continue);
            }
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut w = io::BufWriter::with_capacity(1 << 20, File::create(&dest)?);
            let mut buf = vec![0u8; 1 << 16];
            loop {
                let n = data.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                w.write_all(&buf[..n])?;
                progress.done.fetch_add(n as u64, Ordering::Relaxed);
            }
            w.flush()?;
            Ok(EntryDecision::Continue)
        })
        .map_err(|e| anyhow!("Couldn't unpack the driver: {e}"))?;
    if let Some(err) = failure {
        let _ = std::fs::remove_dir_all(&out);
        return Err(err);
    }

    if !out.join("setup.exe").exists() || !out.join("Display.Driver").exists() {
        bail!("The package is missing setup.exe or the driver");
    }
    if options.driver_only {
        strip_setup_cfg(&out.join("setup.cfg"))?;
    }
    Ok(out)
}

/// The installer looks for the EULA and consent pages of the parts a
/// driver-only install leaves out; drop those lines so it doesn't stop.
fn strip_setup_cfg(path: &Path) -> Result<()> {
    let Ok(text) = std::fs::read_to_string(path) else { return Ok(()) };
    let kept: Vec<&str> = text
        .lines()
        .filter(|l| !["EulaHtmlFile", "FunctionalConsentFile", "PrivacyPolicyFile"].iter().any(|k| l.contains(k)))
        .collect();
    std::fs::write(path, kept.join("\r\n")).context("Couldn't adjust setup.cfg")
}

/// The installer's arguments: silent, no reboot, no EULA prompt.
pub fn setup_args(options: &Options) -> String {
    let mut args = String::from("-s -noreboot -noeula -nofinish -nosplash");
    if options.clean {
        args.push_str(" -clean");
    }
    args
}

/// Runs `setup.exe` from an unpacked folder as administrator and waits.
/// Returns its exit code (0 is success).
pub fn install(folder: &Path, options: &Options) -> Result<u32> {
    let setup = folder.join("setup.exe");
    super::trust::verify(&setup)?;
    super::elevate::run_as_admin(&setup, &setup_args(options), Some(folder))
}

/// Removes downloaded and unpacked drivers.
pub fn clean_up() {
    let _ = std::fs::remove_dir_all(work_dir());
}

/// Where the 7-Zip archive starts inside the self-extracting .exe.
fn find_7z(file: &File) -> Option<u64> {
    const SIG: [u8; 6] = [b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C];
    let mut r = BufReader::with_capacity(1 << 20, file);
    r.seek(SeekFrom::Start(0)).ok()?;
    let mut buf = vec![0u8; 1 << 20];
    let mut base = 0u64;
    let mut carry: Vec<u8> = Vec::new();
    // The stub is small; look through the first 16 MB.
    while base < 16 << 20 {
        let n = r.read(&mut buf).ok()?;
        if n == 0 {
            return None;
        }
        let mut window = std::mem::take(&mut carry);
        let window_start = base - window.len() as u64;
        window.extend_from_slice(&buf[..n]);
        // The signature followed by major version 0 is the archive header.
        if let Some(i) = window.windows(8).position(|w| w[..6] == SIG && w[6] == 0) {
            return Some(window_start + i as u64);
        }
        carry = window[window.len().saturating_sub(7)..].to_vec();
        base += n as u64;
    }
    None
}

/// A reader that starts at an offset in its source, so the archive reader sees
/// the 7-Zip archive alone.
struct Offset<R> {
    inner: R,
    start: u64,
}

impl<R: Read + Seek> Offset<R> {
    fn new(mut inner: R, start: u64) -> io::Result<Self> {
        inner.seek(SeekFrom::Start(start))?;
        Ok(Offset { inner, start })
    }
}

impl<R: Read> Read for Offset<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buf)
    }
}

impl<R: Seek> Seek for Offset<R> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let abs = match pos {
            SeekFrom::Start(p) => self.inner.seek(SeekFrom::Start(self.start + p))?,
            other => self.inner.seek(other)?,
        };
        abs.checked_sub(self.start).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "seek before start"))
    }
}

/// Joins an archive path onto `root`, refusing absolute paths and `..`.
fn safe_join(root: &Path, entry: &str) -> Option<PathBuf> {
    let mut out = root.to_path_buf();
    for part in entry.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => return None,
            p if p.contains(':') => return None,
            p => out.push(p),
        }
    }
    Some(out)
}

#[cfg(windows)]
pub(crate) mod reg {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::HSTRING;

    /// A string value under HKEY_LOCAL_MACHINE.
    pub fn string(key: &str, value: &str) -> Option<String> {
        let mut buf = [0u16; 512];
        let mut len = (buf.len() * 2) as u32;
        // SAFETY: the buffer and its byte length go together.
        let r = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                &HSTRING::from(key),
                &HSTRING::from(value),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr() as *mut _),
                Some(&mut len),
            )
        };
        if r.is_err() {
            return None;
        }
        let chars = (len as usize / 2).saturating_sub(1).min(buf.len());
        Some(String::from_utf16_lossy(&buf[..chars]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(nvidia_version("32.0.16.2147").as_deref(), Some("621.47"));
        assert_eq!(nvidia_version("31.0.15.5222").as_deref(), Some("552.22"));
        assert_eq!(nvidia_version("31.0.15.3699").as_deref(), Some("536.99"));
        assert_eq!(nvidia_version("bad"), None);
        assert!(newer("621.47", "620.3"));
        assert!(newer("621.50", "621.47"));
        assert!(!newer("621.47", "621.47"));
        assert_eq!(iso_date("12-1-2026").as_deref(), Some("2026-12-01"));
    }

    #[test]
    fn parses_the_lookup() {
        let body = r#"{"criteria":{},"DriverAttributes":{"ID":288951,"Name":"GeForce Game Ready Driver",
            "ReleaseDateTime":"2026-12-01T00:00:00+0000","Version":"621.47",
            "DetailsURL":"https:\/\/www.nvidia.com\/en-us\/drivers\/details\/288951\/",
            "DownloadURL":"https:\/\/international-gfe.download.nvidia.com\/Windows\/621.47\/a-g.exe",
            "DownloadURLAdmin":"https:\/\/us.download.nvidia.com\/Windows\/621.47\/a.exe"}}"#;
        let r = parse_release(body).unwrap();
        assert_eq!(r.version, "621.47");
        assert_eq!(r.date.as_deref(), Some("2026-12-01"));
        assert_eq!(r.url, "https://us.download.nvidia.com/Windows/621.47/a.exe");
        assert_eq!(r.name, "GeForce Game Ready Driver");
    }

    #[test]
    fn only_nvidia_hosts() {
        assert!(is_nvidia_url("https://us.download.nvidia.com/x.exe"));
        assert!(!is_nvidia_url("http://us.download.nvidia.com/x.exe"));
        assert!(!is_nvidia_url("https://nvidia.com.evil.example/x.exe"));
        assert!(!is_nvidia_url("https://evilnvidia.com/x.exe"));
    }

    #[test]
    fn driver_only_keeps_the_driver() {
        let o = Options::default();
        assert!(keep("setup.exe", &o));
        assert!(keep("Display.Driver/nvlddmkm.sys", &o));
        assert!(keep("NVI2\\NVI2.dll", &o));
        assert!(keep("HDAudio/x.inf", &o));
        assert!(!keep("Display.NvApp/x.exe", &o));
        assert!(!keep("NvTelemetry/x.dll", &o));
        assert!(!keep("ShadowPlay/x.dll", &o));
        assert!(!keep("HDAudio/x.inf", &Options { hd_audio: false, ..o }));
        assert!(keep("ShadowPlay/x.dll", &Options { driver_only: false, ..o }));
    }

    #[test]
    fn paths_stay_inside() {
        let root = Path::new("C:/x");
        assert!(safe_join(root, "../evil").is_none());
        assert!(safe_join(root, "a/../../evil").is_none());
        assert!(safe_join(root, "C:/Windows/evil").is_none());
        assert_eq!(safe_join(root, "a\\b.txt").unwrap(), Path::new("C:/x").join("a").join("b.txt"));
    }

    #[test]
    fn finds_the_archive_after_a_stub() {
        let dir = std::env::temp_dir().join(format!("volt-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sfx.bin");
        let mut data = vec![0x4Du8; 3 << 20];
        // A false start (wrong version byte) before the real one.
        data[1000..1008].copy_from_slice(&[b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C, 9, 9]);
        let at = (1 << 20) - 3; // straddles a read boundary
        data[at..at + 8].copy_from_slice(&[b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C, 0, 4]);
        std::fs::write(&path, &data).unwrap();
        assert_eq!(find_7z(&File::open(&path).unwrap()), Some(at as u64));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn json_fields() {
        assert_eq!(json_field(r#"{"a": "x\"y", "b": 12}"#, "a").as_deref(), Some("x\"y"));
        assert_eq!(json_field(r#"{"a": "x", "b": 12}"#, "b").as_deref(), Some("12"));
        assert_eq!(json_field(r#"{"b": null}"#, "b"), None);
    }
}
