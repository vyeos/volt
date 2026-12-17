//! Actions, their key bindings, and the shortcut list Settings shows.
//!
//! Everything binds in the `Console` context on the window's root. It's another
//! context while a question is up (`Dialog`) or the font search in Settings
//! takes the letters (`Searching`), so the keys wait. Keep [`SHORTCUTS`] in
//! step with [`bind_keys`].

use gpui::{App, KeyBinding, actions};

use crate::family::panel::Shortcuts;

actions!(
    console,
    [
        PageGpu,
        PageGraphics,
        PageLaptop,
        PageDrivers,
        PageBackground,
        PageTray,
        NextPage,
        PrevPage,
        Refresh,
        ToggleSidebar,
        ToggleMaximize,
        Escape,
        ToggleShortcuts,
        ToggleSettings,
        Quit,
    ]
);

pub const SETTINGS_KEYS: &str = "Ctrl ,";
pub const SIDEBAR_KEYS: &str = "Ctrl B";

/// The page shortcut shown in each sidebar row's tooltip.
pub fn page_keys(index: usize) -> String {
    format!("Ctrl {}", index + 1)
}

/// (key, description) pairs, grouped.
const SHORTCUTS: &[(&str, &[(&str, &str)])] = &[
    (
        "Pages",
        &[
            ("Ctrl 1", "GPU"),
            ("Ctrl 2", "Graphics"),
            ("Ctrl 3", "Laptop"),
            ("Ctrl 4", "Drivers"),
            ("Ctrl 5", "Background"),
            ("Ctrl 6", "Tray"),
            ("Ctrl Tab", "Next page"),
            ("Ctrl Shift Tab", "Previous page"),
            ("F5", "Read the page again"),
        ],
    ),
    (
        "Window",
        &[
            (SIDEBAR_KEYS, "Show / hide the sidebar"),
            ("F / F11", "Maximize / restore the window"),
            (SETTINGS_KEYS, "Settings"),
            ("?", "Shortcuts"),
            ("Esc", "Close Settings or a question"),
            ("Ctrl W", "Close Volt"),
        ],
    ),
];

/// The list, as the shared Settings takes it.
pub fn shortcuts() -> Shortcuts {
    SHORTCUTS
        .iter()
        .map(|(group, rows)| ((*group).into(), rows.iter().map(|(k, what)| ((*k).into(), (*what).into())).collect()))
        .collect()
}

pub fn bind_keys(cx: &mut App) {
    let console = Some("Console");
    cx.bind_keys([
        KeyBinding::new("ctrl-1", PageGpu, console),
        KeyBinding::new("ctrl-2", PageGraphics, console),
        KeyBinding::new("ctrl-3", PageLaptop, console),
        KeyBinding::new("ctrl-4", PageDrivers, console),
        KeyBinding::new("ctrl-5", PageBackground, console),
        KeyBinding::new("ctrl-6", PageTray, console),
        KeyBinding::new("ctrl-tab", NextPage, console),
        KeyBinding::new("ctrl-shift-tab", PrevPage, console),
        KeyBinding::new("f5", Refresh, console),
        KeyBinding::new("ctrl-b", ToggleSidebar, console),
        KeyBinding::new("ctrl-,", ToggleSettings, console),
        KeyBinding::new("f", ToggleMaximize, console),
        KeyBinding::new("f11", ToggleMaximize, console),
        KeyBinding::new("escape", Escape, console),
        KeyBinding::new("escape", Escape, Some("Dialog")),
        KeyBinding::new("shift-/", ToggleShortcuts, console),
        KeyBinding::new("?", ToggleShortcuts, console),
        KeyBinding::new("ctrl-q", Quit, None),
        KeyBinding::new("ctrl-w", Quit, None),
    ]);
}
