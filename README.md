<h1 align="center">Fatality</h1>

<p align="center"><b>Grand Theft Auto VI (Xbox Series version) running natively on Windows PC</b><br>
from your own copy of the game.</p>

<p align="center"><a href="https://discord.gg/projectfinality">Discord</a></p>

<p align="center">
<b>44 FPS</b> in the story &nbsp;·&nbsp; <b>37 FPS</b> in free roam &nbsp;·&nbsp; free roam mode &nbsp;·&nbsp; DualSense support
</p>

---

> **No game files are included.** Fatality runs the game's code on your PC from files you own
> (the Xbox Series v1.0.2.1 folder that contains `game_scarlett_master.exe`). It is not
> affiliated with or endorsed by Rockstar Games, Take-Two Interactive, Microsoft, NVIDIA or AMD.
> See [Legal](#legal) and [docs/asset-policy.md](docs/asset-policy.md).

## Quick start

About 15 minutes, most of it downloads and the first build. Run everything in **PowerShell**.
French: [LISEZMOI.md](LISEZMOI.md).

**1. Have the game.** You need your own copy of GTA VI for Xbox Series, version 1.0.2.1: the
folder that contains `game_scarlett_master.exe`. Fatality does not provide it.

**2. Install the tools** (once). Rust, Git and the C++ build tools:

```powershell
winget install --id Rustlang.Rustup -e
winget install --id Git.Git -e
winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override "--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
```

Close and reopen PowerShell afterwards. (Without winget: [rustup.rs](https://rustup.rs),
[git-scm.com](https://git-scm.com) and the Visual Studio Build Tools with
"Desktop development with C++".)

**3. Download and build Fatality.** The right Rust version is picked automatically.

```powershell
git clone https://github.com/MiguelSilva34/fatality.git
cd fatality
cargo build --release --locked -p victory
```

This makes `target\release\fatality.exe` (the first build takes a few minutes).

**4. Play.** Replace the path with your own game folder:

```powershell
target\release\fatality.exe play "D:\Games\GTA6\game_scarlett_master.exe" --series-s
```

Free roam (no intro, no mission), in the same PowerShell window:

```powershell
$env:FATALITY_FREEROAM = "1"
target\release\fatality.exe play "D:\Games\GTA6\game_scarlett_master.exe" --series-s
```

**5. First launch.** It is slow because the game's shaders are translated for your GPU.
In game press **F1** → **PRELOAD SHADERS** once; later launches reuse the cache. **F1** opens
the settings, **F3** the statistics. Settings, logs and saves live in `%LOCALAPPDATA%\Fatality`.

**Update later:** in the `fatality` folder, run `git pull` and then the same `cargo build` line.

> **Trouble?** An antivirus may quarantine a freshly built `.exe`: if `fatality.exe` disappears
> or Windows says "Access denied", check the quarantine. `cargo` not found: reopen PowerShell
> after step 2. More options are under [Run](#run).

## Christmas update: mod menu

🎄 Fatality has an in-game **mod menu for single player**, opened with **F2**. Version 2 is a
new menu: see-through panel, smooth animations, a Christmas theme with snow (on by itself in
December), notifications, a search over every page, favourites and hotkeys. It is off by
default; turn it on before you start the game:

```powershell
$env:FATALITY_MOD_MENU = "1"
target\release\fatality.exe play "D:\Games\GTA6\game_scarlett_master.exe" --series-s
```

<img src="docs/media/18-mod-menu-v2.jpg" width="70%" alt="The F2 mod menu, version 2: a search result, a notification, the Christmas header">

| Key | Pad | In the menu |
|---|---|---|
| **F2** | **View + D-pad Right** | Show or hide the menu |
| **Up / Down** | D-pad | Pick a line (hold to scroll) |
| **Left / Right** | D-pad | Change a value (sliders, choices) |
| **Page Up / Page Down**, **Home / End** | **LB / RB** | Jump through a long list |
| **Enter** | **A** | Run the line or open the page |
| **Backspace / Esc** | **B** | Back one page (closes the menu on the first page) |
| **Tab** | **X** | Search every page by name (type letters, Enter runs a result) |
| **F** | **Y** | Add the line to *Mes favoris*, or take it off |
| **Numpad 1-9** | | On a line, menu open: bind that key to it. Menu closed: run it |

While the menu is shown the game gets neither the keyboard nor the pad. What it does:

- **Player:** god mode, heal, fast regeneration, never wanted (and +1 star), ignored by
  everyone, invisible, no ragdoll, infinite stamina, run speed, super jump, no gravity, drunk,
  noclip (ZQSD or WASD, Space up, Ctrl down, Shift faster), your position.
- **Weapons:** infinite ammo, refill, explosive bullets, one-shot kills, the game's loadouts.
- **Vehicles:** repair, indestructible, auto-repair, wash, flip, refuel, boost, engine power,
  doors, locks, lights, tyres, the nearest vehicle, the trunk.
- **Vehicle spawner:** about 300 named vehicles in seven families (cars, bikes, utility,
  emergency, boats, aircraft, trailers), a search by name, favourites, a random one, and
  *Monter dedans* to sit in the new vehicle. The game's unnamed models are listed too.
- **World:** a time-of-day slider, morning / noon / evening / night, freeze time, 13 weathers,
  game speed, traffic, police and trains, gravity, clear the area.
- **Teleport:** to the map waypoint, places, **your own bookmarks** (kept between games),
  **undo** the last teleport, forward, up, down to the ground.
- **Peds:** passers-by density, fleeing peds, spawn a copy of you, Jason, Lucia or Mandy,
  **bodyguards** (1 to 5 at a time, armed, in your group), dismiss them.
- **Camera and screen:** free camera and its field of view (experimental), steady camera,
  **clean recording** (hides the menu, notifications and the FPS line; F2 brings them back),
  an **info widget** at the top right (FPS, position, speed, game time).
- **Menu settings:** theme (auto, Fatality, Ocean, Sunset, Christmas), snow, hotkeys.

Badges: **NEW** for what came with version 2, **EXP** for what works but is not checked
everywhere yet, **SOON** (greyed out) for what does nothing yet. The theme, snow, widget,
favourites, hotkeys and bookmarks are kept in `modmenu.ini` in `%LOCALAPPDATA%\Fatality` (or
`FATALITY_HOME`). The menu's labels are in French. Every action calls the game's own script
functions locally: **single player only**, nothing is sent over the network and the save is not
edited. `FATALITY_MOD_MENU_BLEND=0` draws the menu without see-through (a plain copy).
The menu's letters are made during the loading screens, so opening it does not stall a frame;
shown, it costs about 0.1 ms a frame (the page is read again only when it changes). Hidden, it
draws nothing; a small thread still reads F2, the numeric keypad and the pad (an empty pad slot
is looked at every 2 s only). The keys and the pad only work while the game's window is in
front, and a key that closes the menu is kept from the game until it is let go.

## Gallery

<p align="center">
<img src="docs/media/10-city-downtown.jpg" width="49%"> <img src="docs/media/11-jason-closeup.jpg" width="49%">
<img src="docs/media/12-lucia-closeup.jpg" width="49%"> <img src="docs/media/14-keys-aerial.jpg" width="49%">
<img src="docs/media/13-boat-bay.jpg" width="49%"> <img src="docs/media/15-cutscene-boat.jpg" width="49%">
<img src="docs/media/16-interior-bar.jpg" width="49%"> <img src="docs/media/17-iguana-road.jpg" width="49%">
</p>

<p align="center"><sub>Downtown in free roam · Jason in the mangroves · Lucia, prison interview · the Keys from the air ·
crossing the bay by boat · Jason and Brian on the boat · a bar at night · an iguana on a Leonida road</sub></p>

<p align="center"><sub>Screenshots taken while playing with Fatality, to show what it does. Grand Theft Auto VI
and its images © Rockstar Games / Take-Two Interactive; shown without commercial use and removed on
request (<a href="COPYRIGHT_POLICY.md">copyright policy</a>).</sub></p>

## Status

**The whole game world renders and the story is playable at 40+ FPS.** Measured on Windows 11,
NVIDIA RTX 5080 16 GB, Intel i9-14900KF, Series S profile, DLSS Quality, 7-minute runs.

| Scene | Average FPS | 1% low |
|---|---|---|
| Story (normal start) | **44.1** | **29.6** |
| Free roam, in the city | **36.6** | **19.8** |

Compared with VIctory-Neo before the changes below (the previous Fatality release ran the
prologue at 9.1 FPS):

| Scene | Before | Now | Gain |
|---|---|---|---|
| Story, average | 39.6 | 44.1 | +11 % |
| Story, 1% low | 20.7 | 29.6 | +43 % |
| Free roam, average | 31.1 | 36.6 | +18 % |
| Free roam, 1% low | 13.0 | 19.8 | +52 % |

Almost all the long hitches (frames over 100 ms) are gone.

| Area | State |
|---|---|
| Boot, menus, profile screen | work |
| Intro cutscenes, subtitles | play through, lit |
| Story missions | playable (prison, mangroves, boat, city) |
| Open world, traffic, police, wanted level | works |
| HUD, minimap, map, weapon wheel | work |
| Characters and faces | rendered |
| Free roam without missions | works (`FATALITY_FREEROAM=1`) |
| Xbox pads, DualSense, DualShock 4, keyboard | work |

## What's new

- **Christmas update: the F2 mod menu, version 2** (`FATALITY_MOD_MENU=1`, single player): a
  new see-through, animated menu with a Christmas theme, notifications, search, favourites and
  hotkeys; a vehicle spawner by family, bodyguards, a time-of-day slider, teleport bookmarks
  and undo, free camera, clean recording and an info widget. See
  [Christmas update](#christmas-update-mod-menu).
- **Based on VIctory-Neo.** Fatality now follows [KyleS98/VIctory-Neo](https://github.com/KyleS98/VIctory-Neo),
  which brings together the best VIctory forks: the full world on NVIDIA, DLSS and frame
  generation, faster shader translation, and the world no longer stalls for 30 s on NVIDIA drivers.
- **Faster memory allocator** (mimalloc) in release builds.
- **Lazy compares** (from brendanbell87/VIctory-Neo): game buffers are no longer compared
  again on every frame when nothing has written to them.
- **Even frame pacing** (from SandBar): frames are presented at a steady rhythm, which removes
  most of the stutter for a tiny bit of latency. `FATALITY_PRESENT_PACE=0` turns it off.
- **Free roam mode.** With `FATALITY_FREEROAM=1` the story does not start: no intro, no
  mission. You start on foot in the city in the afternoon, with the full HUD, minimap, weapon
  wheel, crosshair and wanted stars. Vehicle trunks open with **G**.
- **Your own window and settings folder:** "Grand Theft Auto VI" window with an FPS line,
  settings, logs, caches and saves in `%LOCALAPPDATA%\Fatality`.

## Known issues

- **First launch is long:** the game's shaders are translated for your GPU. Press **F1** →
  **PRELOAD SHADERS** to prepare them all at once; later runs reuse the cache.
  Until then, a draw whose shader is not ready waits at most 30 ms a frame and is drawn a frame
  later (no half-second freezes); the passes faces and skins need wait longer.
  `FATALITY_PIPELINE_WAIT_MS=500` brings back the old wait.
- **Free roam starts behind a black screen** for about 1 min 40 s, with the sound muted, while
  the intro is skipped in the background.
- Some textures arrive late (orange walls or flat faces for a few seconds).
- A faint grid of light dots can show in some shade. `FATALITY_SHADOW_RAYS_OCCLUDED=1` removes
  it but leaves black speckles where the light reaches, so it is off by default (`=0`, like
  every other switch, turns it off; the upstream name `FATALITY_SHADOW_RAYS_LIT=1` does too).
- Frame rate can dip when the camera turns quickly in dense areas.
- Steering in cars feels weak (under investigation).
- **PCs with 16 GB of RAM** can still run out of memory in long sessions or in dense areas:
  the game then closes, or Windows says it is low on memory. Fatality starts such a PC with the
  low-memory profile (below) and frees memory early when it runs short, which makes this much
  rarer but not impossible. Close other programs (browsers, launchers) before playing, keep the
  Windows page file on automatic, and if it still happens, send the F3 panel's `RAM`, `COMMIT
  LEFT` and `SHARED` numbers with your report.

## Requirements

- Windows 10 or 11, 64-bit.
- A Direct3D 12 GPU with mesh shaders and shader model 6.6 (NVIDIA RTX 20 series or newer, AMD
  RX 6000 or newer), up-to-date drivers. Tested on an RTX 5080.
- 32 GB of RAM recommended, and an SSD. **16 GB works** with the low-memory profile below:
  expect Series S, no frame generation and textures capped at 2048, with fewer crashes than
  before but not none (see [Known issues](#known-issues)).

### Memory profile

`fatality play` picks settings from your RAM and your graphics card, and the first lines of the
log (and of the console window) say which: `memory profile low (16 GB or less) ...`.

| Your PC | What changes |
|---|---|
| 16 GB of RAM or less | **Low profile:** Series S, frame generation off, 2 shader workers, textures capped at 2048, smaller caches (`ALLOCATOR_TRIM`, `SLOT_EVICT`, `SNAPSHOT_POOL=64`, `CACHE_FILES`, `MEMORY_SAVER`). With a 12 GB card or more, up to 4 GB of game memory is kept on the card instead of in RAM (needs Resizable BAR). |
| 24 or 32 GB | **Middle profile:** 4 shader workers, `CACHE_FILES`, `MEMORY_SAVER`, `SNAPSHOT_POOL=256`. Series X and frame generation stay as you choose. |
| 48 GB or more | Nothing changes. |

Anything you set yourself wins: the F1 menu, an option such as `--series-x` or
`--framegen`, `--set VICTORY_X=...` or `FATALITY_X`. `FATALITY_RAM_PROFILE=off` turns the
profile off; `FATALITY_RAM_PROFILE=16` (or 32) runs a bigger PC as one of that size, for tests.

While playing, Fatality watches the memory Windows shares between RAM and the card (about 44 %
of your RAM: some 7 GB on 16 GB). From 80 % of it, it frees spare buffers sooner; from 92 %, it
also slows texture streaming and makes an emergency release. **F3** shows `RAM ... COMMIT LEFT`
and `SHARED used/budget` (`HIGH` or `FULL` when it is tight); with the low profile the FPS line
shows `SHARED` and `COMMIT` too. `FATALITY_SHARED_GOVERNOR=0` turns that watch off, the
emergency release with it.
- Your copy of Grand Theft Auto VI for Xbox Series, version 1.0.2.1.
- To build: [Rust](https://rustup.rs) (1.98.1, picked by `rust-toolchain.toml`) and the Visual
  Studio Build Tools ("Desktop development with C++").

## Build

```powershell
cargo build --release --locked -p victory
```

The program is written to `target\release\fatality.exe`.

## Run

```powershell
target\release\fatality.exe play "D:\Games\GTA6\game_scarlett_master.exe"
```

Nothing is written to the game folder.

| Option | Effect |
|---|---|
| `--series-s` | Series S profile (faster) instead of Series X. |
| `--series-x` | Series X profile, also on a 16 GB PC (which otherwise starts on Series S). |
| `FATALITY_RAM_PROFILE=off` / `16` / `32` | No memory profile / run as a PC of that many GB (see [Memory profile](#memory-profile)). |
| `FATALITY_FREEROAM=1` | Free roam: no intro, no mission, on foot in the city (see [docs/fatality.md](docs/fatality.md)). |
| `FATALITY_MOD_MENU=1` | The F2 mod menu for single player (off by default; see [Christmas update](#christmas-update-mod-menu)). |
| `FATALITY_FPS_LINE=0` | Hides the FPS line in the top-left corner. |
| `FATALITY_CAPTION_STATS=1` | Shows the statistics in the title bar. |
| `FATALITY_DUALSENSE=1` / `0` | Reads Sony pads in addition to XInput / not at all. |
| `FATALITY_PRESENT_PACE=0` | Turns off even frame pacing. |
| `FATALITY_HOME=<folder>` | Another folder than `%LOCALAPPDATA%\Fatality`. |

`FATALITY_...` options are environment variables, for example in PowerShell:

```powershell
$env:FATALITY_FREEROAM = "1"
target\release\fatality.exe play "D:\Games\GTA6\game_scarlett_master.exe" --series-s
```

`fatality.exe play --help` lists every option. Every VIctory-Neo setting `VICTORY_X` can also
be written `FATALITY_X` (which wins). DLSS, frame generation, `--set`, keyboard and mouse are
described in [docs/README-neo.md](docs/README-neo.md), with `fatality.exe` in place of
`victory.exe`.

### In game

| Key | Effect |
|---|---|
| **F1** | Settings menu (graphics, DLSS, FPS limit, shader preloading...). |
| **F2** | Mod menu, with `FATALITY_MOD_MENU=1` (single player). |
| **F3** | Statistics panel. |
| **G** | Opens the trunk of the nearest vehicle (free roam). |

Xbox controllers work directly. The DualSense, DualSense Edge and DualShock 4 are read by
Fatality itself (USB or Bluetooth), without DS4Windows.

## Credits

Fatality is a fork of **[VIctory-Neo](https://github.com/KyleS98/VIctory-Neo)** (KyleS98), itself
built on **[VIctory](https://github.com/Marvisak/VIctory)** (Marvisak) and its forks. Almost all
of the code is theirs: the Xbox program loader, the console API runtime, the Direct3D 12
renderer, the shader recompiler, input and audio. Every project and author is listed in
[CREDITS.md](CREDITS.md).

## Legal

Fatality is an independent open-source compatibility layer. It contains no game and runs only with
files from a copy you lawfully acquired; it does not help anyone obtain or share games.

| Document | What it covers |
|---|---|
| [LEGAL.md](LEGAL.md) | What Fatality is and is not, the law it relies on (EU Directive 2009/24/EC, French CPI L122-6-1), and what remains your responsibility |
| [DISCLAIMER.md](DISCLAIMER.md) | Not an official product, trademarks, no warranty |
| [COPYRIGHT_POLICY.md](COPYRIGHT_POLICY.md) | The project's rule, and how a rightholder can file a complaint |
| [docs/asset-policy.md](docs/asset-policy.md) | What may and may not enter the repository |

## License

GPL-3.0-or-later, like VIctory and VIctory-Neo: see [LICENSE](LICENSE). The only file not
covered is named in [docs/asset-policy.md](docs/asset-policy.md).

Much of this code, at every link of the chain, was written with the help of AI.
