# Releasing

How Volt is built, packaged and published. It is the house's release setup
(as in [Still](https://github.com/vyeos/still/blob/main/docs/RELEASE.md)) cut
down to Windows: Volt talks to the ASUS firmware, NVML and NVAPI, which are
all Windows interfaces, so there are no Linux or macOS builds.

## The idea

- **One tag, one release.** Pushing a tag like `v0.2.0` builds Volt in CI,
  tests the installer, and publishes a GitHub release. Nothing is built or
  uploaded by hand.
- **Fixed file names.** Each release has the same asset names, so
  `releases/latest/download/<name>` always points at the newest build. The
  README, the install script, the updater and the workflow all use these
  names.
- **No admin rights to install.** The installer works for the current user
  and uninstalls cleanly. Volt asks for administrator rights (UAC) only when
  a change needs them, and only for that change.
- **Tested before it ships.** The job installs what it just built on the
  runner, runs `volt --probe`, uninstalls it, and checks that nothing is
  left.
- **Self-contained.** The binary carries its icons and app icon. What
  it uses from the system (`nvml.dll`, `nvapi64.dll`, the ASUS driver,
  `curl.exe`, `schtasks.exe`) is loaded from System32 when needed, and its
  absence is shown, not fatal.

## Release files

| File | What it is |
| --- | --- |
| `volt-windows-x64-setup.exe` | Inno Setup installer: Start menu, `PATH`, Settings > Apps entry |
| `volt-windows-x64.zip` | Portable: unzip and run `volt.exe` |
| `SHA256SUMS` | Checksums the updater verifies downloads against |

Keep this table, the header comment in `release.yml`, `scripts/install.ps1`
and the README's download links in step whenever a name changes.

## Repository layout

```
.github/workflows/ci.yml        build and test on Windows, every push and PR
.github/workflows/release.yml   build, package, test and publish on a version tag
installer/windows/volt.iss      Inno Setup script
assets/brand/logo.svg           source of every icon
assets/brand/logo-small.svg     simplified mark for 16–32 px
build.rs                        renders the SVGs into a multi-size .ico
scripts/install.ps1             one-liner install, update and uninstall
```

## Versioning

- The version lives in one place: `version` in `Cargo.toml`. The workflow
  reads it from there for the installer.
- Tags are `v` plus that version: `v0.2.0`.
- Builds use `--locked`, so commit `Cargo.lock`.

## Cutting a release

1. Bump `version` in `Cargo.toml` and run `cargo build` so `Cargo.lock`
   follows.
2. Try the release build on real hardware (see "Before a release" below).
3. Commit, push to `main`, and wait for CI to pass.
4. Tag and push the tag:

   ```sh
   git tag v0.2.0
   git push origin v0.2.0
   ```

5. The Release workflow builds, tests the installer, then publishes the
   release with notes generated from the commits since the last tag.

To try the packaging without publishing, run the Release workflow by hand
from the Actions tab (`workflow_dispatch`). It builds and tests everything
and keeps the files as workflow artifacts. The publish job only runs for
tags.

## What the jobs do

**Windows** (`windows-latest`)
- `cargo build --release --locked` and `cargo test --release --locked --bins`.
- Portable zip of the exe.
- Downloads a pinned Inno Setup version and compiles `volt.iss` with the
  version, the exe folder and the `.ico` that `build.rs` made.
- Installs with `scripts/install.ps1 -Installer <file>`, checks the exe, the
  Start menu shortcut and `PATH`, runs `volt --probe` (it reads only, and on
  a runner finds no ASUS device or NVIDIA GPU, which it must survive),
  uninstalls and checks that all of it is gone.

**Release** (`ubuntu-latest`, tags only)
- Downloads the Windows job's files, writes `SHA256SUMS`, and runs
  `gh release create <tag> dist/* --generate-notes`.

## Before a release

CI has no ASUS laptop and no NVIDIA GPU, so these are tried by hand on one,
with the release build:

- `cargo test --bins -- --ignored --test-threads 1` passes: the read-only
  tests against the firmware, NVML, the 3D settings and the driver
  (`src/hw/on_device.rs`).
- `volt --probe --gpu` reads everything it should (compare with the last
  release's output on the same laptop).
- The tray starts from the Tray page. A click opens the panel above the
  icon with the current profile, GPU mode, display mode, rate and charge
  limit; a click elsewhere or a second click on the icon closes it; a
  right-click opens the menu with the same. A second `volt --tray` exits at
  once, and Optimized ("Eco on battery") switches when the charger is
  pulled and plugged back.
- The Tray page's sign-in choice shows in Settings > Apps > Startup, and
  turning a group off there takes it out of the panel and the menu.
- Each page opens and shows the right values, on a dark and a light background,
  with islands and one bar; the readings tick.
- Power profile, charge limit and a fan curve apply, and the fans answer.
- GPU tuning and a 3D setting apply through UAC, and survive closing Volt.
- The sign-in task turns on and off, and applies after signing out and in.
- A driver check finds the newest version. Installing one is tried when a
  new driver is out, or by reinstalling the current one.
- GPU mode changes (Eco, Standard, Ultimate) are tried last: Ultimate needs a
  restart. Picking Ultimate and then Standard again, without restarting, leaves
  nothing waiting, in the window and in the tray.

## Installer

- Per-user by default (`PrivilegesRequired=lowest`) into
  `%LOCALAPPDATA%\Programs\Volt`, with an all-users option in the dialog.
- The `AppId` (`{6B50B59F-E390-445B-9E09-17A55ED1CDD5}`) must **never
  change**: Windows uses it to find the installed app and upgrade it in place.
- Adds the install folder to `PATH` (so `volt --probe` works in a terminal),
  an App Paths entry for Win+R, and an uninstall entry. Volt opens no files,
  so it registers no file types.
- After an update, starts the tray again if the Run value starts the tray
  (the update closed it).
- The uninstaller closes the tray and any window, removes the Run value
  (tray or window), and deletes the sign-in task (`Volt\Apply settings`). If the task
  was created with rights the uninstaller doesn't have, the deletion fails
  quietly; the task then does nothing at sign-in.
- `CloseApplications=yes` so an update can replace a running exe.

## Install script

Meant to be piped from the `main` branch; running it again updates Volt:

```powershell
irm https://raw.githubusercontent.com/vyeos/volt/main/scripts/install.ps1 | iex
```

- Downloads `volt-windows-x64-setup.exe` from `releases/latest/download/`
  and runs it silently for the current user
  (`/VERYSILENT /CURRENTUSER /CLOSEAPPLICATIONS`).
- `-Uninstall` finds the uninstall entry by `AppId` and waits for it to
  finish.
- `-Installer FILE` runs a given installer instead, so CI can test the file
  it just built.

## Updates

Volt updates itself from these releases (`src/family/update.rs`, shared with
the other apps):

1. A few seconds after starting, then every six hours, it asks where
   `github.com/vyeos/volt/releases/latest` redirects and reads the version
   from the tag, through the system's `curl`.
2. If the release is newer, it downloads the file matching how it was
   installed (the setup exe or the zip) and checks it against the release's
   `SHA256SUMS`.
3. The title bar then shows **Update to x.y.z**. Clicking it runs the setup
   silently with `/RELAUNCH=1` (the installer's `[Run]` section starts Volt
   again), or swaps the portable exe in place.

Development builds only announce a release. Settings has a switch to turn
the checks off.

## App icon

`build.rs` renders `assets/brand/logo.svg` with `resvg` into a multi-size
`.ico` (16–256 px) embedded as resource 1. Sizes up to 32 px use
`logo-small.svg`, a simplified bolt that stays legible. The installer reuses
the same `.ico`.

## Things that bit us

- Release builds set `windows_subsystem = "windows"` so no console window
  opens. `volt --probe` attaches to the terminal it was started from
  (`platform::attach_console`) so it can still print; PowerShell doesn't
  wait for a GUI app, so in scripts pipe its output (`volt --probe |
  Out-Host`) to wait and get the exit code.
- Mark binary files in `.gitattributes` (`*.png`, `*.ico`, `*.ttf binary`)
  and shell and YAML files as `eol=lf`, or Windows checkouts break the
  scripts.
- NVIDIA's lookup service answers with the version as `621.47` but Windows
  stores the driver as `32.0.16.2147`; `driver::nvidia_version` converts
  between the two. Compare versions only in NVIDIA's form.
