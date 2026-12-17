# Architecture

How Volt is put together, and what keeps it light. Volt follows the house
architecture shared with [Still](https://github.com/vyeos/still),
[Reel](https://github.com/vyeos/reel) and [Leaf](https://github.com/vyeos/leaf): plain GPUI, an engine with no UI
behind a small API, the UI split by region, nothing slow on the UI thread.
This copy describes what is Volt's own.

Volt replaces three things on an ASUS laptop with an NVIDIA GPU: NVIDIA App
(and the 3D settings of NVIDIA Control Panel), G-Helper or Armoury Crate,
and NVIDIA's driver updater. It talks to the same interfaces they do, and
leaves nothing running when its window closes.

## Volt at a glance

| | |
| --- | --- |
| Engine | `src/hw`: one file per interface, no UI, Windows only |
| Interfaces | ASUS ATKACPI (`DeviceIoControl`), NVML (`nvml.dll`), NVAPI driver settings (`nvapi64.dll`), the registry, the service manager, Task Scheduler, NVIDIA's driver lookup service |
| Loaded | NVML and NVAPI at run time from System32, so Volt starts on any PC and says what it can't find |
| Engine runs on | A plain thread per job (`Console::run`), results back on the UI thread through a channel; readings on GPUI's background executor |
| Admin rights | Never held. A change that needs them runs `volt --task …` through UAC, which does it and exits |
| UI library | Plain GPUI 0.2.2 |
| Code layout | `hw/` engine, `viewer/` by concern, `ui/` by region (as Still) |

## Code layout

```text
src/
  main.rs           window, fonts, keys; dispatches --task, --apply, --tray,
                    --panel, --probe
  tasks.rs          the jobs that run outside the window: elevated tasks,
                    the sign-in apply, the probe
  profile.rs        Volt's saved settings (volt-settings.txt)
  tray/             `volt --tray` (no GPUI) and `volt --panel`
    menu.rs         State, Command, Section, the menu's entries: no Win32
    win.rs          the hidden window, the icon, the native menu, commands,
                    the messages the panel sends
    panel.rs        the panel: a GPUI flyout of tiles, its own process
  hw/               the engine: no UI
    asus.rs         ATKACPI: power profile, GPU mode, battery limit, fans,
                    fan curves, power limits, panel overdrive; GpuSwitch,
                    the steps between GPU modes
    gpu_mode.rs     switching the GPU mode, and the one waiting for a restart:
                    shared by the window and the tray
    autostart.rs    the Run value: nothing, the tray or the window at sign-in
    nvml.rs         NVML: telemetry, clock offsets, power limit
    nvapi.rs        NVAPI DRS: the global 3D settings (base profile)
    driver.rs       the installed driver, NVIDIA's lookup, download, unpack,
                    install
    trust.rs        Authenticode: is this file signed by NVIDIA?
    elevate.rs      UAC: run a task as administrator, wait for its answer
    background.rs   NVIDIA and ASUS services and processes
    display.rs      the panel's refresh rates
    display_mode.rs NVIDIA's display mode (Advanced Optimus): read, switch
                    it through the driver, which GPU mode gets which
    power.rs        AC or battery, charge
    net.rs          HTTPS through System32's curl
    dll.rs          loading a System32 DLL, or an NVIDIA-signed one, and its symbols
    on_device.rs    read-only tests against the real hardware (ignored in CI)
  viewer/           Console, the window's state, one file per page or concern
    readings.rs     the two-second poll of temperatures, fans, battery
    gpu.rs          NVML polling while the GPU page is open; tuning
    graphics.rs     3D settings: read, pick, save
    laptop.rs       ASUS controls, the fan-curve editor
    drivers.rs      check, download, install, with progress
    background.rs   services: list, change, turn off the unneeded
    chrome.rs       pages, refresh, Settings, dialogs, messages, closing
    keys.rs         actions, bindings, the shortcut list
  ui/               drawing, one file per region or page
    page.rs         what pages are built from: header, section, rows, stepper,
                    stat, notice, progress
    dock.rs         the readings along the bottom, as islands or one bar
    prefs.rs        Volt's page of Settings
    fan_chart.rs    the fan curve: a canvas, points dragged by the pointer
  theme.rs          the accent; the rest is family/look.rs
  family/           the same in every app: the look, the widgets (kit), icons,
                    Settings, updates
```

## The ASUS firmware

`hw/asus.rs` opens `\\.\ATKACPI`, the ASUS System Control Interface's
device, and sends it the same two calls G-Helper does, through
`DeviceIoControl` with control code `0x0022240C`:

```text
DSTS  read a device:  "DSTS", 8, device id, argument  →  status
DEVS  set a device:   "DEVS", 8, device id, value     →  1 if it took it
```

- A read answers its value plus `0x10000`; a negative result means the
  laptop doesn't have that device. Volt shows only what answers.
- **Fan curves** answer 16 bytes (eight temperatures, eight duties) but
  need an output buffer larger than that: with exactly 16 the driver says
  "insufficient buffer" and copies nothing. Volt passes 32 and reads 16.
- Some models (a 2024 G14) answer a power profile of 3 whatever the profile,
  and a battery limit that is a status word, not the limit. Volt then shows
  the last value it set, and on its first run takes G-Helper's from
  `%APPDATA%\GHelper\config.json`.
- The firmware drops custom fan curves and power limits when the power
  profile changes. Volt sets the profile's saved curves and limits again
  whenever it sets a profile (`tasks::apply_laptop`).
- Every call is serialized behind one mutex: the driver takes one at a time.

The device ids come from the community's reading of ASUS's ACPI tables, as
G-Helper uses them (see the README's credits). Volt uses those facts, not
G-Helper's code.

## NVIDIA

- **NVML** (`hw/nvml.rs`) gives the GPU page its readings and the tuning
  values. Clock offsets use `nvmlDeviceGetClockOffsets` /
  `nvmlDeviceSetClockOffsets` (P0, the state games run in); the older VF
  offset calls are the fallback, as they answer "not supported" on Windows
  laptops. Setting either needs administrator rights.
- **Reading NVML wakes the GPU.** Optimus keeps the NVIDIA GPU off while
  nothing renders, and any NVML call powers it up. So the GPU page polls
  once a second only while it is open, and drops its NVML session when you
  leave it; the readings along the bottom never start NVML. In Eco mode the GPU page
  doesn't poll at all.
- **NVAPI DRS** (`hw/nvapi.rs`) reads and writes the base profile, the
  "Global settings" of NVIDIA Control Panel. Only the functions Volt needs
  are resolved through `nvapi_QueryInterface`. A save that Windows refuses
  for want of rights is retried in the elevated helper.

## Drivers

```text
installed (registry) ─┐
NVIDIA lookup (JSON) ─┴─▶ newer? ─▶ download (curl, resumable) ─▶ size + signature
   ─▶ unpack (7-Zip SFX, in Rust) ─▶ setup.exe -s -noeula … (UAC) ─▶ clean up
```

- The installed driver is read from the display adapter's registry key; the
  newest from the same lookup service NVIDIA App uses, by device id, Game
  Ready or Studio.
- Only `https` URLs on `nvidia.com` are accepted, the download's size must
  match the lookup's, and the package must carry a valid Authenticode
  signature from NVIDIA Corporation (`hw/trust.rs`) before anything from it
  runs. `setup.exe` is checked again before it runs as administrator.
- **Driver only** unpacks just the display driver and what it needs
  (`driver::CORE`, plus HD audio and PhysX if chosen): no NVIDIA App,
  overlay, telemetry or FrameView. The EULA and consent screens are taken
  out of `setup.cfg` so the silent install runs straight through.
- The unpack is done in Rust (`sevenz-rust2`) by finding the 7-Zip archive
  inside the self-extracting package; nothing NVIDIA ships runs until
  `setup.exe` itself.
- Downloads live in `%LOCALAPPDATA%\vyeos\Volt\Drivers` and are deleted
  after a good install unless the user turns that off.

## The tray

`volt --tray` is the same exe without GPUI: `tray/win.rs` registers a hidden
top-level window (not a message-only one, which would miss the power and
taskbar broadcasts), adds a notification icon (version 4), and pumps
messages. It holds the ASUS device open and nothing else.

```text
right-click on the icon ──▶ read State (ACPI, display, battery, profile) ──▶ menu::entries ──▶ native menu
picked id ──▶ Command::from_id ──▶ firmware / display / profile ──▶ notification if it didn't take
charger in or out (WM_POWERBROADCAST) ──▶ "Eco on battery"? ──▶ menu::auto_target ──▶ gpu_mode::switch
pointer on the icon (at most every 2 s) ──▶ menu::tooltip
```

- **No timer.** The hardware is read when the menu opens, when the pointer
  rests on the icon, and when the power status changes. An idle tray is a
  blocked `GetMessage`, about 2 MB of private memory.
- **One tray at a time:** a `Local\VoltTray` mutex; a second `volt --tray`
  exits. The window finds a running tray by its window class to close it.
- **The model is separate.** `tray/menu.rs` turns a `State` into `Entry`
  values and ids into `Command`s, with no Win32, so it is tested like the
  rest; `win.rs` only builds the native menu from it (a test checks the
  native menu matches).
- **Questions** (`confirm`) are message boxes with a message loop of their own:
  the tray's window keeps getting messages while a command waits for an answer
  and holds the tray's state. `with_tray` leaves such a message alone, a second
  command is answered "busy", and the charger is looked at again afterwards.
- **GPU modes** go through `hw/gpu_mode.rs`, as in the window (see below). Before Eco, NVML lists the processes on the GPU
  (`Nvml::processes`, which wakes it for a moment); Windows' compositor and
  NVIDIA's services are left out (`nvml::is_bystander`). A person picking
  Eco is asked; the charger switching it never pulls the GPU from an app.
  Picking a mode by hand turns "Eco on battery" off, as G-Helper does.
- **Dark menus** come from uxtheme's unnamed `SetPreferredAppMode` and
  `FlushMenuThemes` (ordinals 135 and 136), looked up at run time; without
  them the menu is light.
- **Starting at sign-in** is the Run value `Volt` under
  `HKCU\…\CurrentVersion\Run` (`hw/autostart.rs`): `"volt.exe" --tray` for
  the tray, `"volt.exe"` for the window, absent for nothing. Settings > Apps >
  Startup shows it and can turn it off. Volt reads the value rather than
  remembering it.
- **What shows** is `tray_hide` in the settings file (`Section`s, by slug),
  read each time the menu or the panel opens.

### The panel

A left click runs `volt --panel`: GPUI in a process of its own, so the
tray never loads it and stays a couple of MB. The panel takes about half a
second to appear and holds about 150 MB (mostly the GPU-drawn window)
until it goes.

```text
click ──▶ tray: panel open? ──▶ WM_CLOSE it : spawn `volt --panel` (AllowSetForegroundWindow first)
panel ──▶ win::read (ACPI, display, battery, display mode, Run value, profile) every 2 s
tile ──▶ shows the guess ──▶ SendMessageTimeout(tray, RUN, command id) ──▶ tray runs it ──▶ read again
loses focus, Esc, or something else comes forward ──▶ PANEL_CLOSED to the tray ──▶ quit
```

- **Commands run in the tray.** The panel sends a `Command`'s id, the same
  ids the menu uses, so GPU switches ask their questions and notify from one
  place. It waits without `SMTO_ABORTIFHUNG`: moving the screen to the other GPU
  takes longer than the five seconds after which Windows calls the tray hung. The panel passes the tray the right to
  come forward first, so its message boxes aren't hidden.
- **A second click closes it.** Clicking the icon takes focus from the
  panel before the click arrives; the panel says so (`PANEL_CLOSED`) and
  the tray ignores a click within 400 ms of it.
- **Placement** is Win32's: after a frame lays out, the panel measures its
  content and moves itself with `SetWindowPos` (topmost, in the work area's
  corner by the taskbar, DWM rounded corners), from a task as GPUI does
  its own resizes, never inside an update.
- **Without focus** (Windows grants it only with a real click), the panel
  watches the foreground window instead and goes when it changes.

### GPU mode, and what waits for a restart

Eco turns the NVIDIA GPU off and on at once. Ultimate moves the MUX, which takes
effect as the laptop starts, so a change to or from it waits for a restart, and
changing back before that needs none. That takes two facts the firmware doesn't
give: how the laptop started, and what was picked since. `hw/gpu_mode.rs` keeps
them in `HKCU\Software\Volt session`, a **volatile** registry key that Windows
drops when you sign out or restart, so the window, the tray and its panel agree
and nothing can go stale.

`GpuSwitch::plan` turns (mode now or waiting, mode wanted, how it started) into
steps. It never turns the GPU off while it drives the panel: from a start in
Ultimate, Eco lands on Standard first.

### Display mode

NVIDIA's display mode (Automatic Select, NVIDIA GPU only, Optimus) has no
NvAPI call. The driver keeps it in
`HKLM\SYSTEM\CurrentControlSet\Services\nvlddmkm\Parameters\Global\NvHybrid\Persistence\ACE`
(`InternalMuxIsAutomaticMode`, `InternalMuxState`), which Volt reads.
`InternalMuxState` can be out of date in Automatic Select, so Volt asks
Windows which GPU drives the built-in panel (`QueryDisplayConfig`) and uses
the saved value only when no active screen says it's built in.

`display_mode::route` maps a choice to a `Step`: with NVIDIA's own switch,
any of the three is `display_mode::set`, right away (NVIDIA GPU only needs
the NVIDIA GPU on, so not from Eco). Without it, NVIDIA GPU only is Ultimate
(the ASUS MUX, after a restart). Out of Ultimate is Standard, which lands on
NVIDIA's saved choice.

`set` uses the driver alone; NVIDIA App isn't needed. System32's `nvcpl.dll`
exports `NvCplApiInternalTesting`, which takes four u32s: two it doesn't
take input from, the GPU for the panel (1 integrated, 2 NVIDIA) and flags (1 the
built-in panel, 2 automatic). It finds the mux, checks it can switch, and
has the driver's service (NVIDIA Display Container LS,
`NVDisplay.ContainerLocalSystem`) do it. It is undocumented, found by
disassembling the library of driver 621.47, so a driver update can change it.

Called plainly it throws `RPC_E_WRONG_THREAD` (a C++ exception, which ends
the process): the library makes its COM objects on a single-threaded
apartment thread of its own, but this function uses them on the caller's.
`set_by_driver` points the library's imports of `CoInitializeEx` and
`CoInitialize` at versions that always start COM multithreaded
(`dll::Library::replace_import`), in the helper process only, and the objects
then work on any thread.

Checked on a G14 with an RTX 5060 and NVIDIA App uninstalled: all three
modes switch, and Windows reports the panel on the GPU asked for. Moving the
panel to the other GPU takes 5 to 8 seconds.

If a driver drops the function, `set_by_app` uses NVIDIA App's `nvcpl.dll`,
if it's installed: the calls its display plugin (`NvCplDisplayPlugin.dll`)
makes, `NvCplApiSetSetting` with setting `0x332` and
`NvCplApiExecute(0x10000)`, which the driver's copy doesn't know. That one
goes through NVIDIA App's service, so a copy of the library without NVIDIA
App doesn't work (tried). With neither, Optimus and Automatic Select say so.

Either way `set` then reads the mode back to check it took (an app holding
the screen can block it), and Volt never writes the registry values itself.
The library is large and its signature is checked, so the switch runs in a
plain, short-lived `volt --task display-mode …` (`tasks::run_apart`), never
in the window or the tray; Volt takes the answer as soon as the copy reports,
since NVIDIA's library can hold the copy's exit for seconds.

### The window and the tray share the settings file

Both write `volt-settings.txt`. The window's two-second readings check the
file's modified time and read it again when it changed
(`Profile::from_disk`), keeping what only the window holds
(`Profile::merged_from_disk`), and a change in the window starts from what is on
disk. Its own saves run on a thread, one at a time and only the newest, and are
counted in `SAVES_IN_FLIGHT`; while one is out the file is older than the
window's copy and isn't read back, and Volt waits for it as it quits. A setting is
saved only once the firmware took it. The readings also pick up a GPU mode the
tray switched. The tray simply loads the file each time it needs it.

## Administrator rights

Volt runs as the user. A change that needs more starts
`volt.exe --task <name> <args> --out <file>` through `ShellExecuteEx` with
`runas`, so Windows shows UAC. The elevated copy does the one job, writes
`ok` or `error: …` to the file and exits; the window reads the file and says
what happened. If Volt was itself started as administrator, the job runs in
process instead. Tasks are in `tasks::Task`: GPU tuning, 3D settings,
services and the sign-in task.

## Nothing left running

- **The window** is the only process while it is open. Its threads: GPUI's,
  the two-second reading poll, and short-lived job threads.
- **The tray**, if turned on, waits in `GetMessage` (see "The tray").
- **Sign-in apply** is a scheduled task (`Volt\Apply settings`, at sign-in,
  highest privileges, 15 s delay) that runs `volt --apply`: it opens the
  ASUS device and NVML, sets the saved profile, curves, limits, charge limit
  and GPU tuning, and exits, with code 1 if anything was refused (Task
  Scheduler shows it as the last run result). The installer's uninstaller
  deletes the task.
- **Background services:** the Background page can set NVIDIA's and ASUS's
  services to Manual or Disabled. Only names Volt knows are ever changed
  (`background::KNOWN`), and the ones a laptop needs (the display driver's
  container, ASUS Optimization for Fn keys, the touchpad service) are kept by
  "Turn off the unneeded".

## Keeping it light

- **Nothing slow on the UI thread:** every ACPI call, NVML session, NVAPI
  read, registry read, network request and service change runs on a job
  thread. The thin loading line shows while one is out.
- **Polling only while it shows:** the readings every two seconds (ACPI
  and battery, both cheap), the GPU page every second while it is open, the
  driver download's progress every 250 ms while it runs.
- **Release builds** use thin LTO, one codegen unit, `panic = "abort"` and a
  stripped binary; dependencies build at `-O2` even in debug.

## Keys

Bindings live in the `Console` context on the window's root: `Ctrl 1` to `Ctrl 6`,
`Ctrl Tab`, `F5`, `Ctrl B`, `Ctrl ,`, `F`, `F11`, `Esc` and `?`. The root's context
is `Dialog` while a question is up, where only `Esc` is bound, and `Searching`
while the font search in Settings takes the letters.

## Shared code: `src/family`

The look (`look.rs`, from the shared `theme.toml`), the widgets (`kit.rs`), the
icons, Settings and updates are the same in all the apps, in a folder copied (not
linked) between the repositories. Change it in one app and copy it to the others.
Volt's own settings are a page it hands Settings (`Settings::set_app_page`); its
hardware settings are stored in `volt-settings.txt` in the shared folder.

## Testing

`cargo test --bins` runs without a window, an ASUS laptop or an NVIDIA GPU,
and is what CI runs:

- **Firmware:** the ACPI call layout, fan-curve bytes (including a G14's
  Silent table), decoding fan speeds, temperatures and charge limits, GPU
  mode flags, every GPU mode switch (`GpuSwitch::plan`: the steps, the order,
  which need a restart), and what waits for one and can be undone
  (`gpu_mode::Now`).
- **NVIDIA:** NVML's offset and process structs, the limiter, which GPU
  processes are bystanders; the NVAPI setting values; the driver lookup's
  JSON, version numbers, the unpack list and `setup.cfg`.
- **The tray:** menu ids round trip and never collide, the menu for a G14,
  with a restart pending, without a MUX, without ASUS at all, with unknown
  values; tooltips and their 127-character cut; "Eco on battery" targets;
  naming the apps on the GPU; the native Win32 menu built from the model
  (user32 only, so it runs in CI); hidden groups; the display mode group;
  the panel's height for what shows; the Run value's command lines.
- **Display mode:** decoding the driver's values, the mode in effect, and
  every route between modes (which need Ultimate, which are NVIDIA's).
- **Everything else:** task arguments, UAC quoting, the services list, the
  settings file (round trip, bad lines, what stays out of it, merging a
  change from the tray, the tray's hidden groups), G-Helper's config, and the shared theme and update
  code.

`cargo test --bins -- --ignored --test-threads 1` adds the tests in
`hw/on_device.rs`, which **read** the real hardware: temperatures and fans,
fan curves, GPU mode and limits, NVML's telemetry, tuning and processes,
every 3D setting, the installed driver, the display, battery, services and
the Run value. They check that answers are plausible, skip what a laptop
doesn't have, and set nothing. Run them on hardware before a release.

`volt --probe` prints everything Volt can read on the machine, changing
nothing; `volt --probe --gpu` adds NVML and the 3D settings (and wakes the
GPU). What tests can't cover (setting things on each laptop's firmware, a
real driver install, UAC) gets tried by hand before a release.

## Later

Left out on purpose (see the README): recording and Instant Replay, the
in-game overlay, per-game profiles and game optimisation, RTX Video, digital
vibrance and color settings, keyboard backlight and AniMe Matrix,
controlling the fans at a fixed speed, and the ASUS hotkeys (the tray
doesn't listen for Fn keys or the Armoury Crate key; those are left to
ASUS's own services). Per-game profiles would build on
`hw/nvapi.rs`, which already opens a DRS session; only the base profile is
used today.
