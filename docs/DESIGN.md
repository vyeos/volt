# Design

How Volt looks and why. It follows the house design, the same in
[Still](https://github.com/vyeos/still), [Reel](https://github.com/vyeos/reel),
[Leaf](https://github.com/vyeos/leaf) and Volt: soft panels, thin borders, quiet
fills, islands floating over the content, and one accent. The first part of this
file is what they share; the second, from [Volt's window](#volts-window) on, is
Volt's own.

## Principles

1. **The content is the interface.** The window is mostly the page: settings and
   readings. What is always there floats over it on small islands.
2. **Quiet.** Everything is a thin veil of the foreground over the
   background. The accent is the only color, and it means something: this is
   on, this is selected, this is the one thing to do.
3. **Soft, not decorated.** Rounded panels, one hairline border, one shadow
   under what floats. No gradients, glows or tracked capitals. The app icon is
   the one thing with depth.
4. **Everything has a key.** Every action has a shortcut, tooltips name it,
   and `?` lists them all.
5. **Few settings.** Settings offers what most people would look for; the
   theme file has the rest.

## Shared keys

The apps answer the same keys for the actions they share.

| Action | Keys |
| --- | --- |
| Maximize / restore the window (in place of full screen) | `F` or `F11` |
| Show / hide the sidebar | `Ctrl B` |
| Shortcuts | `?` |
| Settings | `Ctrl ,` |

A shared action gets one key (two at most), not a key for every habit.

## The theme file

One file sets the look of every app: `theme.toml` in the folder the apps share
(`%APPDATA%\vyeos`). Open apps pick up a change within two seconds.

```toml
[look]                   # every app
background = "#141417"
foreground = "#fafafa"   # every grey, border and fill is mixed from these two
accent = ""              # "" = each app's own
corners = "soft"         # sharp, soft, round
bars = "islands"         # islands, bar
font = ""                # "" = Segoe UI Variable on Windows
mono_font = ""           # "" = Cascadia Mono on Windows
text_size = 100          # percent, 80 to 130

[volt]                   # only what is different in Volt
bars = "bar"
```

Settings > Look changes the same file, for all apps or only this one: the
fonts too, from what is installed. Other colors and the text size are for the
file. Everything drawn has to
work in all of it: light and dark, each kind of corners, 80 to 130% text,
islands and one bar, and a change between them while the app runs.

## Color

Worked out in `src/family/look.rs` from the background, the foreground and the
accent. Drawing code calls `theme::*` and never names a color itself.

| Function | What it is | Use |
| --- | --- | --- |
| `window` | the background | the tray's panel; with one bar, behind the page |
| `stage` | background toward black, solid | behind the page with islands; the sidebar with one bar |
| `elevated` | a step above the background, solid | cards, islands, the sidebar with islands, messages, dialogs, tooltips |
| `scrim` | black at 50% | behind a dialog |
| `border`, `border_strong` | foreground at 8%, 14% | dividers and controls; things that float |
| `fill`, `hover`, `active` | foreground at 6%, 9%, 14% | at rest; under the pointer; selected, open or pressed |
| `track` | foreground at 18% | progress tracks |
| `text`, `text_muted`, `text_faint` | foreground, 30% and 48% toward the background | main text; labels and idle icons; details and hints |
| `accent`, `accent_hover` | Volt's is `#6cc38a`, a clear green | what is on, the primary button, the fan curve, "Running", "New" |
| `accent_subtle` | accent at 16% | behind something that is on |
| `on_accent` | near-black or white, whichever reads | text on the accent |
| `danger`, `on_danger` | `#f87171`, and what reads on it | errors; the close button under the pointer |

On a light background the accent is darkened until it reads. Something that is
on has the accent on `accent_subtle`; one choice among several has `active`
behind it and plain text.

## Type

| Role | Size | Weight |
| --- | --- | --- |
| Interface text | 13 | Regular; Medium for names and buttons |
| Buttons, tooltips, messages | 12.5 | Medium |
| Group heading | 12.5 | SemiBold, `text_muted` |
| Numbers that change, paths, keys | 11–12, mono | Regular |
| Page or dialog title | 16–17 | SemiBold |
| Large readings | 21, mono | Regular |

- Windows' own Segoe UI Variable and Cascadia Mono, as in Hull, until other
  fonts are chosen in Settings. Nothing is bundled.
- Every size goes through `fs()`, which applies the theme's text size.
- Sentence case everywhere. Short, plain copy: "You have the newest driver". An error says
  what happened and stops.

## Shape and spacing

| Element | Size | Radius |
| --- | --- | --- |
| Dialog, Settings | 20 px inside | 16 |
| Island, on-screen message | 42 px tall, 5 px inside | 14 |
| Menu, file info | 5 px inside | 12 |
| Title bar cluster | 32 px tall | 10 |
| Button, icon button, field, segments | 30 px tall | 9 |
| Menu row, chip | 30, 28 px tall | 8 |
| Key cap | 20 px tall | 5 |

- Every radius goes through `r()`, which applies the theme's corners; full
  rounds through `pill()`.
- Spacing steps: 2, 4, 6, 8, 10, 14, 20 px. Islands stand 14 px from the edge
  and 8 px apart.

## Icons

- 24 × 24 view box, shown at 16 px. Strokes 1.7, round caps and joins, 2–3 px
  corners on boxes.
- The common ones are in `src/family/icons`, the same files in every app, and
  Hull draws the same shapes. What only Volt needs (the GPU, gauges, the shield)
  is in `assets/icons`, to the same rules, which a test checks.
- Color comes from the element, never from the SVG.
- The window's buttons are drawn like the rest: 31 px boxes with the same
  hover, in the title bar's row. Close turns `danger`, with `on_danger` on it.
- **The app icon** (`assets/brand/logo.svg`) is a green bolt, light at the
  top and deep at the tip, striking a white line, on a near-black tile lit from above.
  `logo-small.svg` is a simpler drawing for 16–32 px. `build.rs` renders both.

## Motion

- Ease-out, 180 ms for what appears, 160 ms for a switch. What a key opens
  many times a day (Settings, dialogs) doesn't animate, and hover is instant.
- With Windows' animation effects off, nothing moves (`theme::still()`).

The widgets that follow all this are in `src/family/kit.rs`. Use them before
drawing something new, and change them in every app or in none.

## Volt's window

```text
 +------------------+                   ( read keys settings )  _ [] x
 | [side]           |
 | GPU         45°C |  Laptop
 | Graphics         |  Power, GPU mode, battery, fans and the screen
 | Laptop    Silent |
 | Drivers          |  Power
 | Background       |  +------------------------------------------------+
 | Tray             |  | Power profile        ( Silent Balanced Turbo ) |
 |                  |  | GPU mode            ( Eco Standard Ultimate )  |
 | (V) Volt 0.2.0   |  +------------------------------------------------+
 +------------------+     ( 46°C | 2200 · 2400 · 3700 rpm )  ( Silent | 80% )
```

Volt is a console, not a viewer: its content is settings and readings. The
rules it adds to the shared ones:

1. **The settings are the interface.** A page is one column of rows: a name, a
   few words on what it does, the control. No tabs within pages, no gauges.
2. **Say what needs administrator rights.** Its button carries the shield, and
   Windows asks only when it is pressed.
3. **Ask before what can't be undone quickly**: a restart, the GPU off, a driver
   install, services off. Everything else applies at once.
4. **Nothing left running unasked.** When the window closes, Volt is gone.
5. **Show only what is there.** A control the laptop doesn't have is left out, or
   dimmed with the reason in its tooltip; a reading it doesn't give is left out.

**The sidebar** is the one in Hull's Settings: a column of the window's whole
height, 196 px wide, rows 36 px tall with 9 px corners, and Volt's mark and
version at the foot. It follows the theme like the other controls:

- islands: a panel floating 8 px inside the window, `elevated` on the `stage`,
  with a border and 14 px corners;
- one bar: flush with the window's edges, in `stage`, with the page a step above
  it in the window's own color. The step is the edge; there is no line.

The current page has `active` behind it, a SemiBold name and its icon in the
accent. At the right of a name, in small mono, a word of state: the GPU's
temperature, the power profile, "New" in the accent when a newer driver is out.
At the top is the button that hides it, not lit, since the open sidebar shows its
own state.

**Title bar.** It has the page's color. Beside an open sidebar it is only as wide
as the page; with the sidebar hidden it has the whole width, with the sidebar's
button and the page's name at the left. At the right, the update button when there
is an update, then Read again (`F5`), Shortcuts and Settings. A settings app has no
use for full screen, so `F` and `F11` maximize.

**Pages** are a column of at most 820 px with 28 px either side
and 22 px between sections.

| Part (`src/ui/page.rs`) | |
| --- | --- |
| `header` | the page's name at 17 px SemiBold, and one line about it |
| `section` | a group heading, with a choice or a quiet button at its right where one belongs |
| `rows`, `row` | a card (`elevated`, one border, 14 px corners) of rows at least 54 px tall, a hairline between them. The control moves under the name where there is no room beside it |
| `choice` | one of a few, in `kit`'s segments |
| `stepper` | a value in mono between minus and plus; in the accent until it is applied |
| `stat` | a reading: its name, a number at 21 px mono with its unit, what it is out of |
| `notice`, `note` | why something is missing; small print under a section |
| `primary_when` | Apply and Save fill with the accent only while there is something to save |

- Single choices (a profile, a charge limit) apply as they are clicked. What goes
  together (GPU tuning, power limits, a fan curve, the 3D settings) is collected
  and applied with one button.
- A power limit you haven't changed says "Default": the firmware doesn't tell
  what it uses, so Volt doesn't make up a number.
- Row texts are fragments without a full stop.

**The fan curve** is a plotted line with round points on a grid of 0 to 100%,
and the accent at 12% under it. Points go up and down; the temperatures are the
firmware's. Each has its temperature and speed under it in mono. A curve belongs
to one power profile, and the heading names it.

**The readings** along the bottom are groups in `kit`'s `dock`. As islands over the
page, which runs under them and ends clear of them: temperatures and fans, then
the power profile and the battery. On one bar, under the page: the power profile
first, then temperatures and fans, and the battery at the far end. Settings can
hide them, and the page takes the room. They show state and are not buttons. Temperatures are plain text: the accent never means "hot".

**Dialogs** have a title that asks, a sentence on what will happen, Cancel (Esc)
and the primary. Nothing is bound to Enter, and the page's own keys wait while a
dialog is open.

**Settings** has a Volt page (`src/ui/prefs.rs`): the readings along the bottom,
applying your settings at sign-in, and deleting driver downloads.

**Messages** show at the top middle of the page. A failure says what failed and,
where there is something to do about it, what.

## The tray

A click on the notification icon opens the panel, a right-click the menu. The
Tray page turns groups off in both.

**The panel** is 404 px wide, in the corner by the taskbar, with the system's
rounded corners. Each group is a heading (icon, name, its value in the accent, its
readings at the right in mono) over one row of equal tiles.

- A tile is 60 px tall with an 18 px icon over its word, or 34 px with the word
  alone (rates, percentages). The chosen one has `accent_subtle` behind it and
  its icon in the accent; the others have `fill`. One that can't be picked is
  dimmed, with the reason in its tooltip.
- A gauge whose needle sits low, up or high stands for the three profiles; a leaf
  for Eco, the graphics card for Standard, a bolt for Ultimate and NVIDIA GPU
  only, a plug for Optimized, a chip for Optimus.
- A change shows at once and is corrected by what the hardware answers.
- It goes when you click elsewhere or press Esc: it is a flyout, not a window.

**The menu** is Windows' own, so it follows Windows' light or dark mode and not
the theme file. A choice of several has a radio dot, an on/off a check; groups
have a grey label and a line between them. Questions are Windows' message boxes
and outcomes its notifications. A change that simply worked says nothing.

The tooltip is the summary: profile and GPU mode, readings, battery.

## States

- **Loading**: a line along the top of the page while something is read or
  applied. A driver download has a progress bar of its own.
- **Missing**: no ASUS firmware, no NVIDIA driver: a notice in place of the
  controls, saying what it takes. The rest of Volt works.
- **Error**: a message, or a notice where the control would be, with Try again.
