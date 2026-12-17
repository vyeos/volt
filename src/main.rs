//! Volt: one small app for an NVIDIA GPU and an ASUS laptop. What NVIDIA App,
//! NVIDIA Control Panel's 3D settings and G-Helper do, in one process that
//! runs only while its window is open.
//!
//! - [`hw`]: the hardware, the driver and Windows (no UI)
//! - [`viewer`]: what is shown and what you're changing
//! - [`ui`]: drawing the window, one file per region, plus shared pieces
//! - [`tasks`]: steps that need administrator rights, and the windowless modes
//! - [`profile`]: the settings Volt applies again at sign-in
//! - [`tray`]: the notification-area icon and its quick-settings menu
//! - [`theme`]: the look, from the theme file
//! - [`family`]: what Volt shares with Still, Reel and Leaf: the look, the widgets, Settings, updates
//! - [`platform`], [`assets`]: window bits, embedded icons
//!
//! Command line:
//!
//! - `volt` opens the window (`volt laptop` opens a page).
//! - `volt --apply` applies the saved settings and exits (the sign-in task).
//! - `volt --tray` puts quick settings in the notification area ([`tray`]);
//!   `volt --panel` is the panel a click on its icon opens.
//! - `volt --probe [--gpu]` prints what Volt can read, changing nothing.
//! - `volt --task …` is the elevated helper Volt starts itself.

// Release builds on Windows are GUI apps: no console window.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod assets;
#[allow(dead_code)] // The same in every app, and not every app uses all of it.
mod family;
mod hw;
mod platform;
mod profile;
mod tasks;
mod theme;
mod tray;
mod ui;
mod viewer;

use gpui::{App, AppContext, Application, Bounds, TitlebarOptions, WindowBounds, WindowOptions, point, px, size};

use crate::assets::Assets;
use crate::viewer::{Console, Page};

/// Volt as the shared code ([`family`]) knows it.
pub static APP: family::AppInfo =
    family::AppInfo { name: "Volt", slug: "volt", repo: "vyeos/volt", accent: theme::ACCENT };

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--task") => std::process::exit(tasks::task_main(&args[1..])),
        Some("--apply") => std::process::exit(tasks::apply_main()),
        Some("--tray") => std::process::exit(tray::main()),
        Some("--panel") => std::process::exit(tray::panel_main()),
        Some("--probe") => {
            platform::attach_console();
            std::process::exit(tasks::probe_main())
        }
        _ => {}
    }
    let page = args.first().and_then(|a| Page::ALL.into_iter().find(|p| p.slug() == a.to_ascii_lowercase()));

    let app = Application::new().with_assets(Assets);
    app.run(move |cx: &mut App| {
        family::bind_keys(cx);
        viewer::bind_keys(cx);
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1120.), px(760.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Volt".into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(14.), px(14.))),
            }),
            window_min_size: Some(size(px(720.), px(480.))),
            app_id: Some("volt".into()),
            ..Default::default()
        };

        cx.open_window(options, |window, cx| {
            let view = cx.new(|cx| Console::new(page, window, cx));
            let focus = view.read(cx).focus_handle.clone();
            window.focus(&focus);
            // The close button and Alt F4 wait for a driver install to finish.
            let console = view.downgrade();
            window.on_window_should_close(cx, move |_, cx| {
                console.update(cx, |console, cx| console.should_close(cx)).unwrap_or(true)
            });
            view
        })
        .expect("failed to open window");
        cx.activate(true);
    });
    profile::Profile::finish_saving();
}
