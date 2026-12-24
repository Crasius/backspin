# Ships what changed since the last ship, and nothing else (rule `crates`, Ship): the base
# alone in the dist folder, each add-on as a package of its own in `<dist>\addons\<id>\` (its
# `addon.json` and its program), so a package can be zipped and handed over by itself.
#
#   pwsh -NoProfile -File scripts/ship.ps1 -Stop -Start                # after every merge, one step
#   pwsh -NoProfile -File scripts/ship.ps1 [-Dist dist] [-BaseOnly] [-All] [-Stop] [-Start]
#                                          [-StartApp] [-Guard <sh wrapper>]
#
# An agent starts it as a background job (Bash or PowerShell with run_in_background) and waits for
# the job's exit, never in the foreground: a ship that builds takes one to several minutes, more
# while a game runs, and a tool timeout kills it half-way. It runs the resource guard itself, so it
# is never wrapped in one.
#
# Only what changed: `<dist>\.shipped` holds the commit of the last ship; `scripts/affected.ps1`
# names the programs whose code changed between it and HEAD (a program's own crate or a crate it
# links). Only those are built, stopped, replaced and started again; a ship that touched only the
# app leaves the recorder and its replay buffer running. No `.shipped` (a new dist folder) or -All
# ships every program.
#
# Run it outside the resource guard: it starts the guard itself for the build, and guards do not
# nest. The starts work from any job, an agent session's included (scripts/start-background.ps1
# starts through WMI, so no started program ends with the caller). The build is one guarded run: each affected program in a `cargo build -p <crate>` of its own, all at
# once, each in its own target folder: the recorder in `target` with the `release` profile, the app
# in `target\app` and each add-on in `target\addons\<id>` with the `ship` profile (release
# without LTO, with incremental codegen). Each program has its own folder because one folder
# serializes the builds (cargo locks it), and a program's features never unify into another's; the
# programs resolve the shared crates' dependencies to different feature sets anyway, so a change
# to a shared crate such as `ui-theme` compiles it once per program whatever the layout. Thin LTO
# was most of each UI build (91 of 110 s of the app's last unit); without it
# a ui-theme constant ships in 22 s instead of 259 s (measured with -All, the four UI
# builds 11-13 s each). The recorder keeps `release`: no UI change reaches it, and its game impact
# was measured with thin LTO. A new target folder starts cold (sccache serves the
# dependencies, not our own crates, which build incrementally). Each build's output goes to
# `tmp\ship\build-<name>.log`; the script prints each build's time and, for a failed one, the end
# of its log. When HEAD moved during the build (another session merged) and that touched a
# program, it builds again, so a ship never mixes two commits. Each add-on crate is `crates/addon-<id>` with `addon.json`
# beside its `Cargo.toml` and the binary `backspin-addon-<id>`; the manifest's `id` must be `<id>` and
# its `exe` the program's shipped name, which Cargo cannot build (bsp_model::exe).
#
# -Stop ends the affected running programs of the dist folder before the copy, by the path of their
#   executable: the app (at most 65 s) and the recorder (at most 15 s) gracefully as rule `rust`
#   says, an add-on at once. The bounds are only for real work: the app holds a close while the
#   editor saves and the recorder finishes a long recording; otherwise each ends at once
#   (measured: the app 0.3 to 0.4 s from taskkill to its exit, also minimized; the
#   recorder 0.11 s from `asked to close` to `stopped` in its log). A changed add-on also restarts the recorder, which starts the add-ons. Without -Stop a
#   running affected program fails the ship, because it locks its executable. A stop counts only
#   once the process has exited (Process.WaitForExit, event-based) and its executable opens for
#   exclusive write, which proves the lock is gone (bounded, 10 s; the lock lingers a moment after
#   the exit). A taskkill that fails because the process ended on its own is no failure; a process
#   still running after the forced kill, or an executable still locked, fails the ship.
# Every program it stopped starts again afterwards, without taking the focus, the recorder before the
#   app, all in one call of scripts/start-background.ps1 (one watch for all). -Start also starts the
#   recorder when it is not running, affected or not, so a ship always leaves the maintainer a running
#   recorder; -StartApp the same for `Backspin.exe`. A program still running is not started twice.
#   This holds with nothing to build ("nothing to ship") too.
# At the end it prints `running <exe> pid=<pid> path=<path>` for every shipped program that runs, and
#   fails when one of them runs from another folder (with -Stop such a copy was ended above).
# Another copy: a shipped program that runs from another folder (an installed release in
#   `%LOCALAPPDATA%\Programs\Backspin`) holds the recorder's single instance, so the dist recorder
#   would end right after its start. -Stop ends every such
#   copy as it ends a dist program, also with nothing to build, and the dist build of each starts in
#   its place; without -Stop such a copy fails the ship by its path.
#
# An add-on package is replaced whole or not at all: the new package is staged in
# `<dist>\.staging\<id>`, the old one renamed out of `addons\` (a rename fails while any file in it
# is open, so a lock leaves it untouched), the staged one renamed in, and the old one deleted. A
# failed rename-in renames the old package back.
#
# On any failure while stopping or placing, the ship stops there, does not write `.shipped` (the
# marker is written only after every program was placed, so the next ship redoes the work), still
# starts again what it stopped and what -Start/-StartApp ask for (the programs then run whichever
# build is in place, which it says), prints `not shipped: <reason>` and exits 1. An add-on package
# without its `addon.json` counts as missing and ships again.
#
# What the dist folder held and the layout does not ship goes: an executable at its top that is not
# the base's, an add-on package whose crate is gone (all of `addons\` with -BaseOnly), a leftover
# `.staging` folder. A gone package goes even when no program changed: its running program and the
# recorder, which starts the add-ons, are stopped first (with -Stop; the recorder starts again), so
# a removed add-on leaves the maintainer's install on the next ship. The user's data never lives there
# (rule `desktop`: never write next to the executable). Prints each build's time, one line per file
# it placed, `times: affected=<s> build=<s> stop=<s> place=<s> start=<s> total=<s>` and
# `shipped <commit> programs=<names>` at the end.

[CmdletBinding()]
param(
    [string]$Dist = 'dist',
    [switch]$BaseOnly,
    [switch]$All,
    [switch]$Stop,
    [switch]$Start,
    [switch]$StartApp,
    # The user's resource guard, a sh wrapper (`run --cwd <dir> --log <file> -- <command>`). Forward
    # slashes: the wrapper finds its own folder in `$0` by them.
    [string]$Guard = ("$HOME/Tools/resource-guard/resource-guard" -replace '\\', '/')
)

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
$clock = [Diagnostics.Stopwatch]::StartNew()
$times = [ordered]@{}
# Ends the phase $name: its time is what passed since the previous phase ended.
function Mark([string]$name) {
    $script:times[$name] = $clock.Elapsed.TotalSeconds - ($script:times.Values | Measure-Object -Sum).Sum
}
function Write-Times {
    $parts = @($times.Keys | ForEach-Object { '{0}={1:F1}s' -f $_, $times[$_] })
    Write-Output ("times: $($parts -join ' ') total={0:F1}s" -f $clock.Elapsed.TotalSeconds)
}
# Where each program builds and with which Cargo profile (header), relative to the repository as
# cargo takes CARGO_TARGET_DIR: the recorder with `release`, the UI programs with `ship`.
$recorderTarget = 'target'
$appTarget = 'target/app'
function Get-AddonTarget([string]$id) { "target/addons/$id" }
$uiProfile = 'ship'

# Graceful stop bounds in ms (rule `crates`, Ship): the app holds a close up to 60 s while the editor
# saves; the recorder finishes a running long recording.
$graceful = @{ 'Backspin.exe' = 65000; 'Backspin Recorder.exe' = 15000 }

function Fail([string]$message) {
    Write-Error "ship: $message"
    exit 1
}

# Every shipped program: its crate, where Cargo builds it, its shipped name and, for an add-on, its
# manifest.
function Get-Programs {
    $found = @(
        [pscustomobject]@{ Crate = 'bsp-app'; Name = 'app'; Target = $appTarget; Profile = $uiProfile; Built = "$appTarget/$uiProfile/backspin.exe"; Exe = 'Backspin.exe'; Addon = $null; Manifest = $null }
        [pscustomobject]@{ Crate = 'bsp-recorder'; Name = 'recorder'; Target = $recorderTarget; Profile = 'release'; Built = "$recorderTarget/release/backspin-recorder.exe"; Exe = 'Backspin Recorder.exe'; Addon = $null; Manifest = $null }
    )
    if ($BaseOnly) { return $found }
    foreach ($dir in Get-ChildItem -Directory -Path 'crates' -Filter 'addon-*') {
        $manifest = Join-Path $dir.FullName 'addon.json'
        if (-not (Test-Path $manifest)) { Fail "$($dir.Name) has no addon.json" }
        $json = Get-Content -Raw $manifest | ConvertFrom-Json
        $id = $dir.Name.Substring('addon-'.Length)
        if ($json.id -ne $id) { Fail "$($dir.Name)/addon.json names id '$($json.id)', the folder says '$id'" }
        if (-not $json.exe -or -not $json.exe.StartsWith('Backspin ') -or $json.exe -match '[\\/]') {
            Fail "$($dir.Name)/addon.json: exe '$($json.exe)' must be a file name starting with 'Backspin '"
        }
        $target = Get-AddonTarget $id
        $built = "$target/$uiProfile/backspin-$($dir.Name).exe"
        $found += [pscustomobject]@{ Crate = $dir.Name; Name = $id; Target = $target; Profile = $uiProfile; Built = $built; Exe = $json.exe; Addon = $id; Manifest = $manifest }
    }
    return $found
}

# The programs whose code changed between $from and $to (scripts/affected.ps1).
function Get-Changed([string]$from, [string]$to) {
    . (Join-Path $PSScriptRoot 'affected.ps1') -Base $from -Head $to
    return @($programs | Where-Object { $Affected.Binaries -contains $_.Crate })
}

# One guarded run builds $list: each program apart with its profile, all at once, each in
# its own target folder with its own log (header). The app's build script takes the commit and the
# UTC date from BSP_BUILD_COMMIT and BSP_BUILD_DATE for the settings' About: the short
# hash, with `+` when the tree has changes.
function Build-Release($list) {
    if (-not (Test-Path $Guard)) { Fail "resource guard not found at $Guard; pass -Guard" }
    $commit = (git rev-parse --short=9 HEAD).Trim()
    if (git status --porcelain --untracked-files=no) { $commit += '+' }
    $date = [DateTime]::UtcNow.ToString('yyyy-MM-dd')
    $builds = @($list | ForEach-Object { [pscustomobject]@{ Name = $_.Name; Target = $_.Target; Profile = $_.Profile; Packages = "-p $($_.Crate)" } })
    $logs = Join-Path $repo 'tmp/ship'
    New-Item -ItemType Directory -Force -Path $logs | Out-Null
    # Plain words only: the line passes pwsh, the guard and sh, so it carries no quotes.
    $sh = @("export BSP_BUILD_COMMIT=$commit BSP_BUILD_DATE=$date")
    for ($i = 0; $i -lt $builds.Count; $i++) {
        $b = $builds[$i]
        $sh += '( SECONDS=0; CARGO_TARGET_DIR={0} cargo build --profile {4} {1} > tmp/ship/build-{2}.log 2>&1; r=$?; echo ship-build {2} exit=$r secs=$SECONDS; exit $r ) & p{3}=$!' -f $b.Target, $b.Packages, $b.Name, $i, $b.Profile
    }
    $sh += 's=0'
    for ($i = 0; $i -lt $builds.Count; $i++) { $sh += "wait `$p$i || s=1" }
    $sh += 'exit $s'
    $guardLog = Join-Path $logs 'guard.log'
    & sh $Guard run --cwd $repo --log $guardLog -- sh -c ($sh -join '; ') | Out-Host
    $code = $LASTEXITCODE
    $done = @{}
    if (Test-Path $guardLog) {
        foreach ($m in Select-String -Path $guardLog -Pattern '^ship-build (\S+) exit=(\d+) secs=(\d+)') {
            $done[$m.Matches[0].Groups[1].Value] = $m.Matches[0].Groups
        }
    }
    foreach ($b in $builds) {
        $g = $done[$b.Name]
        if (-not $g) { Write-Output "build $($b.Name): no result (the guard ended it; its DONE line says why)"; continue }
        Write-Output "build $($b.Name) ($($b.Packages), $($b.Profile)): exit $($g[2].Value) in $($g[3].Value) s"
        if ($g[2].Value -ne '0') {
            Get-Content -Tail 30 (Join-Path $logs "build-$($b.Name).log") | ForEach-Object { "  $_" } | Out-Host
        }
    }
    if ($code -ne 0) { Fail "release build failed (exit $code); the logs are in tmp\ship" }
}

function Get-Running([string]$distFull) {
    @(Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith($distFull, [StringComparison]::OrdinalIgnoreCase) } |
        ForEach-Object { [pscustomobject]@{ Process = $_; Name = (Split-Path -Leaf $_.Path); Path = $_.Path } })
}

# A shipped program running from another folder (header, Another copy): an installed release.
function Get-Foreign([string]$distFull) {
    $names = @($programs | ForEach-Object { $_.Exe })
    @(Get-Process | Where-Object { $_.Path -and -not $_.Path.StartsWith($distFull, [StringComparison]::OrdinalIgnoreCase) } |
        ForEach-Object { [pscustomobject]@{ Process = $_; Name = (Split-Path -Leaf $_.Path); Path = $_.Path } } |
        # Case-sensitive: cargo's own `backspin.exe` of a dev build is not a shipped program.
        Where-Object { $names -ccontains $_.Name })
}

# Waits until $path opens for exclusive write, which no running image allows; throws after $ms.
# There is no event for a released file, so this polls in-process (no process start per round).
function Wait-Unlocked([string]$path, [int]$ms) {
    $deadline = [DateTime]::UtcNow.AddMilliseconds($ms)
    while ($true) {
        try {
            [IO.File]::Open($path, [IO.FileMode]::Open, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None).Dispose()
            return
        } catch [IO.FileNotFoundException], [IO.DirectoryNotFoundException] {
            return
        } catch {
            if ([DateTime]::UtcNow -ge $deadline) { throw "$path is still locked $($ms / 1000) s after its process ended: $($_.Exception.Message)" }
            Start-Sleep -Milliseconds 200
        }
    }
}

# Ends one process and returns only once it has exited and its executable is free (header); throws
# otherwise. taskkill's own exit code is not trusted: it also fails for a process that just ended.
function Stop-Program($r) {
    $p = $r.Process
    if (-not $p.HasExited -and $graceful.ContainsKey($r.Name)) {
        taskkill /PID $p.Id 2>&1 | Out-Null
        $p.WaitForExit($graceful[$r.Name]) | Out-Null
    }
    if (-not $p.HasExited) {
        taskkill /PID $p.Id /F 2>&1 | Out-Null
        $p.WaitForExit(10000) | Out-Null
    }
    if (-not $p.HasExited) { throw "could not stop $($r.Name) pid=$($p.Id): still running after the forced kill" }
    Wait-Unlocked $r.Path 10000
    Write-Output "stopped $($r.Name) pid=$($p.Id)"
}

# A running process may hold its executable for a moment after it ended.
function Copy-WithRetry([string]$from, [string]$to) {
    for ($try = 1; ; $try++) {
        try { Copy-Item -LiteralPath $from -Destination $to -Force; break }
        catch { if ($try -ge 10) { throw }; Start-Sleep -Milliseconds 500 }
    }
    Write-Output "placed $to"
}

# Starts each program of $due, in its order, that is not running yet and is in the dist folder, in
# one call of start-background (header); returns what runs now and the failures (a program still
# running is not started twice).
function Start-Due([string[]]$due) {
    $runningNow = @((Get-Running $distFull).Name)
    $result = [pscustomobject]@{ Started = @(); Failures = @() }
    $go = @()
    foreach ($exe in $due) {
        if ($runningNow -contains $exe) { Write-Host "not started $exe`: it is still running"; continue }
        if (-not (Test-Path -LiteralPath (Join-Path $Dist $exe))) { $result.Failures += "$exe is not in $Dist"; continue }
        $go += $exe
    }
    if (-not $go) { return $result }
    try { & (Join-Path $PSScriptRoot 'start-background.ps1') -Exe @($go | ForEach-Object { Join-Path $Dist $_ }) | Out-Host }
    catch { $result.Failures += "could not start $($go -join ', '): $($_.Exception.Message)" }
    $runningNow = @((Get-Running $distFull).Name)
    $result.Started = @($go | Where-Object { $runningNow -contains $_ })
    if (-not $result.Failures) {
        $result.Failures = @($go | Where-Object { $runningNow -notcontains $_ } | ForEach-Object { "$_ ended right after its start" })
    }
    return $result
}

# Prints where each shipped program runs (header) and returns a failure for each that runs from
# another folder.
function Test-Paths {
    $foreign = @(Get-Foreign $distFull)
    foreach ($r in @(Get-Running $distFull) + $foreign) {
        Write-Host "running $($r.Name) pid=$($r.Process.Id) path=$($r.Path)"
    }
    $foreign | ForEach-Object { "$($_.Name) still runs from $($_.Path), not from $distFull" }
}

# Replaces one add-on package whole or not at all (header).
function Install-Package($p) {
    $package = Join-Path $addonsDir $p.Addon
    $new = Join-Path $staging $p.Addon
    $old = Join-Path $staging "$($p.Addon).old"
    New-Item -ItemType Directory -Force -Path $new | Out-Null
    Copy-Item -LiteralPath $p.Manifest -Destination (Join-Path $new 'addon.json') -Force
    Copy-Item -LiteralPath $p.Built -Destination (Join-Path $new $p.Exe) -Force
    New-Item -ItemType Directory -Force -Path $addonsDir | Out-Null
    # Directory.Move is one rename; Move-Item is not: when the rename fails it copies and deletes file
    # by file, which half-removes a package with a locked file.
    if (Test-Path -LiteralPath $package) {
        try { [IO.Directory]::Move($package, $old) }
        catch { throw "addons\$($p.Addon) is in use, left as it was: $($_.Exception.GetBaseException().Message)" }
    }
    try { [IO.Directory]::Move($new, $package) }
    catch {
        if (Test-Path -LiteralPath $old) { [IO.Directory]::Move($old, $package) }
        throw "could not place addons\$($p.Addon), the old package is back: $($_.Exception.GetBaseException().Message)"
    }
    if (Test-Path -LiteralPath $old) { Remove-Item -LiteralPath $old -Recurse -Force }
    Write-Output "placed $(Join-Path $package 'addon.json')"
    Write-Output "placed $(Join-Path $package $p.Exe)"
}

$programs = @(Get-Programs)
New-Item -ItemType Directory -Force -Path $Dist | Out-Null
$distFull = (Resolve-Path $Dist).Path.TrimEnd('\') + '\'
$marker = Join-Path $Dist '.shipped'
$last = if (-not $All -and (Test-Path $marker)) { (Get-Content -Raw $marker).Trim() } else { $null }
if ($last) {
    git cat-file -e "$last^{commit}" 2>$null
    if ($LASTEXITCODE -ne 0) { $last = $null }
}

$head = (git rev-parse HEAD).Trim()
$todo = if ($last) { @(Get-Changed $last $head) } else { $programs }
$addonsDir = Join-Path $Dist 'addons'
$staging = Join-Path $Dist '.staging'
# The add-on packages of the dist folder whose crate is gone, all of them with -BaseOnly (header).
$gone = @(if (Test-Path -LiteralPath $addonsDir) {
    Get-ChildItem -Directory -Path $addonsDir | Where-Object { $programs.Addon -notcontains $_.Name }
})
# A program missing from the dist folder ships whatever changed; an add-on also needs its manifest.
function Test-Placed($p) {
    if (-not $p.Addon) { return Test-Path -LiteralPath (Join-Path $Dist $p.Exe) }
    $package = Join-Path $Dist "addons\$($p.Addon)"
    (Test-Path -LiteralPath (Join-Path $package $p.Exe)) -and (Test-Path -LiteralPath (Join-Path $package 'addon.json'))
}
$todo = @($programs | Where-Object { $todo.Crate -contains $_.Crate -or -not (Test-Placed $_) })
Mark 'affected'
if (-not $todo -and -not $gone) {
    Set-Content -NoNewline -Path $marker -Value $head
    Write-Output "nothing to ship: no program changed since $last"
    # Nothing to build, but -Start/-StartApp still start what is not running (the same start path),
    # and another copy gives way to the dist build (header, Another copy).
    $foreign = @(Get-Foreign $distFull)
    if ($foreign -and -not $Stop) { Fail "another copy runs ($(($foreign.Path | Sort-Object -Unique) -join ', ')); pass -Stop to replace it with the dist build" }
    $names = @($foreign | ForEach-Object { Stop-Program $_ | Out-Host; $_.Name })
    $due = @(@(if ($Start -or $names -contains 'Backspin Recorder.exe') { 'Backspin Recorder.exe' }) + @(if ($StartApp -or $names -contains 'Backspin.exe') { 'Backspin.exe' }))
    $result = Start-Due $due
    $failures = @($result.Failures) + @(Test-Paths)
    Mark 'start'
    Write-Times
    foreach ($f in $failures) { [Console]::Error.WriteLine("ship: $f") }
    exit $(if ($failures) { 1 } else { 0 })
}
if ($todo) { Write-Output "to ship: $(($todo | ForEach-Object { $_.Crate }) -join ' ') (since $(if ($last) { $last } else { 'nothing shipped' }))" }
if ($gone) { Write-Output "to remove: $(($gone | ForEach-Object { "addons\$($_.Name)" }) -join ' ') (its crate is gone)" }

for ($round = 1; $todo; $round++) {
    Build-Release $todo
    $now = (git rev-parse HEAD).Trim()
    if ($now -eq $head) { break }
    $moved = @(Get-Changed $head $now)
    $head = $now
    if (-not $moved) { break }
    if ($round -ge 3) { Fail 'HEAD keeps moving into the shipped programs; ship once the other merges are done' }
    $todo = @($programs | Where-Object { $todo.Crate -contains $_.Crate -or $moved.Crate -contains $_.Crate })
    Write-Output "HEAD moved into $(($moved | ForEach-Object { $_.Crate }) -join ' ') during the build; building again"
}
Mark 'build'

# Stop: the affected programs; a changed add-on or recorder takes the recorder and every add-on;
# a gone package takes the recorder. Whatever runs from the folder of a gone or replaced package
# goes too, because the package in place may have named its program differently.
$running = Get-Running $distFull
$exes = @($todo | ForEach-Object { $_.Exe })
if (($todo | Where-Object { $_.Addon -or $_.Crate -eq 'bsp-recorder' }) -or $gone) { $exes += 'Backspin Recorder.exe' }
if ($todo | Where-Object { $_.Addon -or $_.Crate -eq 'bsp-recorder' }) {
    $exes += @($programs | Where-Object { $_.Addon } | ForEach-Object { $_.Exe })
}
$replacedDirs = @($gone | ForEach-Object { $_.FullName.TrimEnd('\') + '\' }) +
    @($todo | Where-Object { $_.Addon } | ForEach-Object { $distFull + "addons\$($_.Addon)\" })
function Test-InReplaced([string]$path) {
    [bool]($replacedDirs | Where-Object { $path.StartsWith($_, [StringComparison]::OrdinalIgnoreCase) })
}
$hit = @($running | Where-Object { $exes -contains $_.Name -or (Test-InReplaced $_.Path) }) + @(Get-Foreign $distFull)
if ($hit -and -not $Stop) { Fail "programs to replace or remove are running ($(($hit.Name | Sort-Object -Unique) -join ', ')); pass -Stop" }
$order = @('Backspin.exe', 'Backspin Recorder.exe')

# Stop and place; the first failure ends this part and skips the marker (header). $stopped names
# every program a stop was tried on, so the start below covers a stop that failed half-way.
$stopped = @()
$failure = $null
try {
    foreach ($r in @($order | ForEach-Object { $n = $_; $hit | Where-Object { $_.Name -eq $n } }) + @($hit | Where-Object { $order -notcontains $_.Name })) {
        $stopped += $r.Name
        Stop-Program $r
    }
    Mark 'stop'
    if (Test-Path -LiteralPath $staging) { Remove-Item -LiteralPath $staging -Recurse -Force }

    foreach ($p in $todo | Where-Object { -not $_.Addon }) { Copy-WithRetry $p.Built (Join-Path $Dist $p.Exe) }
    foreach ($p in $todo | Where-Object { $_.Addon }) { Install-Package $p }
    foreach ($stale in Get-ChildItem -File -Path $Dist -Filter '*.exe' | Where-Object { $order -notcontains $_.Name }) {
        Remove-Item -LiteralPath $stale.FullName -Force
        Write-Output "removed $($stale.Name)"
    }
    foreach ($old in $gone) {
        Remove-Item -LiteralPath $old.FullName -Recurse -Force
        Write-Output "removed addons\$($old.Name)"
    }
    if (Test-Path -LiteralPath $staging) { Remove-Item -LiteralPath $staging -Recurse -Force }
    Set-Content -NoNewline -Path $marker -Value $head
} catch {
    $failure = "$($_.Exception.Message)"
}
# A failure in the stop leaves no 'stop' mark; its time then counts to 'place'.
Mark 'place'

# Start again what was stopped, and what -Start/-StartApp ask for, even after a failure; the
# recorder starts the enabled add-ons itself. A program still running is not started twice.
$stopped = @($stopped | Sort-Object -Unique)
$due = @()
if ($stopped -contains 'Backspin Recorder.exe' -or $Start) { $due += 'Backspin Recorder.exe' }
if ($stopped -contains 'Backspin.exe' -or $StartApp) { $due += 'Backspin.exe' }
$result = Start-Due $due
$startFailures = @($result.Failures) + @(Test-Paths)
$restarted = $result.Started
Mark 'start'
Write-Times

if ($failure) {
    $note = if ($restarted) { "; started again with the build in place: $($restarted -join ', ')" } else { '' }
    [Console]::Error.WriteLine("ship: not shipped: $failure; .shipped left at $(if ($last) { $last } else { 'none' })$note")
}
foreach ($f in $startFailures) { [Console]::Error.WriteLine("ship: $f") }
if ($failure -or $startFailures) { exit 1 }
Write-Output "shipped $head programs=$(($todo | ForEach-Object { $_.Crate }) -join ',')"
