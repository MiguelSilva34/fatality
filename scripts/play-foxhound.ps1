# Starts your own copy of the title on foxhound with the settings tested on an RTX 4070 SUPER (Series X profile,
# 2560x1440 output, DLSS Quality when NVIDIA Streamline is set up).
#
#   .\scripts\play-foxhound.ps1 -Exe 'D:\MyDump\game_scarlett_master.exe'
#   .\scripts\play-foxhound.ps1 -Exe ... -Dlss off            the title's own upscaling, no DLSS
#   .\scripts\play-foxhound.ps1 -Exe ... -Dlss balanced -FrameGen
#   .\scripts\play-foxhound.ps1 -Exe ... -SeriesS             Series S profile (1280x720 inside, faster, softer)
#   .\scripts\play-foxhound.ps1 -Exe ... -Build diag          diagnostics build (slower; captures, timelines)
#   .\scripts\play-foxhound.ps1 -Exe ... -More @{VICTORY_AMBIENT_SPECULAR='0'}   add or override switches
#
# The game starts through `fatality play` (Fatality, December 2026), so that the PC gets the automatic settings
# `play` gives it: a card under 9 GB its own, and a PC of 16 GB the low memory profile (Series S unless -SeriesX,
# frame generation off unless asked for, 2 pipeline workers, textures at 2048, ...; 24 and 32 GB the middle one).
# The start's "memory profile" line says what it chose and why. The settings below go in as this launcher's own
# defaults (`play --base`), under those automatic ones; -More goes over everything (`play --set`), and the
# FATALITY_X variables over that. FATALITY_RAM_PROFILE=off: no memory profile.
#
# In the game, F1 opens a settings menu (arrow keys pick and change, Enter does it). What it saves goes to
# victory-settings.txt in the repository's folder and is applied at every start, over the options above;
# delete that file to go back to them.
#
# Build first (README). Run from a normal window, not as administrator. Each run writes a log to
# %LOCALAPPDATA%\Fatality\logs (fatality play's), and this window's lines to %LOCALAPPDATA%\victory\logs.
# Every VICTORY_... switch is described in a comment where the code reads it.
param(
    [Parameter(Mandatory)][string]$Exe,
    [ValidateSet('diag', 'release')][string]$Build = 'release',
    [switch]$SeriesS,
    # The Series X profile also on a PC of 16 GB, which otherwise starts on Series S.
    [switch]$SeriesX,
    # 1440: output and scene 2560x1440 (Series X, the image is patched); 1080to1440: scene 1920x1080 upscaled by
    # the title; 4k: the stock Series X output (3840x2160).
    [ValidateSet('1440', '1080to1440', '4k')][string]$Res = '1440',
    # DLSS Super Resolution in place of the title's upscaling; needs NVIDIA Streamline (README).
    [ValidateSet('off', 'dlaa', 'quality', 'balanced', 'performance')][string]$Dlss = 'quality',
    # DLSS Frame Generation (RTX 40 or later, hardware-accelerated GPU scheduling on); needs DLSS.
    [switch]$FrameGen,
    # Frames shown for each one rendered with -FrameGen: 2 to 6 (more than 2 needs an RTX 50; the layer asks the
    # driver how many this card does and gives no more).
    [ValidateRange(2, 6)][int]$FrameGenX = 2,
    # Frame generation is made ready at every start with Streamline, on or off, so that the F1 menu switches it
    # and changes its amount while playing. Only with -FrameGenReady now: ready but off, Streamline's swap chain
    # held this PC's frames at 14 a second (20 without), so frame generation off is off unless asked.
    [switch]$FrameGenReady,
    # (The default now; still taken.)
    [switch]$NoFrameGenReady,
    # Which frame generation: auto (DLSS Frame Generation where it runs, else AMD's FSR 3), dlss, or fsr (FSR 3
    # even on an RTX 40/50; 2X only). FSR 3 needs AMD's FidelityFX DLLs (VICTORY_FIDELITYFX_DIR, else
    # amd-sdk\FidelityFX\bin here, where Get-AMD-FSR.cmd puts them) and, on Series X, DLSS for the upscaling (the title's own takes Series S sizes).
    [ValidateSet('auto', 'dlss', 'fsr')][string]$FgType = 'auto',
    # Frames begin every 1/Fps s whatever the title asks (it asks 1/30). 1000, the default: no cap, a frame
    # begins as soon as the last is done. 30: the title's own rate.
    [ValidateRange(1, 1000)][int]$Fps = 1000,
    # The title keeps its own step of 1/30 s a frame (VICTORY_FRAME_INTERVAL_MS=33.333), whatever -Fps.
    [switch]$FixedStep,
    # Every shader and the loading pipelines made first (`fatality play --preload`), then the game; the F1 menu's
    # PRELOAD SHADERS starts this again with it.
    [switch]$Preload,
    # This launcher's caller's own defaults (`play --base`), under the automatic settings: PLAY_FRAMEGEN's pool
    # sizes and extra pipeline workers.
    [hashtable]$Base = @{},
    [hashtable]$More = @{}
)
$repo = Split-Path $PSScriptRoot -Parent
# The F1 menu's "PRELOAD SHADERS" restarts this with -Preload (and VICTORY_PRELOAD=1, read here before the
# switches below are cleared).
$preload = $Preload -or $env:VICTORY_PRELOAD -eq '1'
# What the F1 menu saved stays in the repository's folder: `play` reads it (its choices over the options below,
# its switches over these settings) and the menu saves there.
$menuFile = Join-Path $repo 'victory-settings.txt'
$settings = [ordered]@{
    # Submission and copy machinery
    VICTORY_THIN = '1'; VICTORY_JOIN_PARTS = '8'; VICTORY_RELAY = '2'; VICTORY_RELAY_COPY = '1'; VICTORY_WIDE_BACK = '1'
    VICTORY_CARD_REHASH_RUNS = '1'; VICTORY_JOIN_COPIES = '1'; VICTORY_CARD_STEPS = '2'
    # Not VICTORY_CARD_AWAKE (a compute job kept running between submissions): slower in the game, 17.4 fps against
    # 19.0 on an RTX 4070 Ti SUPER, and it held a menu back (#771). -More @{VICTORY_CARD_AWAKE='1'} turns it on.
    VICTORY_CARD_BUFFERS_MIN_KB = '64'; VICTORY_INDIRECT_WINDOW = '1'; VICTORY_INDIRECT_BATCH = '2'
    VICTORY_UPLOAD_AHEAD = '1'; VICTORY_SHOW_AFTER = '1'; VICTORY_MAP_THREADS = '1'
    # Shader writes into big write-combined copies stay on the card (-5 ms a frame)
    VICTORY_WC_NO_BACK = '1'; VICTORY_WC_NO_BACK_MIN_KB = '1024'
    # The title's page-mapping copies kept without Windows views (no cutscene freezes at scene cuts)
    VICTORY_SOFT_VIEWS = 'copies'
    # Textures: pool with no blocks made ahead, 32 ms a pass, no catch-up, levels not on demand (sharp)
    VICTORY_TEXTURE_POOL = '1'; VICTORY_RIPE_BLOCKS = '0'; VICTORY_TEXTURE_NO_WAIT = '1'; VICTORY_TEXTURE_CATCHUP = '0'
    VICTORY_TEXTURE_STAGE_MS = '32'; VICTORY_LEVELS_ON_DEMAND = '0'
    VICTORY_PRELUDE_UPLOADS = '1'; VICTORY_SHOW_NEW_LATER = '1'; VICTORY_POOL_SMALL = '0'; VICTORY_TABLED_REREAD = '1'
    VICTORY_QUEUE_HOST_TEXTURES = '0'
    # The card's memory under 92 % of the system's budget by its own count; pieces from the fullest texture block
    VICTORY_VRAM_CEILING = '92'; VICTORY_POOL_FULLEST = '1'
    # Descriptor heaps' records
    VICTORY_HEAP_SYNC_FIRST = '1'; VICTORY_SYNC_IN_PLACE = '1'; VICTORY_SPANS_QUICK = '1'; VICTORY_SYNC_FINE = '1'
    VICTORY_HEAP_SYNC_AT_SUBMIT = '1'
    # Light without the title's ray tracing: an estimate of indirect light and of reflections
    VICTORY_AMBIENT = '0.8'; VICTORY_AMBIENT_AIR = '1.5'; VICTORY_AMBIENT_SPECULAR = '1'
    # Pixel programs keep the console's early depth test
    VICTORY_EARLY_DEPTH = '1'
    # 默认跳过人脸重定位和热浪；人脸重定位的新 Wave32 路径由 PLAY_FACES_FIX 启用。
    # Left out: the face-relocation compute and the heat-haze pass
    VICTORY_LEAVE_OUT = '02384a60fda6f2d0,731a39171b568298'
    # Pipelines the title makes are written down, so `victory warm` can make them ahead
    VICTORY_PIPELINE_BOOK = '1'
    # Pipelines the library cannot hold are made again every start: 12 makers at normal priority and no slow limit
    # finish them before the world (38-46 s, not 170 s). Intro cutscene 18.5 -> 26-27 FPS, no half-second stalls.
    # A draw waits at most 30 ms a frame for its pipeline (FATALITY_PIPELINE_WAIT_MS, 500 before); the passes a
    # face needs wait longer: the blend-shape map is made at its dispatch and the decoration bakes wait as passes
    # over the screen do (FATALITY_BAKE_WAIT=0: as other draws). On a PC of 32 GB or less the memory
    # profile gives 4 or 2 makers instead: 12 at once took a 32 GB PC with a page file under 10 GB to the end of
    # its commit during the world's load (docs/windows-memory.md).
    VICTORY_PIPELINE_LOWEST = '0'; VICTORY_PIPELINE_WORKERS = '12'; VICTORY_PIPELINE_SLOW = '0'
    # Memory stack (skornuta): unused texture slots given back, old allocators taken anew, small buffers packed
    VICTORY_SLOT_EVICT = '1'
    VICTORY_ALLOCATOR_TRIM = '1'
    VICTORY_BUDGET_PACK = '1'
}
foreach ($k in $Base.Keys) { $settings[$k] = $Base[$k] }
$set = [ordered]@{}
# Frame generation 3x and more takes more of the card: the textures are left three quarters of its budget.
if ($FrameGen -and $FrameGenX -gt 2) { $set.VICTORY_TEXTURE_ROOM_PERCENT = '74' }
if ($FixedStep) { $set.VICTORY_FRAME_INTERVAL_MS = '33.333' }
foreach ($k in $More.Keys) { $set[$k] = $More[$k] }

# NVIDIA's files: where VICTORY_STREAMLINE_DIR says, else where Get-NVIDIA-DLSS.cmd puts them (absolute: the title
# is started from the repository's folder). AMD's likewise, where Get-AMD-FSR.cmd puts them.
$sl = if ($env:VICTORY_STREAMLINE_DIR) { $env:VICTORY_STREAMLINE_DIR } else { Join-Path $repo 'nvidia-sdk\Streamline\bin\x64' }
if ($Dlss -ne 'off' -and -not (Test-Path (Join-Path $sl 'sl.interposer.dll'))) {
    Write-Host "No NVIDIA files in ${sl}: Get-NVIDIA-DLSS.cmd in the repository folder fetches them from NVIDIA once"
    Write-Host '(about 70 MB); VICTORY_STREAMLINE_DIR names another folder. Without them: no DLSS, no frame generation.'
}
$fx = if ($env:VICTORY_FIDELITYFX_DIR) { $env:VICTORY_FIDELITYFX_DIR } else { Join-Path $repo 'amd-sdk\FidelityFX\bin' }

$playArgs = @('play', $null)   # the title, once it is resolved below
if ($SeriesS) { $playArgs += '--series-s' } elseif ($SeriesX) { $playArgs += '--series-x' }
$playArgs += @('--res', $Res, '--dlss', $Dlss, '--fg-type', $FgType, '--fps', [string]$Fps)
if ($FrameGen) { $playArgs += @('--framegen', [string]$FrameGenX) }
elseif ($FrameGenReady -and -not $NoFrameGenReady) { $playArgs += '--framegen-ready' }
if ($preload) { $playArgs += '--preload' }
foreach ($k in $settings.Keys) { $playArgs += @('--base', "$k=$($settings[$k])") }
foreach ($k in $set.Keys) { $playArgs += @('--set', "$k=$($set[$k])") }

$victory = Join-Path $repo "target\$Build\fatality.exe"
if (-not (Test-Path $victory)) {
    # Not built yet: built here, once.
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { Write-Host "No $victory, and no cargo to build it with: install Rust (README), then start this again."; exit 1 }
    Write-Host 'Building the layer (a few minutes the first time) ...'
    Push-Location $repo
    try {
        if ($Build -eq 'diag') { cargo build --locked --profile diag -p victory --features diagnostics }
        else { cargo build --release --locked -p victory }
    } finally { Pop-Location }
    if (-not (Test-Path $victory)) { Write-Host "The build did not make $victory."; exit 1 }
}
if (-not (Test-Path -LiteralPath $Exe)) { Write-Host "No $Exe."; exit 1 }
# Absolute before the folder changes below: the title is started from the repository's folder, where a
# relative path would not be found (the check above looks from the folder the launcher was started in).
$Exe = (Resolve-Path -LiteralPath $Exe).ProviderPath
$playArgs[1] = $Exe
# Switches left over in this window are cleared (play clears them too); path settings stay (victory.toml gives
# them otherwise).
$paths = 'VICTORY_CONFIG', 'VICTORY_GAME_DIR', 'VICTORY_CACHE_DIR', 'VICTORY_DATA_DIR', 'VICTORY_STREAMLINE_DIR', 'VICTORY_FIDELITYFX_DIR'
Get-ChildItem Env:VICTORY_* -ErrorAction SilentlyContinue | Where-Object { $_.Name -notin $paths } | ForEach-Object { Remove-Item "Env:$($_.Name)" }
$env:VICTORY_MENU_FILE = $menuFile
if (Test-Path (Join-Path $sl 'sl.interposer.dll')) { $env:VICTORY_STREAMLINE_DIR = (Resolve-Path -LiteralPath $sl).ProviderPath }
if (Test-Path -LiteralPath $fx) { $env:VICTORY_FIDELITYFX_DIR = (Resolve-Path -LiteralPath $fx).ProviderPath }

$logs = Join-Path $env:LOCALAPPDATA 'victory\logs'; New-Item -ItemType Directory -Force $logs | Out-Null
$log = Join-Path $logs ('victory-nvidia-{0:yyyyMMdd-HHmmss}.log' -f (Get-Date))
$writer = [IO.StreamWriter]::new($log, $false, [Text.UTF8Encoding]::new($false)); $writer.AutoFlush = $true
$writer.WriteLine("# build=$Build preload=$($preload): fatality " + ($playArgs -join ' '))
Write-Host "This window's log: $log"
Push-Location $repo   # victory.toml is read from here
try { & $victory @playArgs 2>&1 | ForEach-Object { $line = "$_"; $writer.WriteLine($line); $line } }
finally { Pop-Location; $writer.Dispose() }
# What `fatality play` returned: a title that failed is a failed start for whoever called this script.
exit $LASTEXITCODE
