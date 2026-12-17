//! Changing the GPU mode, shared by the window and the tray.
//!
//! The MUX (Ultimate) moves only when the laptop starts, so a change to or
//! from it waits for a restart, and changing back before that needs none. Both
//! need to know how the laptop started and what was picked since. The window
//! and the tray are separate processes, so they keep it in one place: a
//! volatile key under HKEY_CURRENT_USER, which Windows itself forgets when you
//! sign out, shut down or restart.

use super::asus::{Acpi, GpuMode, GpuSwitch};

/// The GPU mode now, and what a restart will change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Now {
    /// What the firmware says; None on a laptop without a switchable GPU.
    pub mode: Option<GpuMode>,
    /// The mode that starts after a restart, if one is waiting.
    pub pending: Option<GpuMode>,
    /// The laptop started with the panel on the NVIDIA GPU.
    pub started_ultimate: bool,
}

impl Now {
    /// The mode as it will be: what was picked last.
    pub fn shown(&self) -> Option<GpuMode> {
        self.pending.or(self.mode)
    }

    /// How to get to `to` from here.
    pub fn plan(&self, to: GpuMode) -> GpuSwitch {
        GpuSwitch::plan(self.shown(), to, self.started_ultimate)
    }

    /// From what the firmware says and what is remembered since the start.
    fn work_out(mode: Option<GpuMode>, started_ultimate: Option<bool>, picked: Option<GpuMode>) -> Now {
        let Some(mode) = mode else { return Now::default() };
        let started_ultimate = started_ultimate.unwrap_or(mode == GpuMode::Ultimate);
        let waits = |m: GpuMode| (m == GpuMode::Ultimate) != started_ultimate;
        // Another app (G-Helper) may have moved the MUX: then the firmware's answer is what waits.
        let pending = picked.filter(|m| waits(*m)).or(Some(mode).filter(|m| waits(*m)));
        Now { mode: Some(mode), pending, started_ultimate }
    }
}

/// Reads the mode, remembering how the laptop started the first time it's asked.
pub fn read(acpi: &Acpi) -> Now {
    let mode = acpi.gpu_mode();
    let started = memory::get(memory::STARTED_ULTIMATE).map(|v| v == 1);
    if started.is_none()
        && let Some(mode) = mode
    {
        memory::set(memory::STARTED_ULTIMATE, (mode == GpuMode::Ultimate) as u32);
    }
    let picked = memory::get(memory::PICKED).and_then(|i| GpuMode::ALL.get(i as usize).copied());
    Now::work_out(mode, started, picked)
}

/// Does what `plan` says and remembers a mode that waits for a restart. False
/// when the firmware refused a step.
pub fn switch(acpi: &Acpi, plan: &GpuSwitch) -> bool {
    if !acpi.switch_gpu_mode(plan) {
        return false;
    }
    if plan.needs_restart {
        let picked = GpuMode::ALL.iter().position(|m| *m == plan.lands).unwrap_or(0);
        memory::set(memory::PICKED, picked as u32);
    } else {
        memory::forget(memory::PICKED);
    }
    true
}

/// Two numbers that last until you sign out or the laptop restarts.
mod memory {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD, REG_OPTION_VOLATILE, RRF_RT_REG_DWORD, RegCloseKey,
        RegCreateKeyExW, RegDeleteKeyValueW, RegGetValueW, RegSetValueExW,
    };
    use windows::core::{HSTRING, PCWSTR, w};

    const KEY: PCWSTR = w!(r"Software\Volt session");
    pub const STARTED_ULTIMATE: &str = "StartedUltimate";
    /// An index into `GpuMode::ALL`.
    pub const PICKED: &str = "Picked";

    pub fn get(name: &str) -> Option<u32> {
        let (mut value, mut len) = (0u32, size_of::<u32>() as u32);
        // SAFETY: the value and its byte length go together.
        let r = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                KEY,
                &HSTRING::from(name),
                RRF_RT_REG_DWORD,
                None,
                Some(&mut value as *mut u32 as *mut _),
                Some(&mut len),
            )
        };
        (r == ERROR_SUCCESS).then_some(value)
    }

    pub fn set(name: &str, value: u32) {
        let mut key = HKEY::default();
        // SAFETY: the key is closed below and the value outlives the call.
        unsafe {
            let made = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                KEY,
                None,
                PCWSTR::null(),
                REG_OPTION_VOLATILE,
                KEY_READ | KEY_WRITE,
                None,
                &mut key,
                None,
            );
            if made == ERROR_SUCCESS {
                let _ = RegSetValueExW(key, &HSTRING::from(name), None, REG_DWORD, Some(&value.to_le_bytes()));
                let _ = RegCloseKey(key);
            }
        }
    }

    pub fn forget(name: &str) {
        // SAFETY: constant names; deleting a value that isn't there does nothing.
        let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY, &HSTRING::from(name)) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hw::asus::GpuStep::{Eco as E, Ultimate as U};
    use GpuMode::*;

    #[test]
    fn what_waits_for_a_restart() {
        // Nothing remembered: the mode it's in is the one it started in.
        assert_eq!(Now::work_out(Some(Standard), None, None).pending, None);
        assert_eq!(Now::work_out(Some(Ultimate), None, None).pending, None);
        // Picked Ultimate, whether or not the firmware already says so.
        for mode in [Standard, Ultimate] {
            assert_eq!(Now::work_out(Some(mode), Some(false), Some(Ultimate)).pending, Some(Ultimate));
        }
        // Moved by another app.
        assert_eq!(Now::work_out(Some(Ultimate), Some(false), None).pending, Some(Ultimate));
        // Eco and Standard never wait, unless the laptop started in Ultimate.
        assert_eq!(Now::work_out(Some(Eco), Some(false), None).pending, None);
        assert_eq!(Now::work_out(Some(Standard), Some(true), None).pending, Some(Standard));
        // No switchable GPU.
        assert_eq!(Now::work_out(None, None, None), Now::default());
    }

    /// Picking Ultimate and then changing your mind puts the MUX back, with no restart.
    #[test]
    fn a_waiting_mode_can_be_undone() {
        let waiting = Now::work_out(Some(Standard), Some(false), Some(Ultimate));
        let back = waiting.plan(Standard);
        assert_eq!((back.steps, back.needs_restart), (vec![U(false)], false));
        let eco = waiting.plan(Eco);
        assert_eq!((eco.steps, eco.needs_restart, eco.lands), (vec![U(false), E(true)], false, Eco));
        let left = Now::work_out(Some(Standard), Some(true), Some(Standard));
        let again = left.plan(Ultimate);
        assert_eq!((again.steps, again.needs_restart), (vec![U(true)], false));
    }
}
