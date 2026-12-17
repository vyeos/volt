//! The built-in panel's refresh rate, through the Windows display settings
//! API. The panel is the primary display, as it is on a laptop with nothing
//! plugged in.

use anyhow::{Result, bail};

#[derive(Clone, Debug, PartialEq)]
pub struct Display {
    /// `\\.\DISPLAY1`
    pub device: String,
    pub width: u32,
    pub height: u32,
    pub hz: u32,
    /// Rates offered at the current resolution, lowest first.
    pub rates: Vec<u32>,
}

#[cfg(windows)]
pub fn primary() -> Option<Display> {
    use windows::Win32::Graphics::Gdi::{
        DEVMODEW, DISPLAY_DEVICE_PRIMARY_DEVICE, DISPLAY_DEVICEW, ENUM_CURRENT_SETTINGS, ENUM_DISPLAY_SETTINGS_MODE,
        EnumDisplayDevicesW, EnumDisplaySettingsW,
    };
    use windows::core::PCWSTR;

    // SAFETY: the structures are sized and the names null-terminated.
    unsafe {
        let mut dd = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        let mut name = None;
        let mut i = 0;
        while EnumDisplayDevicesW(PCWSTR::null(), i, &mut dd, 0).as_bool() {
            if (dd.StateFlags & DISPLAY_DEVICE_PRIMARY_DEVICE).0 != 0 {
                name = Some(dd.DeviceName);
                break;
            }
            i += 1;
        }
        let name = name?;
        let device = String::from_utf16_lossy(&name[..name.iter().position(|&c| c == 0).unwrap_or(name.len())]);
        let p = PCWSTR(name.as_ptr());

        let mut cur = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
        if !EnumDisplaySettingsW(p, ENUM_CURRENT_SETTINGS, &mut cur).as_bool() {
            return None;
        }
        let mut rates = Vec::new();
        let mut mode = 0;
        loop {
            let mut dm = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
            if !EnumDisplaySettingsW(p, ENUM_DISPLAY_SETTINGS_MODE(mode), &mut dm).as_bool() {
                break;
            }
            if dm.dmPelsWidth == cur.dmPelsWidth && dm.dmPelsHeight == cur.dmPelsHeight && dm.dmDisplayFrequency > 1 {
                rates.push(dm.dmDisplayFrequency);
            }
            mode += 1;
        }
        rates.sort_unstable();
        rates.dedup();
        Some(Display {
            device,
            width: cur.dmPelsWidth,
            height: cur.dmPelsHeight,
            hz: cur.dmDisplayFrequency,
            rates,
        })
    }
}

#[cfg(not(windows))]
pub fn primary() -> Option<Display> {
    None
}

/// Switches the display to `hz` at its current resolution, and keeps it.
#[cfg(windows)]
pub fn set_rate(device: &str, hz: u32) -> Result<()> {
    use windows::Win32::Graphics::Gdi::{
        CDS_UPDATEREGISTRY, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE_SUCCESSFUL, DM_DISPLAYFREQUENCY,
        ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW,
    };
    use windows::core::HSTRING;

    let name = HSTRING::from(device);
    // SAFETY: a sized DEVMODEW and a null-terminated device name.
    unsafe {
        let mut dm = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
        if !EnumDisplaySettingsW(&name, ENUM_CURRENT_SETTINGS, &mut dm).as_bool() {
            bail!("Couldn't read the display's settings");
        }
        dm.dmDisplayFrequency = hz;
        dm.dmFields = DM_DISPLAYFREQUENCY;
        let r = ChangeDisplaySettingsExW(&name, Some(&dm), None, CDS_UPDATEREGISTRY, None);
        if r != DISP_CHANGE_SUCCESSFUL {
            bail!("The display didn't take {hz} Hz");
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn set_rate(_device: &str, _hz: u32) -> Result<()> {
    bail!("Needs Windows")
}
