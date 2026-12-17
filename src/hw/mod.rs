//! The engine: everything that talks to the hardware, the driver and
//! Windows. No UI; every call may block, so the viewer runs them on the
//! background executor.
//!
//! - [`asus`]: performance mode, GPU mode, battery limit, fans, power limits (ATK ACPI)
//! - [`nvml`]: live GPU readings, clock offsets, power limit (NVIDIA's nvml.dll)
//! - [`nvapi`]: the driver's global 3D settings (NVIDIA's nvapi64.dll)
//! - [`driver`]: the installed driver, the newest one, download and install
//! - [`display`]: the panel's refresh rate
//! - [`display_mode`]: NVIDIA's laptop display mode (Automatic Select, NVIDIA GPU only, Optimus)
//! - [`power`]: battery and charger
//! - [`background`]: NVIDIA's and ASUS's services and processes
//! - [`autostart`]: the Run key, for starting the tray or the window at sign-in
//! - [`elevate`]: running one step as administrator
//! - [`trust`]: Authenticode checks before anything runs elevated
//! - [`net`], [`dll`]: curl and run-time DLL loading

pub mod asus;
pub mod autostart;
pub mod background;
pub mod display;
pub mod display_mode;
pub mod dll;
pub mod driver;
pub mod elevate;
pub mod gpu_mode;
pub mod net;
pub mod nvapi;
pub mod nvml;
mod on_device;
pub mod power;
pub mod trust;
