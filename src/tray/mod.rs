//! The tray: `volt --tray`, quick settings from the notification area, as
//! G-Helper's window and NVIDIA's GPU activity icon give them.
//!
//! It is the same exe as the window but never loads GPUI: a hidden Win32
//! window, a notification icon and a native menu, a couple of MB of memory.
//! It reads the hardware only when the menu opens, the pointer rests on the
//! icon, or the charger is plugged in or out; nothing runs on a timer.
//!
//! - A click opens the [`panel`] (`volt --panel`, its own GPUI process, gone
//!   when you click elsewhere): tiles for the power profile, GPU mode,
//!   NVIDIA's display mode, the screen and the charge limit, with readings.
//! - A right-click opens the menu: the same, plus Open Volt and Quit.
//! - The Tray page turns groups off in both ([`menu::Section`]).
//! - Changes go to the firmware at once and into `volt-settings.txt`, which
//!   the window notices ([`crate::profile::Profile::modified`]).
//! - "Eco on battery" switches the GPU when the charger comes and goes, but
//!   never pulls the GPU from an app using it: it says so instead.
//!
//! One tray at a time (a named mutex). The window starts and stops it from
//! Settings, and the Run key starts it at sign-in ([`crate::hw::autostart`]).

pub mod menu;

#[cfg(windows)]
mod panel;
#[cfg(windows)]
mod win;

#[cfg(windows)]
pub use panel::main as panel_main;
#[cfg(windows)]
pub use win::{close_running, is_running, main, start};

#[cfg(not(windows))]
pub fn main() -> i32 {
    eprintln!("volt: the tray needs Windows");
    1
}

#[cfg(not(windows))]
pub fn panel_main() -> i32 {
    main()
}

#[cfg(not(windows))]
pub fn start() -> anyhow::Result<()> {
    anyhow::bail!("The tray needs Windows")
}

#[cfg(not(windows))]
pub fn close_running() {}

#[cfg(not(windows))]
pub fn is_running() -> bool {
    false
}
