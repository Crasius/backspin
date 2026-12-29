# Builds Backspin 2 as it is in this checkout and starts it beside the installed one:
#
#   pwsh -File scripts/v2.ps1                 build what changed, then start the app
#   pwsh -File scripts/v2.ps1 -Recorder       its recorder too (it records beside the installed one)
#   pwsh -File scripts/v2.ps1 -NewLibrary     throw the invented library away and draw it again
#   pwsh -File scripts/v2.ps1 -NoStart        only build
#
# Everything lies in `dist\v2`: the programs, and every add-on of `addons\` as a package in
# `addons2\<id>`. It runs under the profile `v2` (BACKSPIN_PROFILE), so its settings, clips, pipes
# and windows are its own: `%APPDATA%\Backspin-v2`, `%LOCALAPPDATA%\Backspin-v2` and
# `Videos\Backspin-v2`. The installed Backspin goes on as if this were not there, and only programs
# that run from `dist\v2` are ever stopped.
#
# The library is invented (tools/demo-library): videos a program draws and matches nobody played.
# The first start draws it, which takes a few minutes; later ones leave it alone.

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
$env:BACKSPIN_PROFILE = 'v2'
Set-Location $repo

# Each program: its crate, what Cargo calls it, what it ships as (bsp_model::exe).
$programs = @(
    @{ Crate = 'bsp-app'; Built = 'backspin.exe'; Exe = 'Backspin.exe' }
    @{ Crate = 'bsp-recorder'; Built = 'backspin-recorder.exe'; Exe = 'Backspin Recorder.exe' }
    @{ Crate = 'bsp-host'; Built = 'backspin-host.exe'; Exe = 'Backspin Host.exe' }
    @{ Crate = 'bsp-addon-compile'; Built = 'backspin-addon-compile.exe'; Exe = 'Backspin Add-on Compiler.exe' }
)
# What only this script runs.
$tools = 'backspin-tool', 'sample-clips', 'demo-library'

function Step([string]$text) { Write-Host "`n$text" -ForegroundColor Cyan }

function Fail([string]$text) {
    Write-Host "`n$text" -ForegroundColor Red
    exit 1
}

# Runs a build where the guard is, under it, and shows its output either way.
function Invoke-Build([string]$folder, [string[]]$command) {
    $sh = Join-Path $env:ProgramFiles 'Git\bin\sh.exe'
    if ((Test-Path $Guard) -and (Test-Path $sh)) {
        $log = Join-Path $repo 'tmp\v2-build.log'
        New-Item -ItemType Directory -Force (Split-Path $log) | Out-Null
        & $sh $Guard run --cwd ($folder -replace '\\', '/') --log ($log -replace '\\', '/') -- @command |
            Where-Object { $_ -match 'WAIT|PAUSE|KILL' } | ForEach-Object { Write-Host "  $_" }
        $code = $LASTEXITCODE
        Get-Content $log | Where-Object { $code -ne 0 -or $_ -match '^(\w.*\d+\.\d+\.\d+  \(| {2}(adds|may|in) )' }
    } else {
        Push-Location $folder
        $exe, $rest = $command
        & $exe @rest
        $code = $LASTEXITCODE
        Pop-Location
    }
    if ($code -ne 0) { Fail "The build failed; the reason stands above." }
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
$packages = (@($programs.Crate) + $tools) | ForEach-Object { '-p', $_ }
Invoke-Build $repo (@('cargo', 'build', '--profile', 'ship') + $packages)

Stop-Prototype
New-Item -ItemType Directory -Force $dist | Out-Null
foreach ($program in $programs) {
    Copy-Item (Join-Path $built $program.Built) (Join-Path $dist $program.Exe) -Force
}

Step 'Building the add-ons'
$addons = Join-Path $repo 'addons'
$packed = Join-Path $dist 'addons2'
Invoke-Build $addons @((Join-Path $built 'cargo-backspin.exe') -replace '\\', '/'; 'pack'; '--all'; '--to'; $packed -replace '\\', '/')
# An add-on that is gone from the checkout goes here too.
Get-ChildItem -Directory $packed | Where-Object { -not (Test-Path (Join-Path $addons $_.Name)) } | Remove-Item -Recurse -Force

Step 'The library'
if ($NewLibrary) {
    # The profile's own folders, spelled out: nothing here may ever name the installed one's.
    $own = (Join-Path ([Environment]::GetFolderPath('MyVideos')) 'Backspin-v2'),
           (Join-Path $env:LOCALAPPDATA 'Backspin-v2'),
           (Join-Path $env:APPDATA 'Backspin-v2')
    $own | Where-Object { Test-Path $_ } | Remove-Item -Recurse -Force
}
& (Join-Path $built 'demo-library.exe') (Join-Path $built 'sample-clips.exe') $dist
if ($LASTEXITCODE -ne 0) { Fail 'The library was not made; the reason stands above.' }

if ($NoStart) {
    Step "Ready in $dist"
    exit 0
}
if ($Recorder) { Start-Process (Join-Path $dist 'Backspin Recorder.exe') }
Start-Process (Join-Path $dist 'Backspin.exe')
Step 'Backspin 2 is starting.'
Write-Host '  An add-on of your own: cd addons; .\backspin new my-addon'
