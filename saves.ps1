# Fatality: keep, load and reset the game's saves.
#
#   powershell -ExecutionPolicy Bypass -File saves.ps1 list
#   powershell -ExecutionPolicy Bypass -File saves.ps1 save  <name>
#   powershell -ExecutionPolicy Bypass -File saves.ps1 load  <name>
#   powershell -ExecutionPolicy Bypass -File saves.ps1 reset
#
# -Data      the same folder as fatality.ps1's -Data (default: .\run\data)
# -Library   where named saves are kept (default: .\run\saves-library)
#
# "save" copies the game's current saves under a name; "load" puts a named
# set back; "reset" removes the story saves so the game starts a new game
# (the profile and settings stay). "load" and "reset" first keep what they
# replace under "_before-<time>", so nothing is lost. Close the game first:
# it holds its saves open while it runs.
param(
    [Parameter(Mandatory = $true, Position = 0)][ValidateSet('list', 'save', 'load', 'reset')][string]$Command,
    [Parameter(Position = 1)][string]$Name,
    [string]$Data = "$PSScriptRoot\run\data",
    [string]$Library = "$PSScriptRoot\run\saves-library"
)
$ErrorActionPreference = 'Stop'

if (Get-Process fatality -ErrorAction SilentlyContinue) {
    "The game is running: close it first."
    exit 1
}

# The title's folder (its id, such as 7952987A) holds 'saves'.
function Get-TitleDir {
    if (-not (Test-Path $Data)) { return $null }
    Get-ChildItem $Data -Directory | Where-Object { Test-Path "$($_.FullName)\saves" } | Select-Object -First 1
}

# The label the game wrote in each story save's header, such as
# "(Auto) Prologue" (UTF-16 after the ASAV header).
function Get-Labels([string]$saves) {
    Get-ChildItem $saves -Recurse -File -Filter 0 -ErrorAction SilentlyContinue |
        Where-Object { $_.Directory.Parent.Name -like 'SARC*' } |
        ForEach-Object {
            $bytes = [IO.File]::ReadAllBytes($_.FullName)
            $label = ''
            if ($bytes.Length -gt 0x80 -and [Text.Encoding]::ASCII.GetString($bytes, 0, 4) -eq 'ASAV') {
                $label = [Text.Encoding]::Unicode.GetString($bytes, 0x28, 0x58).TrimEnd([char]0)
            }
            "$($_.Directory.Parent.Name.Split('~')[0]): $label ($($_.LastWriteTime.ToString('yyyy-MM-dd HH:mm')))"
        }
}

function Copy-Saves([string]$from, [string]$to) {
    if (Test-Path $to) { Remove-Item -Recurse -Force $to }
    New-Item -ItemType Directory -Force $to | Out-Null
    Copy-Item -Recurse "$from\*" $to
}

$title = Get-TitleDir
New-Item -ItemType Directory -Force $Library | Out-Null

switch ($Command) {
    'list' {
        if ($title) {
            "Current saves ($($title.Name)):"
            Get-Labels "$($title.FullName)\saves" | ForEach-Object { "  $_" }
        } else {
            "No saves yet in $Data."
        }
        ""
        "Kept saves ($Library):"
        Get-ChildItem $Library -Directory | Sort-Object Name | ForEach-Object {
            "  $($_.Name)"
            Get-Labels $_.FullName | ForEach-Object { "      $_" }
        }
    }
    'save' {
        if (-not $Name) { "Give a name: saves.ps1 save <name>"; exit 1 }
        if (-not $title) { "No saves to keep in $Data."; exit 1 }
        Copy-Saves "$($title.FullName)\saves" "$Library\$Name"
        "Kept as '$Name':"
        Get-Labels "$Library\$Name" | ForEach-Object { "  $_" }
    }
    'load' {
        if (-not $Name -or -not (Test-Path "$Library\$Name")) { "No kept saves named '$Name' (see: saves.ps1 list)."; exit 1 }
        if (-not $title) {
            # A first run creates the title's folder; until then the id is
            # the one this game uses.
            $title = New-Item -ItemType Directory -Force "$Data\7952987A"
        }
        $saves = "$($title.FullName)\saves"
        if (Test-Path $saves) { Copy-Saves $saves "$Library\_before-$(Get-Date -Format 'yyyyMMdd-HHmmss')" }
        Copy-Saves "$Library\$Name" $saves
        "Loaded '$Name':"
        Get-Labels $saves | ForEach-Object { "  $_" }
    }
    'reset' {
        if (-not $title) { "No saves in ${Data}: the game already starts a new game."; exit 0 }
        $saves = "$($title.FullName)\saves"
        Copy-Saves $saves "$Library\_before-$(Get-Date -Format 'yyyyMMdd-HHmmss')"
        $story = Get-ChildItem $saves -Recurse -Directory | Where-Object { $_.Name -like 'SARC*' }
        $story | ForEach-Object { Remove-Item -Recurse -Force $_.FullName }
        "Story saves removed ($($story.Count)); the profile and settings stay. The next run starts a new game."
    }
}
