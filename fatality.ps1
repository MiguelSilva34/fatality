# Fatality: runs GTA VI (Xbox Series version) on PC with the settings
# measured as the best.
#
#   powershell -ExecutionPolicy Bypass -File fatality.ps1 -Game "D:\GTA6"
#
# -Game     the game folder (the one with game_scarlett_master.exe)
# -Data     saves and settings (default: .\run\data)
# -Cache    shader and pipeline cache (default: .\run\cache)
# -Slow     without the speed settings
# -NoAutoA  do not press A by itself on the profile screen
# -FastMenus menus and loading screens up to 250 FPS instead of the 30 the
#           game asks for (the world runs below 30 FPS anyway)
# -Water    the water simulation's height maps copied back to the game, in
#           their XOR tiling (klbf-lab, vx-layer): boats float, for Jason's
#           first mission. Not yet tried in that mission.
#
# First run: a few minutes of black screen while shaders are prepared;
# later runs reuse the cache. The log goes to .\run\fatality-<time>.log.
param(
    [Parameter(Mandatory = $true)][string]$Game,
    [string]$Data = "$PSScriptRoot\run\data",
    [string]$Cache = "$PSScriptRoot\run\cache",
    [switch]$Slow,
    [switch]$NoAutoA,
    [switch]$FastMenus,
    [switch]$Water
)

$exe = "$PSScriptRoot\target\diag\fatality.exe"
if (-not (Test-Path $exe)) {
    "Binary not found: $exe"
    "Build it first: cargo build --profile diag -p fatality --features diagnostics"
    exit 1
}
if (-not (Test-Path "$Game\game_scarlett_master.exe")) {
    "game_scarlett_master.exe not found in $Game"
    exit 1
}

Get-ChildItem Env: | Where-Object { $_.Name -like 'FATALITY_*' } |
    ForEach-Object { Remove-Item "Env:$($_.Name)" }

$run = "$PSScriptRoot\run"
foreach ($d in $run, $Data, $Cache) { New-Item -ItemType Directory -Force $d | Out-Null }
$env:FATALITY_GAME_DIR   = $Game
$env:FATALITY_DATA_DIR   = $Data
$env:FATALITY_CACHE_DIR  = $Cache
$env:FATALITY_TARGET_FPS = '60'

# End-of-pass values are written when the GPU has really reached that point,
# as on the console, not when the whole list has run: the pass that reads
# the depth pyramid waits for the right value. Without it the cell's walls
# and ceiling were missing in most runs; with it the room was whole in 3 runs
# out of 3, at the same frame rate.
$env:FATALITY_CUT_WRITES = '1'

if (-not $NoAutoA) {
    # Passes the "PROFILE SELECTOR / PLAYER" screen (A = Enter), even when
    # the window is not focused.
    $env:FATALITY_KEYS = '10:Enter,14:Enter,18:Enter,22:Enter,26:Enter,30:Enter,40:Enter,50:Enter,60:Enter'
}

if (-not $Slow) {
    # The CPU prepares the next frame while the GPU finishes the previous
    # one; game buffers live in video memory; results are copied back on
    # several cores. RTX 5080: 2.6 FPS without, 5.0-5.8 with.
    $env:FATALITY_RELAY = '2'
    $env:FATALITY_WIDE_BACK = '1'
    $env:FATALITY_CARD_BUFFERS_MIN_MB = '1'
    $env:FATALITY_CARD_BUFFERS_MB = '2048'
    # More command lists in flight before waiting, our hash passes joined,
    # adjacent copies joined, GPU results merged on several threads.
    # RTX 5080: 5.0-5.8 FPS before, 6.0-7.1 with these.
    $env:FATALITY_LATE_WAIT_LISTS = '512'
    $env:FATALITY_CARD_REHASH_RUNS = '1'
    $env:FATALITY_JOIN_COPIES = '1'
    $env:FATALITY_WIDE_MERGE = '1'
    # GPU results copied to PC memory right after their compare (no wait
    # on another fetch), and indirect draws clamped by windows of records
    # instead of one pass and two GPU waits per draw.
    # RTX 5080, same scene: 4.9 FPS without, 5.6 with the first, 7.0 with both.
    $env:FATALITY_FETCH_AHEAD = '1'
    $env:FATALITY_INDIRECT_WINDOW = '1'
    # Only the pieces of GPU memory the game is seen to write are copied
    # ahead (1.2 GB a frame instead of 5.5-6.1 GB); the GPU trace showed the
    # copies, not the shaders, keeping the card busy.
    # RTX 5080, same scene: 7.2-7.4 FPS without, 9.1 with it.
    $env:FATALITY_FETCH_AHEAD_SEEN = '1'
    # Of those, only the pieces written in the last 30 frames: 1.2 GB a
    # frame over the bus came down to 0.5 GB (5 MB of it differed); the card
    # about 80% busy before, 65-69% with it. Same frame rate (the title's
    # recording threads set it now), less for the card to do.
    $env:FATALITY_FETCH_AHEAD_FRAMES = '30'
    # Single indirect mesh draws launched by the card through an
    # amplification stage (Kelvaroq 0041): no clamp pass of ours and no full
    # wait before each of the ~3,400 a frame. RTX 5080, same scene: 8.8 FPS
    # without, 10.1 with it (up to 10.8); the picture checked in captures.
    $env:FATALITY_MESH_LAUNCH = '1'
    # The title's list calls written down on its threads and translated by
    # eight of ours (avatarmanz/VIctory-7900XTX): RTX 5080, same scene,
    # 10.4 FPS without, 11.1 with it (two runs); the picture checked.
    $env:FATALITY_THIN = '1'
}

# The ray-traced light does not run: the program that would put its stale
# buffers into the light probes (rainbow glitter) clears its output instead,
# and an ambient light stands in for the missing bounce light (no more black
# shadows; FATALITY_AMBIENT=off for the title's own). Reflections are kept
# (clearing CS_CombinedReflections too left clothes and skin flat and nearly
# black), held to at most the ambient light's level: unheld they showed
# black blotches on walls (runs capB-capD).
$env:FATALITY_ZERO_OUT = 'CS_ScreenProbes_Inject'
$env:FATALITY_AMBIENT_REFLECT = '1'

# Copies each page of shared memory again every 60 frames: the game writes
# some of it through other addresses, which left walls and ceilings missing
# for a whole run. Walls drawn in 3 runs of 3 with it; costs about 0.5 FPS.
$env:FATALITY_VIEW_SWEEP = '60'

if ($Water) {
    $env:FATALITY_XOR_TEXTURES = '1'
    $env:FATALITY_TEXTURE_BACK = '256x256f41,256x256f16,64x64f16,128x128f36'
}

if ($FastMenus) {
    # The game paces itself on a 33.3 ms frame clock (30 FPS); a 4 ms one
    # lets menus and loading screens reach 250 FPS (RTX 5080: 250 measured).
    $env:FATALITY_FRAME_INTERVAL_US = '4000'
}

$log = "$run\fatality-$(Get-Date -Format 'yyyyMMdd-HHmmss')"
"Log: $log.log"
Start-Process -Wait -NoNewWindow -WorkingDirectory $run -FilePath $exe `
    -ArgumentList 'run', "$Game\game_scarlett_master.exe", '--execute', '--console', 'series-x' `
    -RedirectStandardOutput "$log.out" -RedirectStandardError "$log.log"
"Done. Log: $log.log"
