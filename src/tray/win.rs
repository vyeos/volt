//! The tray's Win32 side: the hidden window, the icon, the menu, and what
//! each command does. Everything runs on the one thread that pumps messages;
//! the firmware answers in well under a millisecond, so nothing here needs
//! another.
//!
//! The panel ([`super::panel`], its own process) talks to this window with
//! messages: [`RUN`] carries a command's id and runs it here, so a GPU
//! switch asks its questions in one place; [`PANEL_CLOSED`] says the panel
//! went, so the click that closed it doesn't open it again.
//!
//! A question ([`confirm`]) has a message loop of its own, so messages keep
//! arriving here while a command is halfway through: [`with_tray`] leaves
//! them alone then.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_INFO, NIIF_RESPECT_QUIET_TIME, NIIF_WARNING,
    NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NOTIFY_ICON_INFOTIP_FLAGS,
    NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCSTR, PCWSTR, PWSTR, w};

use super::menu::{self, Command, Entry, State};
use crate::hw::asus::{Acpi, Fan, GpuMode};
use crate::hw::display_mode::Step;
use crate::hw::{background, display, gpu_mode, nvml, power};
use crate::profile::Profile;

/// Eco can't be had straight from Ultimate.
const ECO_LATER: &str = "The laptop started in Ultimate. Restart into Standard first, then pick Eco.";

const CLASS: PCWSTR = w!("VoltTray");
const CALLBACK: u32 = WM_APP + 1;
/// From the panel: run the command whose id is in wParam.
const RUN: u32 = WM_APP + 2;
/// From the panel: it closed.
const PANEL_CLOSED: u32 = WM_APP + 4;
/// What [`RUN`] answers: done, or a question is still open.
const RAN: isize = 1;
const BUSY: isize = 2;
/// The panel's window title, to find it.
pub const PANEL_TITLE: &str = "Volt quick settings";
// shellapi.h: a click (NIN_SELECT) and Enter or Space on the focused icon.
const NIN_SELECT: u32 = WM_USER;
const NIN_KEYSELECT: u32 = WM_USER | 1;
const ICON_ID: u32 = 1;
const WM_POWERBROADCAST_: u32 = 0x0218;
const PBT_APMPOWERSTATUSCHANGE_: usize = 0x000A;
const PBT_APMRESUMEAUTOMATIC_: usize = 0x0012;

/// What the tray keeps between messages.
struct Tray {
    hwnd: HWND,
    icon: HICON,
    acpi: Option<Acpi>,
    /// The charger as last seen, to act only when it changes.
    plugged_in: bool,
    tip_read: Option<Instant>,
    /// When the panel last closed: a click on the icon closes it (it loses
    /// focus) just before the click arrives here, and mustn't reopen it.
    panel_closed: Option<Instant>,
    /// Explorer's "the taskbar is back" message, to add the icon again.
    taskbar_created: u32,
}

thread_local! {
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
}

/// None before the tray is up, and while a command is asking its question.
fn with_tray<T>(f: impl FnOnce(&mut Tray) -> T) -> Option<T> {
    TRAY.with(|t| t.try_borrow_mut().ok()?.as_mut().map(f))
}

/// `volt --tray`. Returns when the tray quits.
pub fn main() -> i32 {
    match run() {
        Ok(()) => 0,
        Err(e) => {
            let text = wide(&format!("{e:#}"));
            // SAFETY: NUL-terminated strings that outlive the call.
            unsafe { MessageBoxW(None, PCWSTR(text.as_ptr()), w!("Volt"), MB_ICONWARNING | MB_OK) };
            1
        }
    }
}

fn run() -> Result<()> {
    // SAFETY: plain Win32 calls; the mutex handle lives as long as the process.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _mutex = CreateMutexW(None, true, w!("Local\\VoltTray")).context("Couldn't start the tray")?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return Ok(());
        }
        allow_dark_menus();

        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let class = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: instance, lpszClassName: CLASS, ..Default::default() };
        if RegisterClassW(&class) == 0 {
            anyhow::bail!("Couldn't register the tray's window");
        }
        // A hidden top-level window: a message-only one would miss the power
        // and taskbar broadcasts.
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            CLASS,
            w!("Volt tray"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )?;

        let size = GetSystemMetrics(SM_CXSMICON);
        // Resource 1 is the app icon build.rs embeds.
        let icon = LoadImageW(Some(instance), PCWSTR(std::ptr::without_provenance(1)), IMAGE_ICON, size, size, LR_DEFAULTCOLOR)
            .map(|h| HICON(h.0))
            .unwrap_or_else(|_| LoadIconW(None, IDI_APPLICATION).unwrap_or_default());

        let tray = Tray {
            hwnd,
            icon,
            acpi: Acpi::open().ok(),
            plugged_in: power::status().plugged_in,
            tip_read: None,
            panel_closed: None,
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
        };
        TRAY.with(|t| *t.borrow_mut() = Some(tray));
        add_icon();
        refresh_tip();
        // Started unplugged with "Eco on battery" on: act on it now.
        with_tray(|t| auto_switch(t, false));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if let Some(t) = TRAY.with(|t| t.borrow_mut().take()) {
            let _ = DestroyIcon(t.icon);
        }
    }
    Ok(())
}

/// Whether a tray is running for this user.
pub fn is_running() -> bool {
    // SAFETY: constant class name.
    unsafe { FindWindowW(CLASS, None).is_ok_and(|h| !h.is_invalid()) }
}

/// Starts the tray as its own process, if it isn't running.
pub fn start() -> Result<()> {
    if is_running() {
        return Ok(());
    }
    let exe = std::env::current_exe().context("Couldn't find volt.exe")?;
    std::process::Command::new(exe).arg("--tray").spawn().context("Couldn't start the tray")?;
    Ok(())
}

/// Asks a running tray to quit.
pub fn close_running() {
    // SAFETY: constant class name; WM_CLOSE carries nothing.
    unsafe {
        if let Ok(h) = FindWindowW(CLASS, None)
            && !h.is_invalid()
        {
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        CALLBACK => {
            let event = (lparam.0 & 0xFFFF) as u32;
            match event {
                NIN_SELECT | NIN_KEYSELECT => toggle_panel(),
                WM_CONTEXTMENU => {
                    let x = (wparam.0 & 0xFFFF) as i16 as i32;
                    let y = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
                    show_menu(x, y);
                }
                WM_MOUSEMOVE => refresh_tip(),
                _ => {}
            }
            LRESULT(0)
        }
        RUN => {
            // One question at a time.
            if with_tray(|_| ()).is_none() {
                return LRESULT(BUSY);
            }
            if let Some(command) = Command::from_id(wparam.0 as u32) {
                run_command(command);
            }
            after_command();
            LRESULT(RAN)
        }
        PANEL_CLOSED => {
            with_tray(|t| t.panel_closed = Some(Instant::now()));
            LRESULT(0)
        }
        WM_POWERBROADCAST_ => {
            if wparam.0 == PBT_APMPOWERSTATUSCHANGE_ || wparam.0 == PBT_APMRESUMEAUTOMATIC_ {
                with_tray(|t| auto_switch(t, true));
            }
            LRESULT(1)
        }
        WM_CLOSE => {
            // SAFETY: our own window.
            let _ = unsafe { DestroyWindow(hwnd) };
            LRESULT(0)
        }
        WM_DESTROY => {
            remove_icon(hwnd);
            // SAFETY: ends this thread's message loop.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => {
            if with_tray(|t| t.taskbar_created == msg && msg != 0).unwrap_or(false) {
                add_icon();
                return LRESULT(0);
            }
            // SAFETY: the default handling for everything else.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
    }
}

// The icon.

fn icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: ICON_ID,
        ..Default::default()
    }
}

fn add_icon() {
    with_tray(|t| {
        let mut nid = icon_data(t.hwnd);
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        nid.uCallbackMessage = CALLBACK;
        nid.hIcon = t.icon;
        fill(&mut nid.szTip, "Volt");
        nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        // SAFETY: a filled-in NOTIFYICONDATAW for our window.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_ADD, &nid);
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &nid);
        }
    });
}

fn remove_icon(hwnd: HWND) {
    // SAFETY: identifies our icon.
    let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &icon_data(hwnd)) };
}

/// The tooltip, read again at most every two seconds while the pointer is on the icon.
fn refresh_tip() {
    with_tray(|t| {
        if t.tip_read.is_some_and(|at| at.elapsed() < Duration::from_secs(2)) {
            return;
        }
        t.tip_read = Some(Instant::now());
        let state = read_state(t);
        let mut nid = icon_data(t.hwnd);
        nid.uFlags = NIF_TIP | NIF_SHOWTIP;
        fill(&mut nid.szTip, &menu::tooltip(&state));
        // SAFETY: identifies our icon.
        let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
    });
}

/// A notification from the icon (Windows shows it as a toast).
fn notify(t: &Tray, text: &str, warning: bool) {
    let mut nid = icon_data(t.hwnd);
    nid.uFlags = NIF_INFO;
    fill(&mut nid.szInfoTitle, "Volt");
    fill(&mut nid.szInfo, text);
    nid.dwInfoFlags = NOTIFY_ICON_INFOTIP_FLAGS((if warning { NIIF_WARNING } else { NIIF_INFO }).0 | NIIF_RESPECT_QUIET_TIME.0);
    // SAFETY: identifies our icon.
    let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
}

// Reading.

fn read_state(t: &Tray) -> State {
    read(t.acpi.as_ref())
}

/// Everything the panel and the menu show, read now.
pub fn read(acpi: Option<&Acpi>) -> State {
    let profile = Profile::load();
    let mut s = State {
        gpu_auto: profile.gpu_auto,
        refresh: display::primary().map(|d| (d.hz, d.rates)),
        power: power::status(),
        display: crate::hw::display_mode::read(),
        hidden: profile.tray_hidden.clone(),
        sign_in: crate::hw::autostart::at_sign_in(),
        ..Default::default()
    };
    if let Some(acpi) = acpi {
        s.asus = true;
        // Some firmware (a G14) won't say its profile or limit: use what was last set.
        s.perf_mode = acpi.perf_mode().or(profile.perf_mode);
        let gpu = gpu_mode::read(acpi);
        s.gpu_mode = gpu.mode;
        s.gpu_pending = gpu.pending;
        s.has_mux = acpi.has_mux();
        s.battery_limit = acpi.battery_limit().or(profile.battery_limit);
        s.overdrive = acpi.overdrive();
        s.cpu_temp = acpi.temp(crate::hw::asus::dev::TEMP_CPU);
        s.gpu_temp = acpi.temp(crate::hw::asus::dev::TEMP_GPU);
        s.fans = [Fan::Cpu, Fan::Gpu, Fan::Mid]
            .into_iter()
            .filter(|f| acpi.has_fan(*f))
            .map(|f| (f, acpi.fan_rpm(f)))
            .collect();
    }
    s
}

// The menu.

fn show_menu(x: i32, y: i32) {
    let Some((hwnd, entries)) = with_tray(|t| (t.hwnd, menu::entries(&read_state(t)))) else { return };
    // SAFETY: the menu is built, shown and destroyed here; the window is ours.
    let picked = unsafe {
        let Ok(hmenu) = build_menu(&entries) else { return };
        // Without this the menu stays open when you click elsewhere (KB135788).
        let _ = SetForegroundWindow(hwnd);
        let align = if GetSystemMetrics(SM_MENUDROPALIGNMENT) != 0 { TPM_RIGHTALIGN } else { TPM_LEFTALIGN };
        let flags = TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_RETURNCMD | TPM_NONOTIFY | align;
        let id = TrackPopupMenuEx(hmenu, flags.0, x, y, hwnd, None).0 as u32;
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(hmenu);
        id
    };
    if let Some(command) = Command::from_id(picked) {
        run_command(command);
    }
    after_command();
}

/// The tooltip is out of date, and the charger may have come or gone while a
/// question was open.
fn after_command() {
    with_tray(|t| {
        t.tip_read = None;
        auto_switch(t, true);
    });
}

/// # Safety
/// Returns a menu the caller must destroy (submenus go with it).
unsafe fn build_menu(entries: &[Entry]) -> windows::core::Result<HMENU> {
    unsafe {
        let hmenu = CreatePopupMenu()?;
        for (pos, entry) in entries.iter().enumerate() {
            let mut text = wide(match entry {
                Entry::Separator => "",
                Entry::Label(label) | Entry::Submenu(label, _) => label,
                Entry::Item(item) => &item.text,
            });
            let mut mii = MENUITEMINFOW { cbSize: size_of::<MENUITEMINFOW>() as u32, ..Default::default() };
            match entry {
                Entry::Separator => {
                    mii.fMask = MIIM_FTYPE;
                    mii.fType = MFT_SEPARATOR;
                }
                Entry::Label(_) => {
                    mii.fMask = MIIM_STRING | MIIM_STATE;
                    mii.fState = MFS_DISABLED;
                    mii.dwTypeData = PWSTR(text.as_mut_ptr());
                }
                Entry::Item(item) => {
                    mii.fMask = MIIM_ID | MIIM_STRING | MIIM_STATE | MIIM_FTYPE;
                    mii.fType = if item.radio { MFT_RADIOCHECK } else { MFT_STRING };
                    let mut state = MFS_ENABLED;
                    if item.checked {
                        state |= MFS_CHECKED;
                    }
                    if !item.enabled {
                        state |= MFS_DISABLED;
                    }
                    if item.default {
                        state |= MFS_DEFAULT;
                    }
                    mii.fState = state;
                    mii.wID = item.command.id();
                    mii.dwTypeData = PWSTR(text.as_mut_ptr());
                }
                Entry::Submenu(_, sub) => {
                    mii.fMask = MIIM_STRING | MIIM_SUBMENU;
                    mii.hSubMenu = build_menu(sub)?;
                    mii.dwTypeData = PWSTR(text.as_mut_ptr());
                }
            }
            // The menu copies the text; `text` outlives the call.
            InsertMenuItemW(hmenu, pos as u32, true, &mii)?;
        }
        Ok(hmenu)
    }
}

// Commands.

fn run_command(command: Command) {
    match command {
        Command::Open => open_volt(None),
        Command::Quit => close_running(),
        Command::Perf(mode) => {
            let mut p = Profile::load();
            p.perf_mode = Some(mode);
            let _ = p.save();
            with_tray(|t| {
                if let Some(acpi) = &t.acpi {
                    // The profile's curves and limits go with the mode (the firmware drops them).
                    let failed = crate::tasks::apply_laptop(acpi, &p);
                    if !failed.is_empty() {
                        notify(t, &format!("Didn't take: {}", failed.join(", ")), true);
                    }
                }
            });
        }
        Command::Gpu(mode) => {
            // Picking a mode by hand ends the automatic switching, as in G-Helper.
            let mut p = Profile::load();
            if p.gpu_auto {
                p.gpu_auto = false;
                let _ = p.save();
            }
            with_tray(|t| switch_gpu(t, mode, true));
        }
        Command::Display(want) => {
            with_tray(|t| {
                let state = read_state(t);
                match state.display_route(want) {
                    Ok(Some(Step::Gpu(mode))) => {
                        let mut p = Profile::load();
                        if p.gpu_auto {
                            p.gpu_auto = false;
                            let _ = p.save();
                        }
                        switch_gpu(t, mode, true);
                    }
                    Ok(Some(Step::Nvidia(mode))) => {
                        if let Err(e) = crate::tasks::run_apart(&crate::tasks::Task::DisplayMode(mode)) {
                            notify(t, &format!("{e:#}"), true);
                        }
                    }
                    Ok(None) => {}
                    Err(why) => notify(t, why, false),
                }
            });
        }
        Command::GpuAuto => {
            let mut p = Profile::load();
            p.gpu_auto = !p.gpu_auto;
            let _ = p.save();
            if p.gpu_auto {
                with_tray(|t| {
                    t.plugged_in = power::status().plugged_in;
                    auto_switch(t, false);
                });
            }
        }
        Command::Battery(percent) => {
            with_tray(|t| {
                let Some(acpi) = &t.acpi else { return };
                if acpi.set_battery_limit(percent) {
                    let mut p = Profile::load();
                    p.battery_limit = Some(percent);
                    let _ = p.save();
                } else {
                    notify(t, "The firmware didn't take the charge limit.", true);
                }
            });
        }
        Command::Overdrive => {
            with_tray(|t| {
                let Some(acpi) = &t.acpi else { return };
                let on = !acpi.overdrive().unwrap_or(false);
                if acpi.set_overdrive(on) {
                    let mut p = Profile::load();
                    p.overdrive = Some(on);
                    let _ = p.save();
                } else {
                    notify(t, "The panel didn't take the change.", true);
                }
            });
        }
        Command::Refresh(hz) => {
            if let Some(d) = display::primary()
                && let Err(e) = display::set_rate(&d.device, hz)
            {
                with_tray(|t| notify(t, &format!("{e:#}"), true));
            }
        }
    }
}

/// The names of the apps using the NVIDIA GPU (opening NVML wakes it for a moment).
fn gpu_users() -> Vec<String> {
    let Ok(gpu) = nvml::Nvml::open() else { return Vec::new() };
    let own = std::process::id();
    menu::gpu_users(gpu.processes().into_iter().filter(|pid| *pid != own).filter_map(background::process_name))
}

/// Switches the GPU mode. `asked` is a person picking it from the menu, who
/// can be asked; otherwise (on the charger's say) nothing is asked and an app
/// using the GPU keeps it on.
fn switch_gpu(t: &mut Tray, mode: GpuMode, asked: bool) {
    let Some(acpi) = &t.acpi else { return };
    let now = gpu_mode::read(acpi);
    let plan = now.plan(mode);
    if plan.steps.is_empty() {
        if asked && plan.lands != mode {
            notify(t, ECO_LATER, false);
        }
        return;
    }

    if plan.lands == GpuMode::Eco {
        let users = gpu_users();
        if !users.is_empty() {
            if !asked {
                notify(
                    t,
                    &format!("The NVIDIA GPU stayed on: {} is using it.", users.join(", ")),
                    false,
                );
                return;
            }
            let text = format!(
                "These apps are using the NVIDIA GPU: {}.\n\nTurning it off may close them or lose their graphics. Turn it off anyway?",
                users.join(", ")
            );
            if !confirm(t.hwnd, "Turn the NVIDIA GPU off?", &text) {
                return;
            }
        }
    }
    if plan.needs_restart && asked {
        let text = match plan.lands {
            GpuMode::Ultimate => "The panel connects straight to the NVIDIA GPU: smoother games, shorter battery life. It starts after a restart.",
            lands if lands != mode => "The panel goes back to the integrated GPU after a restart, in Standard. You can pick Eco then.",
            _ => "The panel goes back to the integrated GPU. It starts after a restart.",
        };
        if !confirm(t.hwnd, &format!("Switch to {}?", plan.lands.name()), text) {
            return;
        }
    }

    let Some(acpi) = &t.acpi else { return };
    if !gpu_mode::switch(acpi, &plan) {
        let why = if plan.lands == GpuMode::Eco {
            "The firmware kept the NVIDIA GPU on. Close the apps using it and try again."
        } else {
            "The firmware didn't take the GPU mode."
        };
        notify(t, why, true);
        return;
    }
    if plan.needs_restart {
        let text = format!("{} mode starts after a restart. Save your work first.", plan.lands.name());
        if asked && confirm(t.hwnd, "Restart now?", &text) {
            let _ = crate::hw::net::system_tool("shutdown").args(["/r", "/t", "0"]).spawn();
        }
    } else if !asked {
        let text = if mode == GpuMode::Eco { "NVIDIA GPU off: on battery" } else { "NVIDIA GPU on: plugged in" };
        notify(t, text, false);
    }
}

/// "Eco on battery": after the charger changed (or on start), switch if needed.
fn auto_switch(t: &mut Tray, only_on_change: bool) {
    let plugged = power::status().plugged_in;
    if only_on_change && plugged == t.plugged_in {
        return;
    }
    t.plugged_in = plugged;
    if !Profile::load().gpu_auto {
        return;
    }
    let Some(now) = t.acpi.as_ref().map(gpu_mode::read) else { return };
    if now.pending.is_some() {
        return;
    }
    if let Some(target) = menu::auto_target(plugged, now.mode) {
        switch_gpu(t, target, false);
    }
}

fn confirm(owner: HWND, title: &str, text: &str) -> bool {
    let (title, text) = (wide(title), wide(text));
    // SAFETY: NUL-terminated strings that outlive the call.
    let r = unsafe {
        MessageBoxW(
            Some(owner),
            PCWSTR(text.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_YESNO | MB_ICONQUESTION | MB_SETFOREGROUND | MB_TOPMOST | MB_DEFBUTTON2,
        )
    };
    r == IDYES
}

// The panel.

/// Opens the panel, or closes it if it's open.
fn toggle_panel() {
    if let Some(hwnd) = find_window(|title| title == PANEL_TITLE) {
        // SAFETY: a window just found; WM_CLOSE carries nothing.
        let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        return;
    }
    if with_tray(|t| t.panel_closed.is_some_and(|at| at.elapsed() < Duration::from_millis(400))).unwrap_or(false) {
        return;
    }
    let Ok(exe) = std::env::current_exe() else { return };
    // The click gave this process the right to bring a window forward; pass it on.
    // SAFETY: no pointers.
    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(ASFW_ANY) };
    let _ = std::process::Command::new(exe).arg("--panel").spawn();
}

fn tray_window() -> Option<HWND> {
    // SAFETY: constant class name.
    unsafe { FindWindowW(CLASS, None).ok().filter(|h| !h.is_invalid()) }
}

/// From the panel: runs a command in the tray and waits for it (a GPU switch
/// may ask a question first, and moving the screen to the other GPU takes
/// seconds). Says why when the tray didn't run it.
pub fn send(command: Command) -> Result<(), &'static str> {
    const GONE: &str = "The tray isn't running. Start it from Volt's Tray page.";
    let Some(hwnd) = tray_window() else { return Err(GONE) };
    // SAFETY: plain message to a window that may go away; the timeout covers that.
    let (sent, result) = unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        // The tray's questions should come to the front.
        let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid);
        let mut result = 0usize;
        // Not SMTO_ABORTIFHUNG: after five busy seconds Windows calls the
        // tray hung, and a display mode switch can take longer than that.
        let sent = SendMessageTimeoutW(
            hwnd,
            RUN,
            WPARAM(command.id() as usize),
            LPARAM(0),
            SMTO_NORMAL | SMTO_ERRORONEXIT,
            600_000,
            Some(&mut result),
        );
        (sent.0 != 0, result as isize)
    };
    match result {
        _ if !sent => Err(GONE),
        BUSY => Err("Volt is waiting for an answer to another question first."),
        _ => Ok(()),
    }
}

/// From the panel, as it closes.
pub fn panel_closed() {
    if let Some(hwnd) = tray_window() {
        // SAFETY: no pointers.
        let _ = unsafe { PostMessageW(Some(hwnd), PANEL_CLOSED, WPARAM(0), LPARAM(0)) };
    }
}

/// Brings an open Volt window forward, or opens one at `page` (a page's slug).
pub fn open_volt(page: Option<&str>) {
    if let Some(hwnd) = find_window(|title| title == "Volt" || title.ends_with("· Volt")) {
        // SAFETY: a window handle just found; the tray was just clicked, so it may take the foreground.
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(hwnd);
        }
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).args(page).spawn();
    }
}

/// A visible window of another volt.exe whose title passes `matches`.
fn find_window(matches: fn(&str) -> bool) -> Option<HWND> {
    struct Search {
        matches: fn(&str) -> bool,
        found: Option<HWND>,
    }
    unsafe extern "system" fn each(hwnd: HWND, search: LPARAM) -> BOOL {
        // SAFETY: `search` points at the Search below for the length of EnumWindows.
        unsafe {
            let search = &mut *(search.0 as *mut Search);
            if !IsWindowVisible(hwnd).as_bool() {
                return BOOL(1);
            }
            let mut buf = [0u16; 256];
            let n = GetWindowTextW(hwnd, &mut buf).max(0) as usize;
            let title = String::from_utf16_lossy(&buf[..n]);
            if !(search.matches)(&title) {
                return BOOL(1);
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == std::process::id()
                || !background::process_name(pid).is_some_and(|n| n.eq_ignore_ascii_case("volt.exe"))
            {
                return BOOL(1);
            }
            search.found = Some(hwnd);
            BOOL(0)
        }
    }
    let mut search = Search { matches, found: None };
    // SAFETY: the callback writes only to `search`, which outlives the call.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut search as *mut _ as isize)) };
    search.found
}

/// Lets the menu follow Windows' dark mode. The calls are uxtheme's unnamed
/// exports (ordinals 135 and 136, Windows 10 1903 on); where they're missing
/// the menu is simply light.
unsafe fn allow_dark_menus() {
    unsafe {
        let Ok(uxtheme) = LoadLibraryW(w!("uxtheme.dll")) else { return };
        // SetPreferredAppMode(AllowDark = 1), then FlushMenuThemes().
        if let Some(set_mode) = GetProcAddress(uxtheme, PCSTR(135 as *const u8)) {
            let set_mode: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set_mode);
            set_mode(1);
        }
        if let Some(flush) = GetProcAddress(uxtheme, PCSTR(136 as *const u8)) {
            let flush: unsafe extern "system" fn() = std::mem::transmute(flush);
            flush();
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Copies `s` into a fixed UTF-16 field, cut to fit with its NUL.
fn fill(dst: &mut [u16], s: &str) {
    let text = menu::truncate(s, dst.len() - 1);
    let units: Vec<u16> = text.encode_utf16().collect();
    dst[..units.len()].copy_from_slice(&units);
    dst[units.len()] = 0;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The native menu has what the model says, with the same ids and checks.
    #[test]
    fn native_menu_matches_the_model() {
        let entries = menu::entries(&menu::sample());
        // SAFETY: the menu is built, read and destroyed here.
        unsafe {
            let hmenu = build_menu(&entries).expect("menu");
            check(hmenu, &entries);
            DestroyMenu(hmenu).expect("destroy");
        }
    }

    unsafe fn check(hmenu: HMENU, entries: &[Entry]) {
        unsafe {
            assert_eq!(GetMenuItemCount(Some(hmenu)), entries.len() as i32);
            for (pos, entry) in entries.iter().enumerate() {
                let mut mii = MENUITEMINFOW {
                    cbSize: size_of::<MENUITEMINFOW>() as u32,
                    fMask: MIIM_ID | MIIM_STATE | MIIM_FTYPE | MIIM_SUBMENU,
                    ..Default::default()
                };
                GetMenuItemInfoW(hmenu, pos as u32, true, &mut mii).expect("item");
                match entry {
                    Entry::Separator => assert!(mii.fType.contains(MFT_SEPARATOR)),
                    Entry::Label(_) => assert!(mii.fState.contains(MFS_DISABLED)),
                    Entry::Item(item) => {
                        assert_eq!(mii.wID, item.command.id());
                        assert_eq!(mii.fState.contains(MFS_CHECKED), item.checked, "{}", item.text);
                        assert_eq!(mii.fType.contains(MFT_RADIOCHECK), item.radio, "{}", item.text);
                        assert_eq!(mii.fState.contains(MFS_DEFAULT), item.default, "{}", item.text);
                    }
                    Entry::Submenu(_, sub) => {
                        assert!(!mii.hSubMenu.is_invalid());
                        check(mii.hSubMenu, sub);
                    }
                }
            }
        }
    }

    #[test]
    fn fixed_fields_are_cut_to_fit() {
        let mut tip = [0xFFFFu16; 128];
        fill(&mut tip, &"x".repeat(300));
        assert_eq!(tip[126], 'x' as u16);
        assert_eq!(tip[127], 0);
        let mut title = [0xFFFFu16; 64];
        fill(&mut title, "Volt");
        assert_eq!(&title[..5], &[86, 111, 108, 116, 0]);
    }
}
