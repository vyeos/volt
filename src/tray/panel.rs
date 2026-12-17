//! The tray's panel: `volt --panel`, what a click on the icon opens. Big
//! tiles for the power profile, GPU mode, NVIDIA's display mode, the screen
//! and the charge limit, with the temperatures and fans beside them, in the
//! manner of G-Helper's window.
//!
//! It is its own short-lived process: the tray stays a couple of MB and
//! never loads GPUI. The panel opens above the icon, reads the hardware
//! every two seconds while it is open, and quits when it loses focus, on
//! Esc, or on a second click on the icon.
//!
//! Changes go through the tray ([`super::win::send`]), which runs them as
//! its menu would: one place asks before a GPU switch and shows what failed.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{prelude::*, *};

use super::menu::{Command, Section, State};
use super::win;
use crate::assets::{Assets, LOGO};
use crate::family::file;
use crate::family::kit::{self, Kind, button, icon, icon_button, mono, one_line, tip, toggle};
use crate::hw::asus::{Acpi, BATTERY_LIMITS, Fan, GpuMode, PerfMode};
use crate::hw::autostart::{self, SignIn};
use crate::hw::display_mode::DisplayMode;
use crate::theme::{self, fs, r};

const WIDTH: f32 = 404.0;
const PAD: f32 = 16.0;
/// A tile with an icon over its word, and one with a word alone.
const TALL: f32 = 60.0;
const SHORT: f32 = 34.0;
const EVERY: Duration = Duration::from_secs(2);

actions!(panel, [Close]);

/// `volt --panel`.
pub fn main() -> i32 {
    let acpi = Acpi::open().ok().map(Arc::new);
    let state = win::read(acpi.as_deref());

    Application::new().with_assets(Assets).run(move |cx: &mut App| {
        theme::set(&file::State::load(crate::APP.slug).theme, crate::APP.accent, cx);
        cx.bind_keys([KeyBinding::new("escape", Close, Some("Panel"))]);
        cx.on_window_closed(|cx| cx.quit()).detach();

        // Where it will sit; the first frame puts it exactly above the taskbar.
        let height = px(estimate_height(&state));
        let bounds = match cx.primary_display() {
            Some(d) => {
                let b = d.bounds();
                Bounds::new(point(b.right() - px(WIDTH + 12.), b.bottom() - height - px(60.)), size(px(WIDTH), height))
            }
            None => Bounds::centered(None, size(px(WIDTH), height), cx),
        };
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(win::PANEL_TITLE.into()),
                appears_transparent: true,
                traffic_light_position: None,
            }),
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            focus: true,
            show: true,
            app_id: Some("volt".into()),
            ..Default::default()
        };
        let opened = cx.open_window(options, |window, cx| {
            let view = cx.new(|cx| Panel::new(state, acpi, window, cx));
            window.focus(&view.read(cx).focus);
            view
        });
        if opened.is_err() {
            cx.quit();
        }
        cx.activate(true);
    });
    0
}

/// About how tall the panel is, so the first frame is near its place.
fn estimate_height(s: &State) -> f32 {
    let mut h = PAD * 2.0 + 30.0 + 16.0 + 47.0; // padding, top bar, footer
    let section = |tiles: f32| 20.0 + 8.0 + tiles + 16.0;
    if s.asus && s.shows(Section::Perf) {
        h += section(TALL);
    }
    if s.gpu_mode.is_some() && s.shows(Section::Gpu) {
        h += section(TALL);
    }
    if s.display.is_some() && s.shows(Section::DisplayMode) {
        h += section(TALL);
    }
    if s.shows(Section::Screen) {
        h += section(SHORT);
    }
    if s.asus && s.shows(Section::Battery) {
        h += section(SHORT);
    }
    h
}

struct Panel {
    focus: FocusHandle,
    state: State,
    acpi: Option<Arc<Acpi>>,
    model: Option<String>,
    /// The two GPUs' names, for which one drives the screen.
    gpus: crate::hw::display_mode::GpuNames,
    /// Why the last change didn't take, or what to do instead.
    message: Option<SharedString>,
    /// A change on its way to the tray: tiles wait for it.
    busy: bool,
    /// "Start at sign-in" was just flipped: its knob slides.
    sign_in_moved: bool,
    /// The content's height as last laid out, to fit the window to it.
    content_height: Rc<Cell<f32>>,
    fitted: f32,
    closing: bool,
    _poll: Task<()>,
    _watch: Task<()>,
    _activation: Subscription,
}

impl Panel {
    fn new(state: State, acpi: Option<Arc<Acpi>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.close(cx);
            }
        });
        // Windows lets a window come forward only with the click's say-so.
        // Without it the panel opens inactive and never hears that you
        // clicked elsewhere, so it watches what is in front instead: once
        // that changes to anything but itself, it goes.
        let own = hwnd(window);
        let in_front = foreground();
        let watch = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(250)).await;
                let now = foreground();
                if now != 0 && now != in_front && Some(now) != own {
                    this.update(cx, |p, cx| p.close(cx)).ok();
                    return;
                }
            }
        });
        let poll = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(EVERY).await;
                let Ok(acpi) = this.update(cx, |p, _| p.acpi.clone()) else { return };
                let state = cx.background_spawn(async move { win::read(acpi.as_deref()) }).await;
                if this.update(cx, |p, cx| p.took(state, cx)).is_err() {
                    return;
                }
            }
        });
        Panel {
            focus: cx.focus_handle(),
            state,
            acpi,
            model: model_name(),
            gpus: crate::hw::display_mode::gpu_names(),
            message: None,
            busy: false,
            sign_in_moved: false,
            content_height: Rc::new(Cell::new(0.0)),
            fitted: 0.0,
            closing: false,
            _poll: poll,
            _watch: watch,
            _activation: activation,
        }
    }

    fn took(&mut self, state: State, cx: &mut Context<Self>) {
        if !self.busy && state != self.state {
            self.state = state;
            cx.notify();
        }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if self.closing {
            return;
        }
        self.closing = true;
        win::panel_closed();
        cx.quit();
    }

    /// Sends a command to the tray, showing `guess` until the hardware says.
    fn send(&mut self, command: Command, guess: impl FnOnce(&mut State), cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        guess(&mut self.state);
        self.busy = true;
        self.message = None;
        cx.notify();
        let acpi = self.acpi.clone();
        cx.spawn(async move |this, cx| {
            let (sent, state) = cx
                .background_spawn(async move {
                    let sent = win::send(command);
                    (sent, win::read(acpi.as_deref()))
                })
                .await;
            this.update(cx, |p, cx| {
                p.busy = false;
                p.state = state;
                if let Err(why) = sent {
                    p.message = Some(why.into());
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn set_sign_in(&mut self, on: bool, cx: &mut Context<Self>) {
        let what = if on { SignIn::Tray } else { SignIn::Nothing };
        self.sign_in_moved = true;
        match autostart::set_at_sign_in(what) {
            Ok(()) => self.state.sign_in = what,
            Err(e) => self.message = Some(format!("{e:#}").into()),
        }
        cx.notify();
    }

    fn open_volt(&mut self, page: Option<&'static str>, cx: &mut Context<Self>) {
        win::open_volt(page);
        self.close(cx);
    }

    /// Fits the window to its content, above the taskbar, on top. As GPUI
    /// does for its own resizes, the move happens outside the update: Windows
    /// answers it with messages GPUI handles itself.
    fn fit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let h = self.content_height.get();
        if h <= 0.0 || (h - self.fitted).abs() < 0.5 {
            return;
        }
        self.fitted = h;
        let Some(hwnd) = hwnd(window) else { return };
        cx.spawn(async move |_, _| place(hwnd, WIDTH, h)).detach();
    }
}

impl Render for Panel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.state.clone();
        let readings = s.shows(Section::Readings);
        let enabled = !self.busy;
        let measured = self.content_height.clone();
        let this = cx.entity().downgrade();

        let mut body = div().flex().flex_col().gap(px(16.));

        // Power profile.
        if s.asus && s.shows(Section::Perf) {
            let right = readings.then(|| join([s.cpu_temp.map(|t| format!("CPU {t}°C")), s.fan(Fan::Cpu).map(|r| format!("{r} rpm"))]));
            body = body.child(group(
                "gauge-mid",
                "Power profile",
                s.perf_mode.map(|m| m.name().to_string()),
                right.flatten(),
                PerfMode::ALL.into_iter().map(|m| {
                    tile(SharedString::from(format!("perf-{}", m.slug())), Some(m.icon()), m.name(), s.perf_mode == Some(m), enabled)
                        .on_click(cx.listener(move |p, _, _, cx| {
                            p.send(Command::Perf(m), |s| s.perf_mode = Some(m), cx)
                        }))
                        .into_any_element()
                }),
            ));
        }

        // GPU mode.
        if let Some(gpu) = s.gpu_mode
            && s.shows(Section::Gpu)
        {
            let shown = s.gpu_shown().unwrap_or(gpu);
            let value = match (s.gpu_auto && shown != GpuMode::Ultimate, s.gpu_pending) {
                (_, Some(p)) => format!("{} after restart", p.name()),
                (true, None) => format!("Optimized · {}", shown.name()),
                (false, None) => shown.name().to_string(),
            };
            let right = readings.then(|| join([s.gpu_temp.map(|t| format!("GPU {t}°C")), s.fan(Fan::Gpu).map(|r| format!("{r} rpm"))]));
            let mut tiles: Vec<AnyElement> = GpuMode::ALL
                .into_iter()
                .filter(|m| *m != GpuMode::Ultimate || s.has_mux)
                .map(|m| {
                    let icon = match m {
                        GpuMode::Eco => "leaf",
                        GpuMode::Standard => "gpu",
                        GpuMode::Ultimate => "bolt",
                    };
                    let selected = shown == m && !(s.gpu_auto && shown != GpuMode::Ultimate);
                    tile(SharedString::from(format!("gpu-{}", m.name())), Some(icon), m.name(), selected, enabled)
                        .tooltip(tip(gpu_tip(m), None))
                        .on_click(cx.listener(move |p, _, _, cx| p.send(Command::Gpu(m), |s| s.gpu_auto = false, cx)))
                        .into_any_element()
                })
                .collect();
            let can_auto = shown != GpuMode::Ultimate;
            let auto_on = s.gpu_auto && can_auto;
            tiles.push(
                tile("gpu-auto", Some("plug"), "Optimized", auto_on, enabled && can_auto)
                    .tooltip(tip("Eco on battery, Standard plugged in", None))
                    .when(can_auto && !auto_on, |t| {
                        t.on_click(cx.listener(|p, _, _, cx| p.send(Command::GpuAuto, |s| s.gpu_auto = true, cx)))
                    })
                    .into_any_element(),
            );
            body = body.child(group("gpu", "GPU mode", Some(value), right.flatten(), tiles));
        }

        // NVIDIA's display mode.
        if let Some(mode) = s.display_mode()
            && s.shows(Section::DisplayMode)
        {
            // The GPU driving the screen now.
            let right = s.display.and_then(|d| d.on_nvidia).and_then(|nv| self.gpus.driving(nv)).map(str::to_string);
            body = body.child(group(
                "screen",
                "Display mode",
                Some(mode.name().to_string()),
                right,
                DisplayMode::ALL.into_iter().map(|d| {
                    let icon = match d {
                        DisplayMode::Automatic => "refresh",
                        DisplayMode::NvidiaOnly => "bolt",
                        DisplayMode::Optimus => "chip",
                    };
                    let route = s.display_route(d);
                    let why = match &route {
                        Err(why) if d != mode => Some(*why),
                        _ => None,
                    };
                    let note = match (d, &route) {
                        (_, Err(why)) if d != mode => why.to_string(),
                        (_, Ok(Some(crate::hw::display_mode::Step::Gpu(g)))) => {
                            format!("{} GPU mode, after a restart.", g.name())
                        }
                        _ => d.name().to_string(),
                    };
                    tile(SharedString::from(format!("display-{}", d.short())), Some(icon), d.short(), d == mode, enabled && why.is_none())
                        .tooltip(tip(note, None))
                        .when(d != mode && why.is_none(), |t| {
                            t.on_click(cx.listener(move |p, _, _, cx| p.send(Command::Display(d), |_| {}, cx)))
                        })
                        .into_any_element()
                }),
            ));
        }

        // The screen.
        if s.shows(Section::Screen) {
            let mut tiles: Vec<AnyElement> = Vec::new();
            if let Some((hz, rates)) = &s.refresh
                && rates.len() > 1
            {
                let current = *hz;
                tiles.extend(rates.iter().copied().map(|r| {
                    tile(SharedString::from(format!("hz-{r}")), None, format!("{r} Hz"), r == current, enabled)
                        .on_click(cx.listener(move |p, _, _, cx| {
                            p.send(Command::Refresh(r), |s| {
                                if let Some((hz, _)) = &mut s.refresh {
                                    *hz = r;
                                }
                            }, cx)
                        }))
                        .into_any_element()
                }));
            }
            if let Some(on) = s.overdrive {
                tiles.push(
                    tile("overdrive", None, "Overdrive", on, enabled)
                        .tooltip(tip("Faster pixel response", None))
                        .on_click(cx.listener(move |p, _, _, cx| p.send(Command::Overdrive, |s| s.overdrive = Some(!on), cx)))
                        .into_any_element(),
                );
            }
            if !tiles.is_empty() {
                let value = s.refresh.as_ref().map(|(hz, _)| format!("{hz} Hz"));
                let right = readings.then(|| s.fan(Fan::Mid).map(|r| format!("Mid fan {r} rpm"))).flatten();
                body = body.child(group("laptop", "Screen", value, right, tiles));
            }
        }

        // Battery.
        if s.asus && s.shows(Section::Battery) {
            let right = readings.then(|| super::menu::battery_line(&s.power)).flatten();
            body = body.child(group(
                "battery",
                "Charge limit",
                s.battery_limit.map(|p| format!("{p}%")),
                right,
                BATTERY_LIMITS.into_iter().map(|pct| {
                    tile(SharedString::from(format!("bat-{pct}")), None, format!("{pct}%"), s.battery_limit == Some(pct), enabled)
                        .on_click(cx.listener(move |p, _, _, cx| {
                            p.send(Command::Battery(pct), |s| s.battery_limit = Some(pct), cx)
                        }))
                        .into_any_element()
                }),
            ));
        }

        if let Some(message) = self.message.clone() {
            body = body.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .text_size(fs(12.5))
                    .line_height(px(18.))
                    .text_color(theme::text_muted())
                    .child(div().mt(px(2.)).child(icon("alert", 14., theme::text_faint())))
                    .child(div().flex_1().min_w_0().child(message)),
            );
        }

        let starts = s.sign_in == SignIn::Tray;
        let top = div()
            .h(px(30.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(img(LOGO).flex_none().size(px(20.)))
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Volt"))
            .child(one_line(self.model.clone().unwrap_or_default()).flex_1().text_color(theme::text_faint()))
            .child(
                icon_button("panel-settings", "settings", false, true)
                    .tooltip(tip("Choose what shows here", None))
                    .on_click(cx.listener(|p, _, _, cx| p.open_volt(Some("tray"), cx))),
            )
            .child(
                icon_button("panel-open", "external", false, true)
                    .tooltip(tip("Open Volt", None))
                    .on_click(cx.listener(|p, _, _, cx| p.open_volt(None, cx))),
            );
        let footer = div()
            .pt(px(14.))
            .border_t_1()
            .border_color(theme::border())
            .h(px(47.))
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                toggle("panel-sign-in", starts, self.sign_in_moved)
                    .on_click(cx.listener(move |p, _, _, cx| p.set_sign_in(!starts, cx))),
            )
            .child(div().flex_1().text_color(theme::text_muted()).child("Start at sign-in"))
            .child(button("panel-quit", "Quit tray", Kind::Quiet, true).on_click(cx.listener(|p, _, _, cx| {
                let _ = win::send(Command::Quit);
                p.close(cx);
            })));
        let content = div()
            .relative()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(16.))
            .p(px(PAD))
            // Its laid-out height, for fitting the window to it.
            .child(
                canvas(move |bounds, _, _| measured.set(f32::from(bounds.size.height)), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .child(top)
            .child(body)
            .child(footer);

        // Not `kit::window_root`: a pop-up has no title bar and nothing to resize.
        div()
            .id("panel")
            .key_context("Panel")
            .track_focus(&self.focus)
            .on_action(cx.listener(|p, _: &Close, _, cx| p.close(cx)))
            .size_full()
            .overflow_hidden()
            .bg(theme::window())
            .font_family(theme::ui_font())
            .text_size(fs(13.))
            .text_color(theme::text())
            .child(content)
            // After a frame whose height changed, fit the window again.
            .child(canvas(|_, _, _| {}, move |_, _, window, cx| {
                let this = this.clone();
                window.defer(cx, move |window, cx| {
                    this.update(cx, |p, cx| p.fit(window, cx)).ok();
                });
            }))
    }
}

/// A titled group of tiles: an icon, a name and its value on the left,
/// readings on the right, the tiles below in one row.
fn group(
    name: &'static str,
    title: &'static str,
    value: Option<String>,
    right: Option<String>,
    tiles: impl IntoIterator<Item = AnyElement>,
) -> Div {
    let head = div()
        .h(px(20.))
        .flex()
        .items_center()
        .gap(px(7.))
        .child(icon(name, 15., theme::text_muted()))
        .child(kit::heading(title))
        .when_some(value, |d, v| d.child(one_line(v).text_size(fs(12.)).text_color(theme::accent())))
        .child(div().flex_1())
        .when_some(right, |d, r| d.child(mono(11.).flex_none().text_color(theme::text_faint()).child(r)));
    div().flex().flex_col().gap(px(8.)).child(head).child(div().flex().gap(px(7.)).children(tiles))
}

/// One of a group's choices: an icon over a word, or a word alone.
fn tile(
    id: impl Into<ElementId>,
    name: Option<&'static str>,
    text: impl Into<SharedString>,
    selected: bool,
    enabled: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex_1()
        .min_w_0()
        .h(px(if name.is_some() { TALL } else { SHORT }))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(5.))
        .rounded(r(if name.is_some() { 12. } else { 9. }))
        .text_size(fs(12.5))
        .map(|d| {
            if selected {
                d.bg(theme::accent_subtle()).font_weight(FontWeight::SEMIBOLD)
            } else {
                d.bg(theme::fill()).text_color(theme::text_muted())
            }
        })
        .when(enabled && !selected, |d| {
            d.cursor_pointer()
                .hover(|s| s.bg(theme::hover()).text_color(theme::text()))
                .active(|s| s.bg(theme::active()))
        })
        .when(!enabled && !selected, |d| d.opacity(0.4))
        .when_some(name, |d, name| {
            d.child(icon(name, 18., if selected { theme::accent() } else { theme::text_muted() }))
        })
        .child(div().truncate().child(text.into()))
}

fn gpu_tip(m: GpuMode) -> &'static str {
    match m {
        GpuMode::Eco => "NVIDIA GPU off: longest battery life",
        GpuMode::Standard => "NVIDIA GPU wakes for games",
        GpuMode::Ultimate => "Panel on the NVIDIA GPU, after a restart",
    }
}

/// "CPU 48°C · 2200 rpm" from the parts there are.
fn join<const N: usize>(parts: [Option<String>; N]) -> Option<String> {
    let parts: Vec<String> = parts.into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// The laptop's model, as the firmware names it ("ROG Zephyrus G14 GA403GM").
fn model_name() -> Option<String> {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::HSTRING;

    let read = |name: &str| -> Option<String> {
        let mut buf = [0u16; 256];
        let mut len = (buf.len() * 2) as u32;
        // SAFETY: the buffer and its byte length go together.
        let r = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                &HSTRING::from(r"HARDWARE\DESCRIPTION\System\BIOS"),
                &HSTRING::from(name),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr() as *mut _),
                Some(&mut len),
            )
        };
        r.is_ok().then(|| String::from_utf16_lossy(&buf[..(len as usize / 2).saturating_sub(1)]).trim().to_string())
    };
    let family = read("SystemFamily").unwrap_or_default();
    let product = read("SystemProductName").unwrap_or_default();
    let name = match (family.is_empty(), product.is_empty()) {
        (false, false) if !family.eq_ignore_ascii_case(&product) => {
            // "ROG Zephyrus G14" and "ROG Zephyrus G14 GA403GM_GA403GM": the model once.
            let model = product.split('_').next().unwrap_or(&product);
            let short = model.split_whitespace().last().unwrap_or(model);
            format!("{family} {short}")
        }
        (_, false) => product.split('_').next().unwrap_or(&product).to_string(),
        (false, true) => family,
        (true, true) => return None,
    };
    Some(name)
}

/// The window in front, as a number (0: none).
fn foreground() -> isize {
    // SAFETY: no arguments.
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow().0 as isize }
}

fn hwnd(window: &Window) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

/// Sizes the window to `w`×`h` (logical) and puts it in the corner by the
/// taskbar on the monitor it's on, above other windows, with Windows 11's
/// rounded corners.
fn place(hwnd: isize, w: f32, h: f32) {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow};
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::{HWND_TOPMOST, SWP_NOACTIVATE, SetWindowPos};

    let hwnd = HWND(hwnd as *mut _);
    // SAFETY: our own window; the structures are sized.
    unsafe {
        let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return;
        }
        let (work, mon): (RECT, RECT) = (info.rcWork, info.rcMonitor);
        let (pw, ph) = ((w * scale).round() as i32, (h * scale).round() as i32);
        let gap = (12.0 * scale).round() as i32;
        // The corner by the taskbar: bottom right unless it's at the top or left.
        let x = if work.left > mon.left { work.left + gap } else { work.right - pw - gap };
        let y = if work.top > mon.top { work.top + gap } else { work.bottom - ph - gap };
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, pw, ph, SWP_NOACTIVATE);
        let round = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &round as *const _ as *const _,
            size_of_val(&round) as u32,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{Section, estimate_height, join};

    #[test]
    fn heights_follow_what_shows() {
        let all = estimate_height(&super::super::menu::sample());
        let mut s = super::super::menu::sample();
        s.hidden = Section::ALL.to_vec();
        let none = estimate_height(&s);
        assert!(all > none + 300.0, "{all} vs {none}");
        assert!(all < 720.0, "fits a 768 px tall screen: {all}");
    }

    #[test]
    fn readings_join() {
        assert_eq!(join([Some("CPU 48°C".into()), None]), Some("CPU 48°C".into()));
        assert_eq!(join::<2>([None, None]), None);
    }
}
