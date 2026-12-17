<p align="center"><img src="assets/brand/logo.svg" width="96" alt="Volt logo"></p>

# Volt

One small window for an ASUS laptop with an NVIDIA GPU, written in Rust with
[GPUI](https://gpui.rs). It does what NVIDIA App, NVIDIA Control Panel's 3D
settings and G-Helper do, and gets the newest NVIDIA driver straight from
NVIDIA. When you close it, nothing is left running: no service, no overlay,
and a tray icon only if you ask for one.

Windows only, x64.

<p align="center">
  <img src="docs/screenshots/laptop.png" alt="Volt's Laptop page: power profile, GPU mode, display mode, charge limit and a fan curve, with live readings along the bottom" width="900">
</p>

## Features

| Page | What it does |
| --- | --- |
| GPU | Live clocks, temperature, power, load, video memory and what's holding the clocks back. Core and memory clock offsets and the power limit, as in NVIDIA App's performance tuning. Polls only while the page is open, because reading the GPU wakes it |
| Graphics | The driver's global 3D settings: power management, low latency, V-Sync (including Fast), G-SYNC, max frame rate (also in the background and on battery), texture filtering, threaded optimization, shader cache size, triple buffering, FXAA. "Driver defaults" puts them back |
| Laptop | Power profile (Silent, Balanced, Turbo), GPU mode (Eco, Standard, Ultimate), NVIDIA's display mode (see below), battery charge limit, a fan curve editor for each fan and profile, CPU and GPU power limits, the panel's refresh rate and overdrive. Talks straight to the ASUS firmware, as G-Helper does |
| Drivers | Your driver and the newest Game Ready or Studio driver. Downloads it, checks it's signed by NVIDIA, and installs just the driver (no NVIDIA App, overlay or telemetry) or the full package, silently, with an optional clean install |
| Background | NVIDIA's and ASUS's services and processes, with the memory they hold. Turn off the ones you don't need in one click; the display driver, Fn keys and touchpad are kept |
| Tray | What starts when you sign in (nothing, the tray icon, or the window), the tray icon itself, and which controls its panel and menu show |

CPU and GPU temperature, fan speeds, the power profile and the battery stay
along the bottom of every page, read every two seconds from the firmware.
Settings > Volt hides them.

**The look** (Settings, `Ctrl ,`): dark or light, the accent, the fonts, the
corners, and the readings as floating islands or one bar, for Still, Reel, Leaf and
Volt together or just this one. One
[theme file](docs/DESIGN.md#the-theme-file) holds it all, with any color and text
size.

<p align="center">
  <img src="docs/screenshots/gpu.png" alt="Volt's GPU page: clocks, temperature, power, load and video memory, and the tuning controls" width="900">
</p>

<p align="center">
  <img src="docs/screenshots/tray-panel.png" alt="The tray's panel: tiles for the power profile, GPU mode, display mode, screen and charge limit" width="400">
</p>

**The tray** (the Tray page, `Ctrl 6`): quick settings from the
notification area, like G-Helper's window and NVIDIA's GPU switcher.
**Click** the bolt for a panel of tiles: power profile, GPU mode (Eco,
Standard, Ultimate, and **Optimized**: the NVIDIA GPU turns off when you
unplug and back on when you plug in), NVIDIA's display mode, refresh rate
and overdrive, charge limit, with the temperatures, fans and battery beside
them, and "Start at sign-in". **Right-click** it for the same as a menu.
Before turning the GPU off it names the apps using it and asks; when
unplugging, it leaves the GPU on for them and tells you. The Tray page
chooses which groups show.

The icon is native Win32, about 2 MB of memory, and reads the hardware only
when you open it or the charger changes. The panel is its own process
(about 150 MB while open, for the GPU-drawn window): it starts when you
click and quits when you click elsewhere. What starts at sign-in is the
Run value Settings > Apps > Startup lists.

**Display mode** is NVIDIA's setting for laptops with Advanced Optimus
(NVIDIA App > System > Displays): Automatic Select, NVIDIA GPU only, or
Optimus. Volt reads it from the driver and shows it on the Laptop page and
in the tray. All three switch without a restart, through the NVIDIA driver
itself, so NVIDIA App isn't needed. Moving the screen to the other GPU takes
a few seconds. NVIDIA GPU only needs the NVIDIA GPU on (Standard, not Eco).

NVIDIA doesn't document this switch, so a driver update could break it. If
the driver doesn't have it, Volt uses NVIDIA App's, if that's installed.
With neither, Volt sets **NVIDIA GPU only** the way G-Helper does,
through the laptop's MUX (the Ultimate GPU mode, after a restart), and
leaving it gives the panel back to whichever of the other two NVIDIA has
saved.

**Apply at sign-in** (Settings > Volt): the firmware forgets custom fan
curves and power limits when the laptop restarts. With this on, a scheduled
task runs `volt --apply` when you sign in: it sets your profile, curves,
limits, charge limit and GPU tuning again and exits.

## Before you start

Quit **G-Helper** and **Armoury Crate** (or uninstall them), and turn off
G-Helper's "Run on Startup". Two apps setting the same firmware will undo
each other. On its first start, Volt
takes your power profile and charge limit from G-Helper's settings if it
finds them.

## What it asks for

Volt runs as you. These changes need administrator rights, and Windows asks
(UAC) when you press their button, which carries a shield:

- GPU clock offsets and power limit
- 3D settings, on some systems
- Installing a driver
- Changing services
- Turning the sign-in task on or off

Each runs as a separate, short-lived `volt.exe` that does the one thing and
exits. Switching the GPU to or from Ultimate needs a restart, and Volt asks
before it does either.

## Shortcuts

| Key | Action |
| --- | --- |
| `Ctrl 1` … `Ctrl 6` | GPU, Graphics, Laptop, Drivers, Background, Tray |
| `Ctrl Tab` / `Ctrl Shift Tab` | Next / previous page |
| `F5` | Read the page again |
| `Ctrl B` | Show / hide the sidebar |
| `Ctrl ,` | Settings |
| `F` / `F11` | Maximize the window / put it back |
| `Esc` | Close Settings or a question |
| `?` | All shortcuts |

## Not in Volt

On purpose, to keep it small: recording and Instant Replay, the in-game
overlay, per-game profiles and game optimisation, RTX Video, digital
vibrance and color settings, keyboard backlight and AniMe Matrix, and
NVIDIA's account features. If you use those, keep NVIDIA App for them (it
can live alongside Volt), or turn off its services on the Background page
when you don't.

## Install

Download the installer from the
[latest release](https://github.com/vyeos/volt/releases/latest):
[volt-windows-x64-setup.exe](https://github.com/vyeos/volt/releases/latest/download/volt-windows-x64-setup.exe).
No admin rights needed. A portable
[zip](https://github.com/vyeos/volt/releases/latest/download/volt-windows-x64.zip)
is there too.

Or from PowerShell (run again to update):

```powershell
irm https://raw.githubusercontent.com/vyeos/volt/main/scripts/install.ps1 | iex
```

Volt updates itself: when a new version is out, the title bar shows
**Update**.

## From a terminal

```powershell
volt laptop          # open on a page: gpu, graphics, laptop, drivers, background, tray
volt --tray          # the tray icon on its own (one at a time)
volt --panel         # the panel a click on the tray icon opens
volt --probe         # print everything Volt can read, changing nothing
volt --probe --gpu   # also the NVIDIA GPU and 3D settings (wakes the GPU)
```

If something reads wrong on your laptop, the probe's output is the most
useful thing to put in an issue.

## Build

```sh
cargo run --release
```

You need Rust (stable) and the Visual Studio C++ build tools. Nothing else:
NVIDIA's and ASUS's libraries are loaded at run time from the driver.

## Tests

```sh
cargo test --bins                                   # no hardware needed (CI runs these)
cargo test --bins -- --ignored --test-threads 1     # read the real laptop and GPU
```

The second set only reads: it checks that the firmware's temperatures,
fans, fan curves, GPU mode and limits, NVML's readings, the 3D settings and
the driver all answer sensibly on the machine it runs on. Nothing is set.

## Status

Developed and tested on an ASUS ROG Zephyrus G14 (2024) with an RTX 5060
Laptop GPU. Other ASUS laptops use the same firmware interface and should
work, though some firmware doesn't report every value (a G14 has no GPU
temperature or power profile to read; Volt shows NVIDIA's temperature and
the profile it last set). Desktop PCs and other brands get the NVIDIA pages
only. Issues welcome.

[DESIGN.md](docs/DESIGN.md) has the design rules,
[ARCHITECTURE.md](docs/ARCHITECTURE.md) how the code is laid out and how it
talks to the hardware, and [RELEASE.md](docs/RELEASE.md) how releases are
built. Volt shares its design with [Still](https://github.com/vyeos/still),
[Reel](https://github.com/vyeos/reel) and [Leaf](https://github.com/vyeos/leaf).

## Credits and license

Volt is MIT licensed, and its icons are its own. It uses Windows' fonts and
bundles none.

- The ASUS firmware's device ids and their meaning come from the work of
  [G-Helper](https://github.com/seerge/g-helper) and the asus-linux project.
  Volt uses those facts about the hardware, not their code.
- NVIDIA's interfaces are used as documented in NVML's `nvml.h` and the
  [NVAPI SDK](https://github.com/NVIDIA/nvapi). Volt is not made by or
  affiliated with NVIDIA or ASUS; NVIDIA, GeForce, G-SYNC, ASUS, ROG and
  Zephyrus are their owners' trademarks.
