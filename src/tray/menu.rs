//! What the tray shows, worked out from what the hardware says, with no
//! Win32 or GPUI in it so it can be tested: the [`State`] both the panel and
//! the menu draw, the [`Command`]s they send, and the menu's [`entries`].
//! The Win32 side turns the entries into a native menu and a picked item's
//! id back into a command.

use crate::hw::asus::{BATTERY_LIMITS, Fan, GpuMode, PerfMode};
use crate::hw::autostart::SignIn;
use crate::hw::display_mode::{self, DisplayMode, Saved};
use crate::hw::power::Power;

/// A group of controls you can turn off in the tray (Volt's Tray page).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Section {
    Perf,
    Gpu,
    DisplayMode,
    Screen,
    Battery,
    Readings,
}

impl Section {
    pub const ALL: [Section; 6] =
        [Section::Perf, Section::Gpu, Section::DisplayMode, Section::Screen, Section::Battery, Section::Readings];

    pub fn slug(self) -> &'static str {
        match self {
            Section::Perf => "perf",
            Section::Gpu => "gpu",
            Section::DisplayMode => "display_mode",
            Section::Screen => "screen",
            Section::Battery => "battery",
            Section::Readings => "readings",
        }
    }

    pub fn from_slug(slug: &str) -> Option<Section> {
        Section::ALL.into_iter().find(|s| s.slug() == slug)
    }

    pub fn name(self) -> &'static str {
        match self {
            Section::Perf => "Power profile",
            Section::Gpu => "GPU mode",
            Section::DisplayMode => "Display mode",
            Section::Screen => "Screen",
            Section::Battery => "Battery charge limit",
            Section::Readings => "Readings",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Section::Perf => "Silent, Balanced, Turbo",
            Section::Gpu => "Eco, Standard, Ultimate, and Optimized: Eco on battery, Standard plugged in",
            Section::DisplayMode => "NVIDIA's Automatic Select, NVIDIA GPU only or Optimus",
            Section::Screen => "Refresh rate and panel overdrive",
            Section::Battery => "Stop charging at 60 to 100%",
            Section::Readings => "Temperatures, fan speeds and the battery, beside the controls",
        }
    }
}

/// Everything the menu and the tooltip need, read when the menu opens.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// Whether the ASUS controls are there at all.
    pub asus: bool,
    pub perf_mode: Option<PerfMode>,
    pub gpu_mode: Option<GpuMode>,
    /// A mode that starts after a restart.
    pub gpu_pending: Option<GpuMode>,
    pub has_mux: bool,
    pub gpu_auto: bool,
    pub battery_limit: Option<u8>,
    pub overdrive: Option<bool>,
    /// The panel's current rate and the rates it offers.
    pub refresh: Option<(u32, Vec<u32>)>,
    pub cpu_temp: Option<u32>,
    pub gpu_temp: Option<u32>,
    pub fans: Vec<(Fan, Option<u32>)>,
    pub power: Power,
    /// NVIDIA's display mode, on a laptop with Advanced Optimus.
    pub display: Option<Saved>,
    /// The controls turned off on Volt's Tray page.
    pub hidden: Vec<Section>,
    pub sign_in: SignIn,
}

impl State {
    pub fn shows(&self, section: Section) -> bool {
        !self.hidden.contains(&section)
    }

    /// The GPU mode as it will be: a pending one, or the current one.
    pub fn gpu_shown(&self) -> Option<GpuMode> {
        self.gpu_pending.or(self.gpu_mode)
    }

    /// NVIDIA's display mode as it will be, if this laptop has one.
    pub fn display_mode(&self) -> Option<DisplayMode> {
        Some(display_mode::current(self.display?, self.gpu_shown()))
    }

    /// What a display mode takes, or why Volt can't set it.
    pub fn display_route(&self, want: DisplayMode) -> Result<Option<display_mode::Step>, &'static str> {
        let saved = self.display.ok_or("This laptop has no NVIDIA display mode.")?;
        let step = display_mode::route(saved, self.gpu_shown(), want)?;
        if step == Some(display_mode::Step::Gpu(GpuMode::Ultimate)) && !self.has_mux {
            return Err("This laptop has no MUX switch.");
        }
        Ok(step)
    }

    pub fn fan(&self, fan: Fan) -> Option<u32> {
        self.fans.iter().find(|(f, _)| *f == fan).and_then(|(_, v)| *v)
    }
}

/// What a menu item does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Open,
    Perf(PerfMode),
    Gpu(GpuMode),
    GpuAuto,
    Display(DisplayMode),
    Battery(u8),
    Refresh(u32),
    Overdrive,
    Quit,
}

impl Command {
    /// The menu item id. Ids are small numbers: Win32 menus take a u16's worth.
    pub fn id(self) -> u32 {
        match self {
            Command::Open => 1,
            Command::Quit => 2,
            Command::GpuAuto => 3,
            Command::Overdrive => 4,
            Command::Perf(m) => 100 + PerfMode::ALL.iter().position(|x| *x == m).unwrap_or(0) as u32,
            Command::Gpu(g) => 200 + GpuMode::ALL.iter().position(|x| *x == g).unwrap_or(0) as u32,
            Command::Battery(p) => 300 + p as u32,
            Command::Display(d) => 500 + DisplayMode::ALL.iter().position(|x| *x == d).unwrap_or(0) as u32,
            Command::Refresh(hz) => 1000 + hz,
        }
    }

    pub fn from_id(id: u32) -> Option<Command> {
        Some(match id {
            1 => Command::Open,
            2 => Command::Quit,
            3 => Command::GpuAuto,
            4 => Command::Overdrive,
            100..=199 => Command::Perf(*PerfMode::ALL.get((id - 100) as usize)?),
            200..=299 => Command::Gpu(*GpuMode::ALL.get((id - 200) as usize)?),
            340..=400 => Command::Battery((id - 300) as u8),
            500..=599 => Command::Display(*DisplayMode::ALL.get((id - 500) as usize)?),
            1001..=1999 => Command::Refresh(id - 1000),
            _ => return None,
        })
    }
}

/// One line of the menu.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    Item(Item),
    /// A grey line that names the group under it, or a reading.
    Label(String),
    Separator,
    Submenu(String, Vec<Entry>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub command: Command,
    pub text: String,
    pub checked: bool,
    /// Drawn with a dot: one of a group.
    pub radio: bool,
    pub enabled: bool,
    /// Bold: what a double click on the icon does.
    pub default: bool,
}

fn item(command: Command, text: impl Into<String>, checked: bool, radio: bool) -> Entry {
    Entry::Item(Item { command, text: text.into(), checked, radio, enabled: true, default: false })
}

/// The menu, top to bottom.
pub fn entries(s: &State) -> Vec<Entry> {
    let mut out = vec![Entry::Item(Item {
        command: Command::Open,
        text: "Open Volt".into(),
        checked: false,
        radio: false,
        enabled: true,
        default: true,
    })];

    if s.asus {
        if s.shows(Section::Perf) {
            out.push(Entry::Separator);
            out.push(Entry::Label("Power profile".into()));
            for m in PerfMode::ALL {
                out.push(item(Command::Perf(m), m.name(), s.perf_mode == Some(m), true));
            }
        }

        if let Some(current) = s.gpu_mode
            && s.shows(Section::Gpu)
        {
            out.push(Entry::Separator);
            out.push(Entry::Label("GPU mode".into()));
            let shown = s.gpu_pending.unwrap_or(current);
            for g in GpuMode::ALL {
                if g == GpuMode::Ultimate && !s.has_mux {
                    continue;
                }
                let text = match g {
                    _ if s.gpu_pending == Some(g) => format!("{} (after restart)", g.name()),
                    GpuMode::Eco => "Eco: NVIDIA GPU off".into(),
                    GpuMode::Standard => "Standard".into(),
                    GpuMode::Ultimate => "Ultimate: panel on NVIDIA".into(),
                };
                out.push(item(Command::Gpu(g), text, shown == g, true));
            }
            if shown != GpuMode::Ultimate {
                out.push(item(Command::GpuAuto, "Eco on battery, Standard plugged in", s.gpu_auto, false));
            }
        }
    }

    if let Some(mode) = s.display_mode()
        && s.shows(Section::DisplayMode)
    {
        out.push(Entry::Separator);
        out.push(Entry::Label("Display mode (NVIDIA)".into()));
        for d in DisplayMode::ALL {
            let route = s.display_route(d);
            let can = d == mode || route.is_ok();
            let text = match route {
                Ok(Some(display_mode::Step::Gpu(_))) => format!("{} (after restart)", d.name()),
                _ => d.name().into(),
            };
            out.push(Entry::Item(Item {
                command: Command::Display(d),
                text,
                checked: d == mode,
                radio: true,
                enabled: can,
                default: false,
            }));
        }
    }

    if s.asus && s.shows(Section::Battery) {
        out.push(Entry::Separator);
        let limit = s.battery_limit.map(|p| format!("Charge limit: {p}%")).unwrap_or_else(|| "Charge limit".into());
        out.push(Entry::Submenu(
            limit,
            BATTERY_LIMITS
                .into_iter()
                .map(|p| item(Command::Battery(p), format!("{p}%"), s.battery_limit == Some(p), true))
                .collect(),
        ));
    }

    out.push(Entry::Separator);
    if s.shows(Section::Screen) {
        if let Some((hz, rates)) = &s.refresh
            && rates.len() > 1
        {
            out.push(Entry::Submenu(
                format!("Refresh rate: {hz} Hz"),
                rates.iter().map(|r| item(Command::Refresh(*r), format!("{r} Hz"), *r == *hz, true)).collect(),
            ));
        }
        if let Some(on) = s.overdrive {
            out.push(item(Command::Overdrive, "Panel overdrive", on, false));
        }
    }

    let readings = readings_line(s);
    let battery = battery_line(&s.power);
    if s.shows(Section::Readings) && (readings.is_some() || battery.is_some()) {
        out.push(Entry::Separator);
        out.extend(readings.into_iter().chain(battery).map(Entry::Label));
    }

    out.push(Entry::Separator);
    out.push(item(Command::Quit, "Quit tray", false, false));
    tidy(out)
}

/// No separator first, last, or next to another: groups that turned out
/// empty leave none behind.
fn tidy(entries: Vec<Entry>) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::with_capacity(entries.len());
    for e in entries {
        if e == Entry::Separator && out.last().is_none_or(|l| *l == Entry::Separator) {
            continue;
        }
        out.push(e);
    }
    if out.last() == Some(&Entry::Separator) {
        out.pop();
    }
    out
}

/// "CPU 48°C · fans 2200, 2400, 3700 rpm", or None if there's nothing to say.
fn readings_line(s: &State) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(t) = s.cpu_temp {
        parts.push(format!("CPU {t}°C"));
    }
    let rpms: Vec<String> = s.fans.iter().filter_map(|(_, v)| v.map(|v| v.to_string())).collect();
    if !rpms.is_empty() {
        parts.push(format!("fans {} rpm", rpms.join(", ")));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

pub fn battery_line(p: &Power) -> Option<String> {
    let pct = p.battery_pct?;
    Some(match (p.plugged_in, p.charging) {
        (_, true) => format!("Battery {pct}%, charging"),
        (true, false) => format!("Battery {pct}%, plugged in"),
        (false, _) => format!("Battery {pct}%"),
    })
}

/// The icon's tooltip. Windows cuts it at 127 characters.
pub fn tooltip(s: &State) -> String {
    let mut first = vec!["Volt".to_string()];
    if let Some(m) = s.perf_mode {
        first.push(m.name().into());
    }
    if let Some(g) = s.gpu_pending.or(s.gpu_mode) {
        first.push(format!("{} GPU", g.name()));
    }
    let mut text = first.join(" · ");
    if let Some(r) = readings_line(s) {
        text.push('\n');
        text.push_str(&r);
    }
    if let Some(b) = battery_line(&s.power) {
        text.push('\n');
        text.push_str(&b);
    }
    truncate(&text, 127)
}

/// At most `max` UTF-16 units, cut at a character boundary.
pub fn truncate(text: &str, max: usize) -> String {
    let mut out = String::new();
    let mut units = 0;
    for c in text.chars() {
        units += c.len_utf16();
        if units > max {
            break;
        }
        out.push(c);
    }
    out
}

/// What "Eco on battery" wants now: Eco unplugged, Standard plugged in.
/// None when there's nothing to do, or the mode is Ultimate (the MUX decides
/// then, and it can't change without a restart) or unknown.
pub fn auto_target(plugged_in: bool, current: Option<GpuMode>) -> Option<GpuMode> {
    let want = if plugged_in { GpuMode::Standard } else { GpuMode::Eco };
    match current {
        Some(GpuMode::Eco | GpuMode::Standard) if current != Some(want) => Some(want),
        _ => None,
    }
}

/// The apps a switch to Eco would pull the GPU from, for the question asked
/// first: names as Windows gives them, without the bystanders, each once, in
/// order, without ".exe".
pub fn gpu_users(names: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = names
        .into_iter()
        .filter(|n| !crate::hw::nvml::is_bystander(n))
        .map(|n| n.strip_suffix(".exe").or_else(|| n.strip_suffix(".EXE")).unwrap_or(&n).to_string())
        .collect();
    out.sort_by_key(|n| n.to_ascii_lowercase());
    out.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    out
}

/// A 2024 G14's state, for tests here and in [`super`].
#[cfg(test)]
pub fn sample() -> State {
    State {
            asus: true,
            perf_mode: Some(PerfMode::Silent),
            gpu_mode: Some(GpuMode::Standard),
            has_mux: true,
            battery_limit: Some(80),
            overdrive: Some(false),
            refresh: Some((120, vec![60, 120])),
            cpu_temp: Some(48),
            gpu_temp: Some(45),
            display: Some(Saved { automatic: true, on_nvidia: Some(false), switchable: true }),
            fans: vec![(Fan::Cpu, Some(2200)), (Fan::Gpu, Some(2400)), (Fan::Mid, Some(3700))],
            power: Power { plugged_in: false, battery_pct: Some(45), charging: false },
            ..Default::default()
        }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g14() -> State {
        sample()
    }

    fn items(entries: &[Entry]) -> Vec<Item> {
        let mut out = Vec::new();
        for e in entries {
            match e {
                Entry::Item(i) => out.push(i.clone()),
                Entry::Submenu(_, sub) => out.extend(items(sub)),
                _ => {}
            }
        }
        out
    }

    fn checked(entries: &[Entry]) -> Vec<Command> {
        items(entries).into_iter().filter(|i| i.checked).map(|i| i.command).collect()
    }

    #[test]
    fn ids_round_trip() {
        let mut all = vec![Command::Open, Command::Quit, Command::GpuAuto, Command::Overdrive];
        all.extend(PerfMode::ALL.map(Command::Perf));
        all.extend(GpuMode::ALL.map(Command::Gpu));
        all.extend(BATTERY_LIMITS.map(Command::Battery));
        all.extend(DisplayMode::ALL.map(Command::Display));
        all.extend([48, 60, 90, 120, 144, 165, 240, 360].map(Command::Refresh));
        let mut ids: Vec<u32> = all.iter().map(|c| c.id()).collect();
        for c in &all {
            assert_eq!(Command::from_id(c.id()), Some(*c), "{c:?}");
            assert!(c.id() < 0x8000, "menu ids must fit");
        }
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), all.len(), "ids are unique");
        assert_eq!(Command::from_id(0), None);
        assert_eq!(Command::from_id(103), None);
        assert_eq!(Command::from_id(999), None);
    }

    #[test]
    fn a_g14_menu() {
        let e = entries(&g14());
        assert!(matches!(&e[0], Entry::Item(i) if i.command == Command::Open && i.default));
        assert!(matches!(e.last(), Some(Entry::Item(i)) if i.command == Command::Quit));
        assert_eq!(
            checked(&e),
            vec![
                Command::Perf(PerfMode::Silent),
                Command::Gpu(GpuMode::Standard),
                Command::Display(DisplayMode::Automatic),
                Command::Battery(80),
                Command::Refresh(120)
            ]
        );
        let labels: Vec<&str> = e.iter().filter_map(|x| if let Entry::Label(l) = x { Some(l.as_str()) } else { None }).collect();
        assert_eq!(labels, ["Power profile", "GPU mode", "Display mode (NVIDIA)", "CPU 48°C · fans 2200, 2400, 3700 rpm", "Battery 45%"]);
        // Every id in the menu maps back to what it says.
        for i in items(&e) {
            assert_eq!(Command::from_id(i.command.id()), Some(i.command));
        }
        // No two separators in a row, none first or last.
        for w in e.windows(2) {
            assert!(!(w[0] == Entry::Separator && w[1] == Entry::Separator));
        }
    }

    #[test]
    fn pending_and_ultimate() {
        let mut s = g14();
        s.gpu_pending = Some(GpuMode::Ultimate);
        let e = entries(&s);
        let gpu: Vec<Item> = items(&e).into_iter().filter(|i| matches!(i.command, Command::Gpu(_))).collect();
        assert_eq!(gpu.iter().find(|i| i.checked).map(|i| i.text.as_str()), Some("Ultimate (after restart)"));
        // Auto switching means nothing with the panel on the NVIDIA GPU.
        assert!(!items(&e).iter().any(|i| i.command == Command::GpuAuto));
        // A laptop without a MUX has no Ultimate.
        let mut s = g14();
        s.has_mux = false;
        assert!(!items(&entries(&s)).iter().any(|i| i.command == Command::Gpu(GpuMode::Ultimate)));
    }

    #[test]
    fn without_asus() {
        let s = State { refresh: Some((60, vec![60])), ..Default::default() };
        let e = entries(&s);
        let commands: Vec<Command> = items(&e).into_iter().map(|i| i.command).collect();
        // One refresh rate is no choice, and nothing else is there to set.
        assert_eq!(commands, vec![Command::Open, Command::Quit]);
        assert_eq!(e.iter().filter(|x| **x == Entry::Separator).count(), 1);
    }

    #[test]
    fn display_mode_items() {
        let e = entries(&g14());
        let display: Vec<Item> = items(&e).into_iter().filter(|i| matches!(i.command, Command::Display(_))).collect();
        let enabled: Vec<bool> = display.iter().map(|i| i.enabled).collect();
        // From Automatic Select: both others, right away (NVIDIA's switch).
        assert_eq!(enabled, [true, true, true]);
        assert_eq!(display[1].text, "NVIDIA GPU only");
        // Without NVIDIA's switch: NVIDIA GPU only is Ultimate, Optimus is NVIDIA's to set.
        let mut s = g14();
        s.display = s.display.map(|d| Saved { switchable: false, ..d });
        let e = entries(&s);
        let display: Vec<Item> = items(&e).into_iter().filter(|i| matches!(i.command, Command::Display(_))).collect();
        assert_eq!(display.iter().map(|i| i.enabled).collect::<Vec<_>>(), [true, true, false]);
        assert_eq!(display[1].text, "NVIDIA GPU only (after restart)");
        // Without Advanced Optimus there's no such group.
        let mut s = g14();
        s.display = None;
        assert!(!items(&entries(&s)).iter().any(|i| matches!(i.command, Command::Display(_))));
    }

    #[test]
    fn hidden_sections() {
        let mut s = g14();
        s.hidden = Section::ALL.to_vec();
        let e = entries(&s);
        let commands: Vec<Command> = items(&e).into_iter().map(|i| i.command).collect();
        assert_eq!(commands, vec![Command::Open, Command::Quit]);
        assert!(!e.iter().any(|x| matches!(x, Entry::Label(_))));
        let mut s = g14();
        s.hidden = vec![Section::Gpu, Section::Readings];
        let e = entries(&s);
        assert!(!items(&e).iter().any(|i| matches!(i.command, Command::Gpu(_) | Command::GpuAuto)));
        assert!(items(&e).iter().any(|i| matches!(i.command, Command::Perf(_))));
        for sec in Section::ALL {
            assert_eq!(Section::from_slug(sec.slug()), Some(sec));
        }
    }

    #[test]
    fn unknown_values_check_nothing() {
        let mut s = g14();
        s.perf_mode = None;
        s.battery_limit = None;
        let e = entries(&s);
        assert!(!checked(&e).iter().any(|c| matches!(c, Command::Perf(_) | Command::Battery(_))));
        assert!(e.iter().any(|x| matches!(x, Entry::Submenu(t, _) if t == "Charge limit")));
    }

    #[test]
    fn tooltips() {
        assert_eq!(tooltip(&g14()), "Volt · Silent · Standard GPU\nCPU 48°C · fans 2200, 2400, 3700 rpm\nBattery 45%");
        assert_eq!(tooltip(&State::default()), "Volt");
        let long = "°".repeat(200);
        assert_eq!(truncate(&long, 127).encode_utf16().count(), 127);
        // A character outside the BMP is two units and is never split.
        assert_eq!(truncate("ab😀", 3), "ab");
    }

    #[test]
    fn auto_switching() {
        use GpuMode::*;
        assert_eq!(auto_target(false, Some(Standard)), Some(Eco));
        assert_eq!(auto_target(true, Some(Eco)), Some(Standard));
        assert_eq!(auto_target(false, Some(Eco)), None);
        assert_eq!(auto_target(true, Some(Standard)), None);
        assert_eq!(auto_target(false, Some(Ultimate)), None);
        assert_eq!(auto_target(true, None), None);
    }

    #[test]
    fn names_the_gpu_users() {
        let names = ["dwm.exe", "brave.exe", "Brave.exe", "Blender.exe", "nvcontainer.exe"].map(String::from);
        assert_eq!(gpu_users(names), vec!["Blender".to_string(), "brave".to_string()]);
        assert!(gpu_users(["dwm.exe".to_string()]).is_empty());
    }
}
