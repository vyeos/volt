//! HTTPS through the system's `curl` (in System32 since Windows 10), as the
//! family's updater does, so Volt carries no TLS stack of its own.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use anyhow::{Context as _, Result, bail};

/// A program from System32 by full path, so one of the same name in the
/// working folder never runs instead, with no console window.
pub fn system_tool(name: &str) -> Command {
    let mut path = PathBuf::from(name);
    if let Some(root) = std::env::var_os("SystemRoot") {
        let candidate = PathBuf::from(root).join("System32").join(format!("{name}.exe"));
        if candidate.exists() {
            path = candidate;
        }
    }
    let mut command = Command::new(path);
    command.stdin(Stdio::null());
    no_window(&mut command);
    command
}

pub fn no_window(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: no console flashing up over a GUI app.
        command.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    let _ = command;
}

fn curl() -> Command {
    let mut command = system_tool("curl");
    command.args(["--fail", "--silent", "--show-error", "--location", "--proto", "=https", "--connect-timeout", "20"]);
    command
}

/// GETs a URL and returns the body as text.
pub fn get_text(url: &str) -> Result<String> {
    let output = curl().args(["--max-time", "40", "--compressed", url]).output().context("Couldn't run curl")?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        bail!("{}", err.lines().find(|l| !l.trim().is_empty()).unwrap_or("The request failed").trim());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The size a download will be, from a HEAD request.
pub fn content_length(url: &str) -> Option<u64> {
    let output = curl().args(["--head", "--max-time", "30", url]).output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    // After redirects there are several header blocks; the last length wins.
    text.lines()
        .filter_map(|l| l.split_once(':'))
        .filter(|(k, _)| k.trim().eq_ignore_ascii_case("content-length"))
        .filter_map(|(_, v)| v.trim().parse().ok())
        .next_back()
}

/// Starts downloading `url` to `dest` (resuming a partial file). The caller
/// watches the file grow for progress and kills the child to cancel.
pub fn start_download(url: &str, dest: &Path) -> Result<Child> {
    curl()
        .args(["--retry", "3", "--continue-at", "-", "--output"])
        .arg(dest)
        .arg(url)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("Couldn't run curl")
}

/// Percent-encodes everything but unreserved characters, for a URL path segment.
pub fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Opens a web page in the default browser.
pub fn open_url(url: &str) {
    if !url.starts_with("https://") {
        return;
    }
    let _ = system_tool("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn();
}

#[cfg(test)]
mod tests {
    #[test]
    fn encodes_json() {
        assert_eq!(super::encode(r#"{"a":["1_2"]}"#), "%7B%22a%22%3A%5B%221_2%22%5D%7D");
    }
}
