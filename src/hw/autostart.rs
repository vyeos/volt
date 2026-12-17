//! What starts when you sign in: nothing, the tray, or the window, through
//! the current user's Run key (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`,
//! value `Volt`), the same place Settings > Apps > Startup lists and can
//! turn off. No administrator rights needed. The key is the truth: Volt reads
//! it rather than remembering what it set.

use std::path::Path;

use anyhow::Result;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE: &str = "Volt";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SignIn {
    #[default]
    Nothing,
    /// The tray icon (`volt --tray`).
    Tray,
    /// The window (`volt`).
    Window,
}

impl SignIn {
    pub const ALL: [SignIn; 3] = [SignIn::Nothing, SignIn::Tray, SignIn::Window];

    pub fn name(self) -> &'static str {
        match self {
            SignIn::Nothing => "Nothing",
            SignIn::Tray => "Tray icon",
            SignIn::Window => "Volt window",
        }
    }
}

/// The command line the Run key holds: the exe, quoted, and `--tray` for the tray.
pub fn run_command(exe: &Path, what: SignIn) -> String {
    match what {
        SignIn::Tray => format!("\"{}\" --tray", exe.display()),
        _ => format!("\"{}\"", exe.display()),
    }
}

/// What a Run value starts: Volt's tray, Volt's window, or (someone else's app) nothing of Volt's.
pub fn parse(command: &str) -> SignIn {
    let lower = command.to_ascii_lowercase();
    if !lower.contains("volt.exe") {
        SignIn::Nothing
    } else if lower.contains("--tray") {
        SignIn::Tray
    } else {
        SignIn::Window
    }
}

/// What starts at sign-in now.
#[cfg(windows)]
pub fn at_sign_in() -> SignIn {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::HSTRING;

    let mut buf = [0u16; 1024];
    let mut len = (buf.len() * 2) as u32;
    // SAFETY: the buffer and its byte length go together.
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(RUN_KEY),
            &HSTRING::from(VALUE),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut len),
        )
    };
    if r.is_err() {
        return SignIn::Nothing;
    }
    let chars = (len as usize / 2).saturating_sub(1).min(buf.len());
    parse(&String::from_utf16_lossy(&buf[..chars]))
}

/// Sets what starts at sign-in, for this exe.
#[cfg(windows)]
pub fn set_at_sign_in(what: SignIn) -> Result<()> {
    use anyhow::Context as _;
    use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW};
    use windows::core::HSTRING;

    let key = HSTRING::from(RUN_KEY);
    let value = HSTRING::from(VALUE);
    if what == SignIn::Nothing {
        // SAFETY: constant key and value names.
        let r = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, &value) };
        if r.is_err() && r != ERROR_FILE_NOT_FOUND {
            r.ok().context("Couldn't remove Volt from the apps that start at sign-in")?;
        }
        return Ok(());
    }
    let exe = std::env::current_exe().context("Couldn't find volt.exe")?;
    let data: Vec<u16> = run_command(&exe, what).encode_utf16().chain(Some(0)).collect();
    // SAFETY: `data` is a NUL-terminated UTF-16 string and its byte length.
    let r = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &key,
            &value,
            REG_SZ.0,
            Some(data.as_ptr() as *const _),
            (data.len() * 2) as u32,
        )
    };
    r.ok().context("Couldn't add Volt to the apps that start at sign-in")?;
    Ok(())
}

#[cfg(not(windows))]
pub fn at_sign_in() -> SignIn {
    SignIn::Nothing
}

#[cfg(not(windows))]
pub fn set_at_sign_in(_what: SignIn) -> Result<()> {
    anyhow::bail!("Needs Windows")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_line() {
        let exe = Path::new(r"C:\Users\me\AppData\Local\Programs\Volt\volt.exe");
        let tray = run_command(exe, SignIn::Tray);
        assert_eq!(tray, r#""C:\Users\me\AppData\Local\Programs\Volt\volt.exe" --tray"#);
        assert_eq!(parse(&tray), SignIn::Tray);
        let window = run_command(exe, SignIn::Window);
        assert_eq!(window, r#""C:\Users\me\AppData\Local\Programs\Volt\volt.exe""#);
        assert_eq!(parse(&window), SignIn::Window);
        assert_eq!(parse(r#""C:\Program Files\Volt\VOLT.EXE" --TRAY"#), SignIn::Tray);
        // Someone else's app isn't Volt.
        assert_eq!(parse(r#""C:\GHelper\GHelper.exe" --tray"#), SignIn::Nothing);
    }
}
