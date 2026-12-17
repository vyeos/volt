//! Battery and charger, from GetSystemPowerStatus.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Power {
    pub plugged_in: bool,
    pub battery_pct: Option<u8>,
    pub charging: bool,
}

#[cfg(windows)]
pub fn status() -> Power {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

    let mut s = SYSTEM_POWER_STATUS::default();
    // SAFETY: writes into the local structure.
    if unsafe { GetSystemPowerStatus(&mut s) }.is_err() {
        return Power::default();
    }
    Power {
        plugged_in: s.ACLineStatus == 1,
        battery_pct: (s.BatteryLifePercent <= 100).then_some(s.BatteryLifePercent),
        charging: s.BatteryFlag & 8 != 0,
    }
}

#[cfg(not(windows))]
pub fn status() -> Power {
    Power::default()
}
