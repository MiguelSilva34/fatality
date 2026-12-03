# Windows memory troubleshooting

If the menu works and the game closes during the first scene load, check
Windows' **Committed** counter in Task Manager under **Performance > Memory**.
It shows current system commit and the limit. Free physical RAM can remain
while committed memory is near its limit. A Windows page file raises that
limit. See [Microsoft's page file guidance](https://learn.microsoft.com/en-us/troubleshoot/windows-client/performance/how-to-determine-the-appropriate-page-file-size-for-64-bit-versions-of-windows).

## Check the failure

In Event Viewer, check **Windows Logs > System** for **Resource-Exhaustion-Detector,
event 2004** near the exit. In the VIctory log, look for `memory allocation of`
or `left to commit`. An application error with `0xc0000409` needs context:
the allocation failure and the system event can identify a Rust out-of-memory
abort. For GPU pressure, check **Dedicated GPU memory** and **Shared GPU memory**
under **Performance > GPU**, and compare them with the application's log.

If commit is near the limit and paging is disabled, open `sysdm.cpl` and go to
**Advanced > Performance Settings > Advanced > Virtual memory > Change**.
Enable **Automatically manage paging file size for all drives**, restart Windows,
and check that the file is active:

```powershell
Get-CimInstance Win32_PageFileUsage | Select-Object Name, AllocatedBaseSize
```

Repeat the same load after restarting. Keep the first and second run's commit
and GPU memory readings so the effect can be checked.

## A starting profile for 8 GB GPUs

Start with the Series S profile and frame generation disabled to keep the
initial test small. The following command uses the title's upscaler and a
30 FPS cap. Check the startup log's `console` and `switches` line, since saved
F1 preferences can override launcher options.

```powershell
.\target\release\victory.exe play 'D:\Games\MyDump\game_scarlett_master.exe' --series-s --dlss off --no-framegen-ready --fps 30
```

What this fork does on 8 GB cards past their budget, and the switches to try
on one, are in [8gb-cards.md](8gb-cards.md).

On a card with 4 GB or less, also set `VICTORY_CARD_ROOM_FOR_TARGETS_MB=768`:
the 3,072 MiB default is never released on Series S, where the targets stay
under 1.5 GiB (see *On a 4 GB card* below).

## Reproduction on 32 GB RAM and an 8 GB RTX 3060 Ti

On Windows 11 with NVIDIA driver 617.14, the Series S configuration above
reached the menu, then exited while loading the first scene. Windows logged
event 2004 before the exit. The system commit limit was 32,686 MiB, with no
active page file. A retry with two pipeline workers reached 32,647 MiB of
system commit while 7,620 MiB of physical RAM was still available. Its next
reported failure was a 2,228,240-byte allocation. Turning off `VICTORY_THIN`
and setting `VICTORY_JOIN_PARTS=1` also reached the commit limit and exited.
The last in-process report before the original exit showed approximately
1,380 MiB of local GPU memory used against a 7,256 MiB budget.

After enabling automatic paging and restarting, Windows reported an active
2,048 MiB page file and a system commit limit of 34,734 MiB. With two pipeline
workers, the same build loaded past the previous crash point and reached the
opening cutscene with audio and subtitles. The highest sampled commit was
30,716 MiB, leaving 4,018 MiB available. The restart also reduced background
commit, so the run measures the combined effect of the restart and paging.

The 3D picture remained black during the observed cutscene. The log reported
over 1,200 pipelines pending and a texture queue blocked by its VRAM budget.
In one sample, 1,815 MiB was reserved for future render targets, while the
driver reported about 4,844 MiB used out of a 4,923 MiB local budget. The run
ended when the window was closed. This result verifies progress past the
allocation failure. Rendering in the cutscene still needs testing.

### Follow-up on the invisible scene

The same checkpoint, with two pipeline workers and frame generation off,
gave these results during the opening cutscene:

| Configuration | Observed result |
| --- | --- |
| Original Series S path after warming 1,561 recorded pipelines | Black picture with subtitles |
| DLSS Balanced, with its own cache | Black picture with subtitles despite successful DLSS dispatches |
| Internal upscaler from #68, default 3,072 MiB target reserve | Black picture with subtitles |
| Internal upscaler, 1,536 MiB target reserve | Black picture even after the unused target reserve went to zero |
| Internal upscaler, 1,536 MiB target reserve, `VICTORY_THIN=0`, `VICTORY_JOIN_PARTS=1` | 3D street scene visible, with dark areas and the texture queue still waiting for room |
| DLSS Balanced, 1,536 MiB target reserve, `VICTORY_THIN=0`, `VICTORY_JOIN_PARTS=1` | Black picture returned. DLSS dispatches continued to succeed |

The internal-upscaler runs with the smaller reserve used the same build and
save, with a cache that warmed between runs. Synchronous recording is a
candidate for reproducing visible output; the test does not isolate it from
that cache history. The Windows commit peak in the visible run was about
32 GiB. The texture queue still reported pressure and later gameplay remains
unverified.

## A 16 GB card past its budget (RTX 5080, 2026-11-28)

On an RTX 5080 (16 GB, the system's budget for the process 15,050-15,110 MB), i9-14900KF, Series S with
DLSS Quality, a 40-minute play of the first boat mission ran at 12-14 frames a second where the same
scene runs at 38-42 in a fresh start. Its log shows why:

- **The card's memory in use went past the budget and stayed there**: 15,050 MB of 15,058 at minute 6,
  15,740-16,200 MB of 15,070-15,110 from minute 12 on. The texture queue (`resource::room`) and the
  letting go of idle textures (`vram_keep_below`) weigh what is in use *less the free bytes of the texture
  blocks*, as if those were the card's to give; they lay scattered over the blocks (1.1-3.6 GB of them),
  so every line of the log said "room" and idle textures were kept for ten minutes.
- **Card copies of title buffers were turned down**: they are made only while the card is under 97 % of
  its budget by the system's own count (`shadow::card_room_for`), and a buffer turned down stays in the
  PC's memory for the rest of the play. 1,408 of them (196 MB) by minute 10, 5,248 (655 MB) by minute 40.
- On the boat, the submitting thread waited 40-70 ms a frame for the card, about one settle a frame for
  "a fill of upload memory" that reads title memory under shaders' writes, and the card was 93-100 %
  busy for 52-60 ms a frame (on a fresh start: 0.1-0.4 settles, the card about 26 ms).

What `fix-fps` does (`victory play` sets both):

- `VICTORY_VRAM_CEILING=92`: by the system's own count, at 92 % of the budget a slot whose texture needs a
  new host copy waits unless a free piece of a block takes it, no empty block is kept, and once a second
  the blocks that idle textures alone hold are emptied, the emptiest first, down to 3 % under it. Under it
  nothing changes. Below 97 % the card copies of title buffers keep their room.
- `VICTORY_POOL_FULLEST=1`: a texture's piece comes from the fullest block that takes it, so the emptiest
  blocks can empty (after 20 minutes on the boat the first-fit pool held 130 blocks, 8,320 MB, for 3,886 MB
  of textures, 39 blocks under a quarter full).

Measured on the same PC, boat save, no pad, per-frame times (`VICTORY_FRAME_TIMES_FILE`), the last five
minutes on the boat; a card short of memory made with `VICTORY_VRAM_BALLAST_MB` (a buffer the system must
keep on the card, as other programs' memory does on a player's PC):

| Run | Switches | Boat, fps (1 % low) | Card in use / budget | Buffers turned down |
|---|---|---|---|---|
| L1, 21 min | as Neo 81239fb | 37.8 (18.1) | 12,878 / 14,944 MB | 0 |
| N0a | as Neo | 40.3 (25.5) | 12,815 / 14,827 MB | 0 |
| B0a, 2.5 GB ballast | as Neo | 40.7 (26.4) | 14,925 / 15,083 MB | 76 |
| B1a, 2.5 GB ballast | ceiling 92 (first form), fullest | 40.1 (26.4) | 13,914 / 15,083 MB | 0 |
| D0a, 1.2 GB more at 420 s | as Neo | 37.5 (22.6), 40.4 before | 15,600 / 15,065 MB, for good | 0 |

The picture is the same at the same moments (screenshots compared). In ordinary conditions the card stays
under 92 % and the ceiling does nothing. A play that loads a mission on a card already past its budget
(the user's case) turns down every new title buffer; reproducing that and the gain the ceiling brings there
needs runs that were still waiting when this was written.

## On a 4 GB card

Measured on a laptop RTX 3050 (4 GB of local memory), 24 GB of RAM, Windows 11,
NVIDIA driver 621.24, the panel on the discrete GPU, with the released build:
Series S, DLSS Performance, frame generation off, ray tracing off, and no
setting changed but the two below.

The targets hold 1,170 to 1,418 MB here, and the release test is
`targets >= most / 2`. At the 3,072 MiB default half is 1,536 MiB, so the test
never passes and the reserve stays at 1,654 to 1,902 MB of a 2,624 MB texture
budget. With `VICTORY_CARD_ROOM_FOR_TARGETS_MB=768` and
`VICTORY_CARD_ROOM_FOR_TARGETS_SETTLE_MS=8000` it reads 0 MB once the targets
settle, and the line moves to the textures.

That does not empty the queue on this card. About 19,500 slots waited either
way, "in use" ran about 500 MB above the DXGI budget (3,516 MB against
3,015 MB, 143 MB free), and the frame took 272 ms on the GPU at 5,060 draws,
about 2.3 frames a second. Late in the run, sunlit surfaces washed out to
white, as in the 8 GB session on
[report #609](https://github.com/trustno1-coder/VIctory-NVIDIA/issues/609).
The two runs saw different scenes, so their pictures are not an A/B of the
reserve; the room lines are.

A black cutscene has two causes worth telling apart. While 935 host pipelines
were still being made, the log reported 400 to 1,685 draws a frame dropped for
want of one, and the picture was black with subtitles; at 0 pending, about five
minutes later, the geometry drew. That resolves itself. A texture queue with no
room draws the geometry untextured, and needs the reserve released.

## Related work

- fxceless reports a similar allocation abort during a scene transition with
  32 GB RAM and a 16 GB GPU. An open proposal throttles pipeline workers and
  pauses speculative prewarming as commit headroom falls.
  [Report #771](https://github.com/fxceless/victory-fork/issues/771),
  [proposal #777](https://github.com/fxceless/victory-fork/pull/777)
- A VIctory-NVIDIA report on a 16 GB RAM machine found pressure on shared GPU
  memory. The author used CPU-mapped VRAM for some buffers. The launcher work
  was later made opt-in and predates the current foxhound base.
  [Report #6](https://github.com/trustno1-coder/VIctory-NVIDIA/pull/6),
  [follow-up #8](https://github.com/trustno1-coder/VIctory-NVIDIA/pull/8)
- DexNom reports a repeatable game breakpoint after reaching the world on a
  different 8 GB GPU. Matching the failure signature helps separate that
  issue from Windows commit exhaustion.
  [Report #104](https://github.com/DexNom/VIctory/pull/104)
- Two open proposals on VIctory-NVIDIA address the Series S upscaler and the
  VRAM kept for future render targets. Both can be evaluated separately from
  Windows paging.
  [Upscaler #68](https://github.com/trustno1-coder/VIctory-NVIDIA/pull/68),
  [render target reserve #76](https://github.com/trustno1-coder/VIctory-NVIDIA/pull/76)
- Another tester saw missing character geometry that returned with `THIN`
  and `JOIN_PARTS` disabled on a different GPU.
  [Recording mode #66](https://github.com/trustno1-coder/VIctory-NVIDIA/pull/66)
