<h1 align="center">Fatality</h1>

<p align="center"><b>Grand Theft Auto VI (Xbox Series version) running natively on Windows PC</b><br>
from your own copy of the game.</p>

<p align="center"><a href="https://discord.gg/projectfinality">Discord</a></p>

---

> **No game files are included.** Fatality runs the game's code on your PC from files you own. It is not affiliated with or endorsed by Rockstar Games or Take-Two Interactive.

## Gallery

<p align="center">
<img src="docs/media/04-guard-objective.jpg" width="49%"> <img src="docs/media/06-corridor-guard.jpg" width="49%">
<img src="docs/media/05-cell.jpg" width="49%"> <img src="docs/media/03-cutscene-subtitles.jpg" width="49%">
<img src="docs/media/01-intro-jungle.jpg" width="49%"> <img src="docs/media/02-intro-flamingos.jpg" width="49%">
</p>

Video: [`docs/media/gameplay.mp4`](docs/media/gameplay.mp4) (41 s, the prison cell and the help menu).

## Status

**The 3D world renders and the prologue is playable, but slowly: about 5 frames per second.** Measured on Windows 11, NVIDIA RTX 5080 16 GB, Xbox Series X profile.

| Stage | State |
|---|---|
| Boot, menus, profile screen | works at 30 FPS; the profile screen is passed automatically |
| Startup animation | smooth (fixed: it used to jump back and forth) |
| Loading screens, subtitles | work (fixed: letters used to be missing) |
| Opening cutscene | plays through, lit |
| First playable scene (prison) | renders: characters, textures, sky, sunlit exterior; pad and keyboard work |
| Cell walls and ceiling | drawn in 3 runs out of 3 with the launcher; some corridor pieces can still be missing |
| Shadowed areas | **black**: the game's ray-traced lighting is not emulated yet |
| Frame rate in the world | **9.1 FPS** with the launcher (2.6 without its settings) |
| Stability | no GPU loss in the test runs of this version |

### Measurements (RTX 5080, same scene, warm cache)

| Settings | FPS in the world | Frame time |
|---|---|---|
| none | 2.5–2.6 | 380–395 ms |
| relay only (`FATALITY_RELAY=2`) | 3.5–3.9 | 259–290 ms |
| launcher settings of the previous version (relay, game buffers in video memory, multi-core copy-back) | 5.0–5.8 | 173–202 ms |
| launcher of the previous version (+ joined passes, GPU results fetched ahead, indirect draws clamped in windows) | 6.6–7.5 | 133–151 ms |
| **Fatality launcher** (+ even frame pacing, only GPU-written pieces fetched ahead) | **9.1** | **107–109 ms median, 99th percentile 141–150 ms** |

A frame spends about 80 ms preparing (about 40 ms of it copying memory), about 45 ms waiting for the GPU and about 30 ms copying results back, on a separate thread. The GPU is about 88% busy: the next steps are fewer memory copies on the CPU side and less work on the GPU side.

## What Fatality fixes

- **Walls and ceilings that vanished.** The game writes end-of-pass values that other command queues wait for. They were only written once the whole command list had run, so the pass that reads the depth pyramid could start too early and cull the room for the rest of the run. They are now written at the right point: the room was whole in 3 runs out of 3 (about 1 in 4 before), at the same frame rate.
- **Startup animation jumping back.** The opening movie is decoded into three sets of textures in turn. Those textures were only re-read every 8th frame, so most frames showed an older movie frame. A texture that has just changed is now re-read every frame for 2 seconds.
- **Subtitles with missing letters.** Same cause (the font is a texture written the same way), same fix.
- **Profile screen blocking the start.** The launcher presses A by itself during the first minute, even when the window is not focused.
- **Speed settings** measured and enabled by default in the launcher.
- **Faster GPU result fetch.** The pieces of game buffers the GPU may have changed are copied to PC memory in the same submission as their compare, so the copy-back thread no longer waits about 80 ms per frame for a separate fetch.
- **Regular stutter removed.** One frame in 60 took about 300 ms instead of 140: the memory sweep (`FATALITY_VIEW_SWEEP`) put all its pages on the same frame after its first pass. Each page now has its own turn in the cycle; the same amount is copied, spread over every frame. Same scene, 3 x 60 s: 99th-percentile frame time 330-340 ms -> 170-188 ms, 1% low 2.7-2.9 -> 5.1-5.7 FPS, average 7.0 -> 7.3 FPS.
- **GPU copies cut by 5x.** An Nsight GPU trace of the cell showed the card's shader units 4% busy and its copy engine 41% busy: every compared 64 KB piece of GPU-written memory was copied back to PC memory after every submission, 5.5–6.1 GB a frame. Only the pieces the GPU has been seen to write are copied now (1.2 GB); a batch where an unseen piece changed is fetched the old way. 7.3 -> 9.1 FPS.
- **Menus at 250 FPS** with `-FastMenus`: the game asks for a 30 FPS frame clock; the launcher can give it a 4 ms one.
- **Walls missing at random:** the list of texture memory remapped while a world loads overflowed and was dropped; it is 32 times larger now, and folded instead of dropped beyond that (the same cause was found in PastiiJay/klbf-lab).
- **16-bit interpolated inputs** (`v_interp_p2_f16`) now honour the destination half, the output modifier and the clamp (as described in upstream VIctory #1696).
- **Indirect draws in windows.** The game draws thousands of meshes per frame, one indirect record each. Each record was checked by its own GPU pass between two full GPU waits; records are now checked 16 to 64 at a time. The GPU time per frame dropped from about 80 to about 45 ms (checked over 1.2 million draws: identical records once the game is running).
- The window title reads "Grand Theft Auto VI (xx FPS)".

## Known issues

- Areas the sun does not reach are black (ray-traced indirect light and shadows are not emulated).
- About 9 FPS: enough to test, not to play.
- In some runs, blocks of other textures (a poster, blue tiles) show along the bottom of the picture for the whole run; seen with and without the speed settings.
- Some scenery pieces (corridor walls, roof) can still be missing in some runs.
- Occasional defects: dark bars or rectangles on some frames, characters see-through when the camera brushes them.
- Some scenery textures arrive late (texture queue under investigation).
- About 24 GB of memory in use in the world.

## Install

You need:

- Windows 11 (64-bit) and a recent Direct3D 12 GPU (tested on an NVIDIA RTX 5080);
- 32 GB of RAM;
- your copy of Grand Theft Auto VI for Xbox Series (the folder that contains `game_scarlett_master.exe`);
- [Rust](https://rustup.rs) (the version is pinned by `rust-toolchain.toml`) and the Visual Studio C++ build tools.

Build:

```powershell
cargo build --profile diag -p fatality --features diagnostics
```

## Run

```powershell
powershell -ExecutionPolicy Bypass -File fatality.ps1 -Game "D:\path\to\the\game"
```

- First run: a few minutes of black screen while shaders are prepared; later runs reuse the cache (`run\cache`).
- `-Slow` runs without the speed settings; `-NoAutoA` does not pass the profile screen by itself.
- Each run's log goes to `run\fatality-<date>.log`.

### Controls

A connected Xbox controller is used directly. On the keyboard, when no controller is connected:

| Key | Controller |
|---|---|
| Enter / Backspace | A / B |
| X / Y | X / Y |
| Esc / Tab | Menu / View |
| Arrow keys | D-pad |
| W A S D | left stick |
| I J K L | right stick |
| Q / E | LB / RB |
| Z / C | LT / RT |
| F / H | left / right stick click |

## License

GPL-3.0-or-later. See `LICENSE` and `NOTICE`.
