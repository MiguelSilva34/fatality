@echo off
setlocal EnableExtensions DisableDelayedExpansion
if not "%~1"=="" if /i not "%~1"=="pareto-residency" (
  echo Usage: Play-Fatality.cmd pareto-residency 1>&2
  exit /b 2
)
rem Fatality: FATALITY_GAME_DIR names the game folder too (and wins).
if defined FATALITY_GAME_DIR set "VICTORY_GAME_DIR=%FATALITY_GAME_DIR%"
if not defined VICTORY_GAME_DIR set "VICTORY_GAME_DIR=%~dp0..\GTA6.Xbox.v1.0.2.1"
if not exist "%VICTORY_GAME_DIR%\game_scarlett_master.exe" (
  echo Set FATALITY_GAME_DIR to your own dump folder containing game_scarlett_master.exe. 1>&2
  exit /b 2
)
rem fatality.exe first: the start goes through `fatality play`, which an older runner may not have.
set "runner=%~dp0fatality.exe"
if not exist "%runner%" set "runner=%~dp0target\release\fatality.exe"
if not exist "%runner%" set "runner=%~dp0victory-3d-rtx-pareto-residency.exe"
if not exist "%runner%" (
  echo Extract the Windows release or run cargo build --release --locked -p victory, which makes fatality.exe. 1>&2
  exit /b 2
)
if not defined VICTORY_AMBIENT_AIR set "VICTORY_AMBIENT_AIR=1.5"
if not defined VICTORY_CACHE_DIR set "VICTORY_CACHE_DIR=%LOCALAPPDATA%\Fatality\cache-pareto"
if not defined VICTORY_TEXTURE_NO_WAIT set "VICTORY_TEXTURE_NO_WAIT=1"
if not defined VICTORY_RELAY set "VICTORY_RELAY=2"
if not defined VICTORY_WIDE_BACK set "VICTORY_WIDE_BACK=1"
if not defined VICTORY_CARD_REHASH_RUNS set "VICTORY_CARD_REHASH_RUNS=1"
if not defined VICTORY_JOIN_COPIES set "VICTORY_JOIN_COPIES=1"
if not defined VICTORY_INDIRECT_WINDOW set "VICTORY_INDIRECT_WINDOW=1"
if not defined VICTORY_RELAY_COPY set "VICTORY_RELAY_COPY=1"
if not defined VICTORY_CARD_STEPS set "VICTORY_CARD_STEPS=2"
if not defined VICTORY_INDIRECT_BATCH set "VICTORY_INDIRECT_BATCH=2"
if not defined VICTORY_MAP_THREADS set "VICTORY_MAP_THREADS=1"
if not defined VICTORY_CARD_AWAKE set "VICTORY_CARD_AWAKE=1"
if not defined VICTORY_SHOW_AFTER set "VICTORY_SHOW_AFTER=1"
if not defined VICTORY_AMBIENT set "VICTORY_AMBIENT=0.8"
if not defined VICTORY_THIN set "VICTORY_THIN=1"
if not defined VICTORY_JOIN_PARTS set "VICTORY_JOIN_PARTS=8"
if not defined VICTORY_UPLOAD_AHEAD set "VICTORY_UPLOAD_AHEAD=1"
if not defined VICTORY_LEVELS_ON_DEMAND set "VICTORY_LEVELS_ON_DEMAND=1"
if not defined VICTORY_CARD_BUFFERS_MIN_KB set "VICTORY_CARD_BUFFERS_MIN_KB=64"
if not defined VICTORY_VRAM_CEILING set "VICTORY_VRAM_CEILING=92"
if not defined VICTORY_POOL_FULLEST set "VICTORY_POOL_FULLEST=1"
if not defined VICTORY_LOG if not defined RUST_LOG set "VICTORY_LOG=warn"
rem Through `fatality play`, so that this PC gets its automatic settings: the card's (under 9 GB) and the
rem memory profile (a 16 GB PC: 2 pipeline workers, textures at 2048 and so on; the start's
rem "memory profile" line says which). The switches above go in as this launcher's own defaults (--base),
rem under those, under the F1 menu's and under FATALITY_X; play clears this window's other VICTORY_ ones.
set "B=--base "VICTORY_AMBIENT_AIR=%VICTORY_AMBIENT_AIR%" --base "VICTORY_TEXTURE_NO_WAIT=%VICTORY_TEXTURE_NO_WAIT%""
set "B=%B% --base "VICTORY_RELAY=%VICTORY_RELAY%" --base "VICTORY_WIDE_BACK=%VICTORY_WIDE_BACK%""
set "B=%B% --base "VICTORY_CARD_REHASH_RUNS=%VICTORY_CARD_REHASH_RUNS%" --base "VICTORY_JOIN_COPIES=%VICTORY_JOIN_COPIES%""
set "B=%B% --base "VICTORY_INDIRECT_WINDOW=%VICTORY_INDIRECT_WINDOW%" --base "VICTORY_RELAY_COPY=%VICTORY_RELAY_COPY%""
set "B=%B% --base "VICTORY_CARD_STEPS=%VICTORY_CARD_STEPS%" --base "VICTORY_INDIRECT_BATCH=%VICTORY_INDIRECT_BATCH%""
set "B=%B% --base "VICTORY_MAP_THREADS=%VICTORY_MAP_THREADS%" --base "VICTORY_CARD_AWAKE=%VICTORY_CARD_AWAKE%""
set "B=%B% --base "VICTORY_SHOW_AFTER=%VICTORY_SHOW_AFTER%" --base "VICTORY_AMBIENT=%VICTORY_AMBIENT%""
set "B=%B% --base "VICTORY_THIN=%VICTORY_THIN%" --base "VICTORY_JOIN_PARTS=%VICTORY_JOIN_PARTS%""
set "B=%B% --base "VICTORY_UPLOAD_AHEAD=%VICTORY_UPLOAD_AHEAD%" --base "VICTORY_LEVELS_ON_DEMAND=%VICTORY_LEVELS_ON_DEMAND%""
set "B=%B% --base "VICTORY_CARD_BUFFERS_MIN_KB=%VICTORY_CARD_BUFFERS_MIN_KB%" --base "VICTORY_VRAM_CEILING=%VICTORY_VRAM_CEILING%""
set "B=%B% --base "VICTORY_POOL_FULLEST=%VICTORY_POOL_FULLEST%""
"%runner%" play "%VICTORY_GAME_DIR%\game_scarlett_master.exe" --series-s %B%
exit /b %errorlevel%
