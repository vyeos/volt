//! Running as administrator, only for the moment it's needed.
//!
//! Volt itself runs as the user. A change that needs administrator rights
//! (clock offsets, saving NVIDIA settings, services, the sign-in task) starts
//! a second copy of Volt through UAC with `--task …`; it does the one thing,
//! writes "ok" or the error to a file, and exits. No service, no resident
//! helper.

use std::ffi::OsStr;
use std::path::Path;

use anyhow::{Context as _, Result, bail};

/// Whether this process already has administrator rights.
pub fn is_admin() -> bool {
    #[cfg(windows)]
    // SAFETY: no arguments; reads the process token.
    return unsafe { windows::Win32::UI::Shell::IsUserAnAdmin().as_bool() };
    #[cfg(not(windows))]
    false
}

/// Quotes one argument for a Windows command line (CommandLineToArgvW rules).
pub fn quote(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.to_string();
    }
    let mut out = String::from('"');
    let mut slashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', slashes * 2 + 1));
                out.push('"');
                slashes = 0;
            }
            c => {
                out.extend(std::iter::repeat_n('\\', slashes));
                out.push(c);
                slashes = 0;
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', slashes * 2));
    out.push('"');
    out
}

/// Starts `exe` through UAC, waits for it, and returns its exit code.
/// Saying No to the UAC prompt is an error, "Cancelled".
#[cfg(windows)]
pub fn run_as_admin(exe: &Path, params: &str, dir: Option<&Path>) -> Result<u32> {
    use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED};
    use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
    use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    use windows::core::{HSTRING, PCWSTR, w};

    let file = HSTRING::from(exe.as_os_str());
    let params = HSTRING::from(params);
    let dir = dir.map(|d| HSTRING::from(d.as_os_str()));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        lpDirectory: dir.as_ref().map(|d| PCWSTR(d.as_ptr())).unwrap_or(PCWSTR::null()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: the strings outlive the call; the process handle is closed below.
    unsafe {
        if let Err(e) = ShellExecuteExW(&mut info) {
            if e.code() == ERROR_CANCELLED.to_hresult() {
                bail!("Cancelled");
            }
            bail!("Couldn't start {} as administrator: {}", exe.display(), e.message());
        }
        if info.hProcess.is_invalid() {
            bail!("Couldn't start {} as administrator", exe.display());
        }
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 0u32;
        let got = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        got.context("Couldn't read the exit code")?;
        Ok(code)
    }
}

#[cfg(not(windows))]
pub fn run_as_admin(_exe: &Path, _params: &str, _dir: Option<&Path>) -> Result<u32> {
    bail!("Needs Windows")
}

/// Runs this copy of Volt as administrator with `args` (a `--task`), and
/// returns what the task reported.
pub fn run_task_elevated<S: AsRef<OsStr>>(args: &[S]) -> Result<()> {
    let exe = std::env::current_exe().context("Couldn't find Volt's own path")?;
    let out = std::env::temp_dir().join(format!("volt-task-{}-{}.txt", std::process::id(), nonce()));
    let _ = std::fs::remove_file(&out);
    let mut params: Vec<String> = args.iter().map(|a| quote(&a.as_ref().to_string_lossy())).collect();
    params.push("--out".into());
    params.push(quote(&out.to_string_lossy()));
    let code = run_as_admin(&exe, &params.join(" "), None)?;
    let report = std::fs::read_to_string(&out).unwrap_or_default();
    let _ = std::fs::remove_file(&out);
    match report.trim() {
        "ok" => Ok(()),
        "" => bail!("The administrator step stopped without a report (exit code {code})"),
        err => bail!("{}", err.strip_prefix("error: ").unwrap_or(err)),
    }
}

pub fn nonce() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::quote;

    #[test]
    fn quoting() {
        assert_eq!(quote("plain"), "plain");
        assert_eq!(quote("two words"), "\"two words\"");
        assert_eq!(quote(r"C:\a b\"), r#""C:\a b\\""#);
        assert_eq!(quote(r#"say "hi""#), r#""say \"hi\"""#);
        assert_eq!(quote(""), "\"\"");
    }
}
