# Builds Backspin 2 as it is in this checkout and starts it beside the installed one:
#
#   pwsh -File scripts/v2.ps1                 build what changed, then start the app
#   pwsh -File scripts/v2.ps1 -Recorder       its recorder too
#   pwsh -File scripts/v2.ps1 -NewLibrary     begin anew: the invented library and the first screen
#   pwsh -File scripts/v2.ps1 -NoStart        only build
#
# Everything lies in `dist\v2`: the programs, and every add-on of `addons\` as a package in
# `addons2\<id>`. It is built for the profile `parity` (bsp_model::profile), so its settings, clips, pipes
# and windows are its own: `%APPDATA%\Backspin-parity`, `%LOCALAPPDATA%\Backspin-parity` and
# `Videos\Backspin-parity`. The installed Backspin goes on as if this were not there, and only programs
# that run from `dist\v2` are ever stopped.
#
# Its recorder leaves the installed one's keys and pipes alone, but it records every game it sees. So
# it runs only when you ask for it, here or with "Start recorder" in the app: beside the installed
# recorder a game would be recorded twice, so quit that one before you play.
#
# The library is invented (tools/demo-library): videos a program draws, of evenings nobody played.
# The first start draws it, which takes some minutes; later ones leave it alone. Which add-ons are
# on is asked by the first screen of the app.

[CmdletBinding()]
param(
    [switch]$Recorder,
    [switch]$NewLibrary,
    [switch]$NoStart,
    # The resource guard of the maintainer's PC; without one the build runs by itself.
    [string]$Guard = ("$HOME/Tools/resource-guard/resource-guard" -replace '\\', '/')
)

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$dist = Join-Path $repo 'dist\v2'
$built = Join-Path $repo 'target\ship'
$env:BACKSPIN_PROFILE = 'parity'
# In the programs too: started by a double click they are still not the installed Backspin.
$env:BACKSPIN_BUILT_FOR = 'parity'
Set-Location $repo

# Each program: its crate, what Cargo calls it, what it ships as (bsp_model::exe). The one with
# the compiler of add-ons is built apart: in one build its compiler would land in the host too.
$programs = @(
    @{ Crate = 'bsp-app'; Built = 'backspin.exe'; Exe = 'Backspin.exe' }
    @{ Crate = 'bsp-recorder'; Built = 'backspin-recorder.exe'; Exe = 'Backspin Recorder.exe' }
    @{ Crate = 'bsp-host'; Built = 'backspin-host.exe'; Exe = 'Backspin Host.exe' }
    @{ Crate = 'bsp-addon-compile'; Built = 'backspin-addon-compile.exe'; Exe = 'Backspin Add-on Compiler.exe' }
)
# What only this script runs, and with which of the two it is built.
$plain = 'bsp-app', 'bsp-recorder', 'bsp-host', 'sample-clips', 'demo-library'
$compiling = 'bsp-addon-compile', 'backspin-tool'

function Step([string]$text) { Write-Host "`n$text" -ForegroundColor Cyan }

function Fail([string]$text) {
    Write-Host "`n$text" -ForegroundColor Red
    exit 1
}

# Runs a build, under the guard where there is one, and shows what matters of its output. Gives
# back whether it succeeded.
function Invoke-Build([string]$folder, [string[]]$command) {
    $sh = Join-Path $env:ProgramFiles 'Git\bin\sh.exe'
    if ((Test-Path $Guard) -and (Test-Path $sh)) {
        $log = Join-Path $repo 'tmp\v2-build.log'
        New-Item -ItemType Directory -Force (Split-Path $log) | Out-Null
        & $sh $Guard run --cwd ($folder -replace '\\', '/') --log ($log -replace '\\', '/') -- @command |
            Where-Object { $_ -match 'WAIT|PAUSE|KILL' } | ForEach-Object { Write-Host "  $_" }
        $code = $LASTEXITCODE
        # A package says in a few lines what it is; of a build only a failure is worth reading.
        $lines = Get-Content $log | Where-Object { $code -ne 0 -or $_ -match '^(\S.* \d+\.\d+\.\d+  \(|  (adds|may |gone) |The library )' }
        $lines | Select-Object -Last 200 | ForEach-Object { Write-Host $_ }
    } else {
        Push-Location $folder
        $exe, $rest = $command
        & $exe @rest | ForEach-Object { Write-Host $_ }
        $code = $LASTEXITCODE
        Pop-Location
    }
    return $code -eq 0
}

# Ends what runs from `dist\v2`, and nothing else. The app is asked first, so it saves.
function Stop-Prototype {
    $running = @(Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith("$dist\", [StringComparison]::OrdinalIgnoreCase) })
    foreach ($process in $running) { [void]$process.CloseMainWindow() }
    foreach ($process in $running) {
        if (-not $process.WaitForExit(10000)) {
            $process.Kill()
            $process.WaitForExit()
        }
    }
}

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { Fail 'Rust is missing: https://rustup.rs' }
if ((rustup target list --installed) -notcontains 'wasm32-wasip1') {
    Step 'Getting the part of Rust that add-ons are built with'
    rustup target add wasm32-wasip1
}

Step 'Building the programs'
foreach ($crates in $plain, $compiling) {
    $packages = $crates | ForEach-Object { '-p', $_ }
    if (-not (Invoke-Build $repo (@('cargo', 'build', '--profile', 'ship') + $packages))) {
        Fail 'The build failed; the reason stands above.'
    }
}

Stop-Prototype
New-Item -ItemType Directory -Force $dist | Out-Null
foreach ($program in $programs) {
    Copy-Item (Join-Path $built $program.Built) (Join-Path $dist $program.Exe) -Force
}

Step 'Building the add-ons'
$addons = Join-Path $repo 'addons'
$packed = Join-Path $dist 'addons2'
$pack = ("$built\cargo-backspin.exe", 'pack', '--all', '--to', $packed) -replace '\\', '/'
if (-not (Invoke-Build $addons $pack)) {
    # The others are there, and so is the last good package of the one that did not build.
    Write-Host '  An add-on was left as it was; the reason stands above.' -ForegroundColor Yellow
}
# An add-on that is gone from the checkout goes here too.
Get-ChildItem -Directory $packed | Where-Object { -not (Test-Path (Join-Path $addons $_.Name)) } | Remove-Item -Recurse -Force

Step 'The library'
if ($NewLibrary) {
    # The profile's own folders, spelled out: nothing here may ever name the installed one's.
    $own = (Join-Path ([Environment]::GetFolderPath('MyVideos')) 'Backspin-parity'),
           (Join-Path $env:LOCALAPPDATA 'Backspin-parity'),
           (Join-Path $env:APPDATA 'Backspin-parity')
    $own | Where-Object { Test-Path $_ } | Remove-Item -Recurse -Force
}
$library = ("$built\demo-library.exe", "$built\sample-clips.exe") -replace '\\', '/'
if (-not (Invoke-Build $repo $library)) { Fail 'The library was not made; the reason stands above.' }

if ($NoStart) {
    Step "Ready in $dist"
    exit 0
}
if ($Recorder) {
    Start-Process (Join-Path $dist 'Backspin Recorder.exe')
    $installed = @(Get-Process 'Backspin Recorder' -ErrorAction SilentlyContinue | Where-Object { $_.Path -and -not $_.Path.StartsWith("$dist\", [StringComparison]::OrdinalIgnoreCase) })
    if ($installed) { Write-Host '  The installed recorder runs too: quit one of them before you play, or a game is recorded twice.' -ForegroundColor Yellow }
}
Start-Process (Join-Path $dist 'Backspin.exe')
Step 'Backspin 2 is starting. Its first screen asks what it should do; -NewLibrary has it ask again.'
if (-not $Recorder) { Write-Host '  Its recorder does not run: -Recorder starts it, or "Start recorder" in the app.' }
Write-Host '  An add-on of your own: cd addons; .\backspin new my-addon'
