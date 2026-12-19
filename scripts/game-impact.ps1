# The game-impact check of rule `pipeline` (PL-07, Game-impact check): PresentMon on the game's process
# in alternating runs without and with the recorder, then the medians and the differences against the
# budgets. The maintainer runs it with the game in its reference scene; agents never start a game
# (rule `anticheat`, AC-08), and this script never touches the game beyond PresentMon's ETW capture
# and the focus poll of the tab-in windows below (no hook, no handle to the game; AC-03).
#   pwsh -NoProfile -File scripts/game-impact.ps1 -Process cs2.exe [-Seconds 120] [-Runs 3]
#        [-Recorder 'dist/Backspin Recorder.exe'] [-StopRunningRecorder] [-WarmupSeconds 20]
#   pwsh -NoProfile -File scripts/game-impact.ps1 -Summarize tmp/game-impact/<date>   # only re-read CSVs
# Run order: without, with, without, with, ... (-Runs of each). "Without" = no recorder process;
# "with" = the recorder started by this script and, once its log says "the pipeline runs for", buffering.
# A recorder that already runs is stopped (by process id, its buffer is lost) only with
# -StopRunningRecorder, and restarted at the end; without the switch the script refuses to start.
# A recorder this script started is stopped again at the end.
# PresentMon: ~\Tools\PresentMon\PresentMon-2.6.0-x64.exe by default (official release asset,
# SHA-256 b2a706bc6ad475749e3b7e3409263aa1e6906d45bdcf993f6dbc0f660188f1af).
# Rights: PresentMon needs an elevated terminal or membership in the "Performance Log Users" group. The
# group is the primary route: an elevated script would start the recorder elevated too (a child
# inherits the token), and an elevated recorder is not what a user runs, so it would change the
# measurement. The script checks, says what to do, never elevates itself and warns when it is elevated.
# A 3 s probe capture before the first run proves the rights and the column below; a missing column
# stops the script before any 120 s capture.
# Metric, per run: PresentMon's CSV column `MsBetweenPresents` (ms between this Present() call and the
# previous one; README of v2.6.0, "Default metrics include", line `MsBetweenPresents`), else `FrameTime`
# (the 2.x name; the README table is ambiguous which one 2.6.0 writes, so the probe decides), of the
# swap chain with the most rows (an overlay's chain is ignored).
#   average fps      = 1000 * N / sum(frame time)
#   1 % low frame time = mean of the slowest ceil(1 % of N) frames, in ms (higher = worse)
# Budgets (ours, PL-07): average fps at most 1 % lower with the recorder, 1 % low frame time at most 3 %
# worse. Per metric the script takes the median over the runs of each condition, then the difference.
# The recorder's own counters (frames dropped, encoder queue depth) are in the recorder's status over
# bsp-ipc, which a script does not read; the script prints the recorder log's WARN/ERROR lines written
# during each "with" run, and the maintainer reads the counters in the app's status view.
# Tab-in windows (the burst at a tab-in): every capture runs
# with PresentMon's `--qpc_time`, so each frame carries its CPU start as a QPC value. While a capture
# runs, the script polls which process owns the foreground window (`GetForegroundWindow` and
# `GetWindowThreadProcessId`, every 10 ms) and appends one line per tab-in to `tabins.txt` in the output
# folder: the QPC value (`[Diagnostics.Stopwatch]::GetTimestamp()`, the same counter on the same
# machine) of the last poll before the measured game came to the front, so the window starts no later
# than the switch. The maintainer tabs in by hand or with any tool; a game already in front when a capture
# starts is no tab-in. For every run whose capture spans tab-ins, the summary takes
# the frames whose CPU start lies in the -TabInSeconds (default 2) after each, and prints per window
# and per run the 1 % low frame time (as above) and the maximum frame time, then the medians per
# condition and their difference. The QPC column's name is not proven against a real capture
#: the script takes `CPUStartQPC`, else the one column whose name holds `QPC`, and skips
# the windows with a warning that lists the columns when there is none.
# Output: CSVs and the summary in tmp/game-impact/<date>/ (default OutDir, relative to the repo root).
[CmdletBinding()]
param(
  [string]$Process,
  [int]$Seconds = 120,
  [int]$Runs = 3,
  [string]$Recorder = (Join-Path $PSScriptRoot '..\dist\Backspin Recorder.exe'),
  [switch]$StopRunningRecorder,
  [int]$WarmupSeconds = 20,
  [double]$TabInSeconds = 2,
  [int]$PipelineWaitSeconds = 60,
  [string]$PresentMon = (Join-Path $HOME 'Tools\PresentMon\PresentMon-2.6.0-x64.exe'),
  [string]$OutDir,
  [string]$Summarize,
  [string]$RecorderLog = (Join-Path $env:LOCALAPPDATA 'Backspin\logs\recorder.log')
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$inv = [Globalization.CultureInfo]::InvariantCulture
[Threading.Thread]::CurrentThread.CurrentCulture = $inv
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path

# The frame-time column of a CSV header: `MsBetweenPresents`, else the 2.x `FrameTime`; stops otherwise.
function Get-FrameColumn([string[]]$names, [string]$where) {
  foreach ($candidate in 'MsBetweenPresents', 'FrameTime') { if ($names -contains $candidate) { return $candidate } }
  throw "$where has neither MsBetweenPresents nor FrameTime (columns: $($names -join ', '))"
}

# The QPC column of a CSV header taken with `--qpc_time` (header comment, Tab-in windows); $null when
# there is none.
function Get-QpcColumn([string[]]$names) {
  if ($names -contains 'CPUStartQPC') { return 'CPUStartQPC' }
  $qpc = @($names | Where-Object { $_ -match 'QPC' })
  if ($qpc.Count -eq 1) { return $qpc[0] }
  return $null
}

function Get-Median([double[]]$values) {
  $s = @($values | Sort-Object)
  $n = $s.Count
  if ($n -eq 0) { return [double]::NaN }
  if ($n % 2 -eq 1) { return $s[($n - 1) / 2] }
  return ($s[$n / 2 - 1] + $s[$n / 2]) / 2
}

# One CSV to its metrics; $null when it holds no usable frames.
function Get-RunMetrics([string]$csv) {
  $rows = @(Import-Csv -LiteralPath $csv)
  if ($rows.Count -eq 0) { return $null }
  $column = Get-FrameColumn @($rows[0].PSObject.Properties.Name) $csv
  $chain = $rows | Group-Object { "$($_.ProcessID)/$($_.SwapChainAddress)" } | Sort-Object Count -Descending | Select-Object -First 1
  $ms = [System.Collections.Generic.List[double]]::new()
  foreach ($row in $chain.Group) {
    $v = 0.0
    if ([double]::TryParse($row.$column, 'Float', $inv, [ref]$v) -and $v -gt 0) { $ms.Add($v) }
  }
  if ($ms.Count -lt 100) { return $null }
  $sum = ($ms | Measure-Object -Sum).Sum
  [pscustomobject]@{
    Frames = $ms.Count
    AvgFps = 1000.0 * $ms.Count / $sum
    Low1Ms = Get-Low1 $ms.ToArray()
    Chain  = $chain.Name
  }
}

# The frame times of the chain with the most rows of one CSV in the -TabInSeconds after each tab-in
# of $tabIns that its capture spans (header comment, Tab-in windows); $null without a QPC column or
# without a tab-in inside the capture.
function Get-TabInWindows([string]$csv, [long[]]$tabIns) {
  $rows = @(Import-Csv -LiteralPath $csv)
  if ($rows.Count -eq 0) { return $null }
  $names = @($rows[0].PSObject.Properties.Name)
  $column = Get-FrameColumn $names $csv
  $qpc = Get-QpcColumn $names
  if ($null -eq $qpc) {
    Write-Warning "$([IO.Path]::GetFileName($csv)): no QPC column, no tab-in windows (columns: $($names -join ', '))"
    return $null
  }
  $chain = $rows | Group-Object { "$($_.ProcessID)/$($_.SwapChainAddress)" } | Sort-Object Count -Descending | Select-Object -First 1
  $frames = [System.Collections.Generic.List[object]]::new()
  foreach ($row in $chain.Group) {
    $at = 0L; $v = 0.0
    if ([long]::TryParse($row.$qpc, [ref]$at) -and [double]::TryParse($row.$column, 'Float', $inv, [ref]$v) -and $v -gt 0) {
      $frames.Add([pscustomobject]@{ At = $at; Ms = $v })
    }
  }
  if ($frames.Count -eq 0) { return $null }
  $first = ($frames | Measure-Object -Property At -Minimum).Minimum
  $last = ($frames | Measure-Object -Property At -Maximum).Maximum
  $span = [long]($TabInSeconds * [Diagnostics.Stopwatch]::Frequency)
  $windows = [System.Collections.Generic.List[object]]::new()
  foreach ($tab in ($tabIns | Where-Object { $_ -ge $first -and $_ -le $last } | Sort-Object)) {
    $ms = @($frames | Where-Object { $_.At -ge $tab -and $_.At -lt $tab + $span } | ForEach-Object { $_.Ms })
    if ($ms.Count -eq 0) { continue }
    $windows.Add([pscustomobject]@{
      At     = ($tab - $first) / [double][Diagnostics.Stopwatch]::Frequency
      Frames = $ms.Count
      Low1Ms = Get-Low1 $ms
      MaxMs  = ($ms | Measure-Object -Maximum).Maximum
    })
  }
  if ($windows.Count -eq 0) { return $null }
  $all = @($frames | Where-Object { $f = $_; @($tabIns | Where-Object { $f.At -ge $_ -and $f.At -lt $_ + $span }).Count -gt 0 } | ForEach-Object { $_.Ms })
  [pscustomobject]@{
    Windows = $windows
    Low1Ms  = Get-Low1 $all
    MaxMs   = ($all | Measure-Object -Maximum).Maximum
  }
}

# The mean of the slowest ceil(1 %) of $ms (header comment, Metric).
function Get-Low1([double[]]$ms) {
  $worst = [Math]::Max(1, [int][Math]::Ceiling($ms.Count / 100.0))
  ($ms | Sort-Object -Descending | Select-Object -First $worst | Measure-Object -Average).Average
}

# The tab-in windows of every run in $dir with a `tabins.txt` (header comment, Tab-in windows), as
# summary lines; none without the file.
function Get-TabInLines([string]$dir) {
  $file = Join-Path $dir 'tabins.txt'
  $lines = [System.Collections.Generic.List[string]]::new()
  if (-not (Test-Path -LiteralPath $file)) { return $lines }
  $tabIns = @(Get-Content -LiteralPath $file | Where-Object { $_.Trim() } | ForEach-Object { [long]$_.Trim() })
  $lines.Add('')
  $lines.Add(('Tab-in windows: the {0:N1} s after each of {1} tab-in(s) in tabins.txt' -f $TabInSeconds, $tabIns.Count))
  $result = @{ without = @(); with = @() }
  foreach ($condition in 'without', 'with') {
    foreach ($csv in Get-ChildItem -LiteralPath $dir -Filter "$condition-*.csv" | Sort-Object Name) {
      $w = Get-TabInWindows $csv.FullName $tabIns
      if ($null -eq $w) { continue }
      $result[$condition] += [pscustomobject]@{ Run = $csv.BaseName; Low1Ms = $w.Low1Ms; MaxMs = $w.MaxMs }
      foreach ($one in $w.Windows) {
        $lines.Add(('{0,-12} tab-in at {1,7:N2} s  frames {2,4}  1% low {3,7:N3} ms  max {4,7:N3} ms' -f $csv.BaseName, $one.At, $one.Frames, $one.Low1Ms, $one.MaxMs))
      }
      $lines.Add(('{0,-12} {1} window(s)          1% low {2,7:N3} ms  max {3,7:N3} ms' -f $csv.BaseName, $w.Windows.Count, $w.Low1Ms, $w.MaxMs))
    }
  }
  if ($result.without.Count -eq 0 -or $result.with.Count -eq 0) {
    $lines.Add('No tab-in windows in one of the conditions: no comparison.')
    return $lines
  }
  $lines.Add('')
  $lines.Add(('| After a tab-in | Without (median of {0}) | With (median of {1}) | Difference |' -f $result.without.Count, $result.with.Count))
  $lines.Add('|---|---|---|---|')
  foreach ($metric in @(@('1 % low frame time', 'Low1Ms'), @('Maximum frame time', 'MaxMs'))) {
    $off = Get-Median ([double[]]($result.without | ForEach-Object { $_.($metric[1]) }))
    $on = Get-Median ([double[]]($result.with | ForEach-Object { $_.($metric[1]) }))
    $lines.Add(('| {0} | {1:N3} ms | {2:N3} ms | {3:+0.00;-0.00} % |' -f $metric[0], $off, $on, (100.0 * ($on - $off) / $off)))
  }
  return $lines
}

function Write-Summary([string]$dir) {
  $result = @{ without = @(); with = @() }
  foreach ($condition in 'without', 'with') {
    foreach ($csv in Get-ChildItem -LiteralPath $dir -Filter "$condition-*.csv" | Sort-Object Name) {
      $m = Get-RunMetrics $csv.FullName
      if ($null -eq $m) { Write-Warning "$($csv.Name): fewer than 100 usable frames, run ignored"; continue }
      $result[$condition] += [pscustomobject]@{ Run = $csv.BaseName; Frames = $m.Frames; AvgFps = $m.AvgFps; Low1Ms = $m.Low1Ms }
    }
  }
  $lines = [System.Collections.Generic.List[string]]::new()
  foreach ($condition in 'without', 'with') {
    foreach ($r in $result[$condition]) {
      $lines.Add(('{0,-12} frames {1,7}  avg fps {2,8:N2}  1% low {3,7:N3} ms ({4,7:N1} fps)' -f $r.Run, $r.Frames, $r.AvgFps, $r.Low1Ms, (1000.0 / $r.Low1Ms)))
    }
  }
  if ($result.without.Count -eq 0 -or $result.with.Count -eq 0) {
    $lines.Add('No usable runs in one of the conditions: no comparison.')
  } else {
    $fpsOff = Get-Median ([double[]]$result.without.AvgFps); $fpsOn = Get-Median ([double[]]$result.with.AvgFps)
    $lowOff = Get-Median ([double[]]$result.without.Low1Ms); $lowOn = Get-Median ([double[]]$result.with.Low1Ms)
    $dFps = 100.0 * ($fpsOn - $fpsOff) / $fpsOff
    $dLow = 100.0 * ($lowOn - $lowOff) / $lowOff
    $lines.Add('')
    $lines.Add(('| Metric | Without (median of {0}) | With (median of {1}) | Difference | Budget (PL-07) | Verdict |' -f $result.without.Count, $result.with.Count))
    $lines.Add('|---|---|---|---|---|---|')
    $lines.Add(('| Average fps | {0:N2} | {1:N2} | {2:+0.00;-0.00} % | not below -1 % | {3} |' -f $fpsOff, $fpsOn, $dFps, $(if ($dFps -ge -1.0) { 'PASS' } else { 'FAIL' })))
    $lines.Add(('| 1 % low frame time | {0:N3} ms | {1:N3} ms | {2:+0.00;-0.00} % | not above +3 % | {3} |' -f $lowOff, $lowOn, $dLow, $(if ($dLow -le 3.0) { 'PASS' } else { 'FAIL' })))
  }
  foreach ($line in Get-TabInLines $dir) { $lines.Add($line) }
  $lines | ForEach-Object { Write-Host $_ }
  $lines | Set-Content -LiteralPath (Join-Path $dir 'summary.txt') -Encoding utf8
}

if ($Summarize) {
  Write-Summary (Resolve-Path $Summarize).Path
  return
}

# --- Checks before anything starts ------------------------------------------------------------
if (-not $Process) { throw 'Pass -Process <game exe name>, for example -Process cs2.exe.' }
if (-not $Process.EndsWith('.exe')) { $Process += '.exe' }
if (-not (Test-Path -LiteralPath $PresentMon)) { throw "PresentMon not found at $PresentMon" }

$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$isAdmin = ([Security.Principal.WindowsPrincipal]$identity).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
$inLogGroup = $identity.Groups.Value -contains 'S-1-5-559'
if (-not ($isAdmin -or $inLogGroup)) {
  Write-Host 'PresentMon needs an elevated terminal or membership in the "Performance Log Users" group, and this shell has neither.'
  Write-Host 'Recommended: once, in an administrator terminal:'
  Write-Host '  net localgroup "Performance Log Users" %USERNAME% /add'
  Write-Host 'then sign out of Windows and in again (a new token carries the group), and run this from a normal terminal.'
  Write-Host 'Alternative: run this from an administrator terminal. The recorder it starts then runs elevated too, which a normal recorder does not. Nothing was started.'
  exit 2
}
$recorderExe = (Resolve-Path -LiteralPath $Recorder).Path
if ($isAdmin) { Write-Warning 'Elevated shell: the recorder started for the "with" runs inherits the elevation, which differs from a normal recorder. Prefer the Performance Log Users route.' }
$game = @(Get-Process -Name ($Process -replace '\.exe$', '') -ErrorAction SilentlyContinue)
if ($game.Count -eq 0) { throw "$Process is not running. Start the game, load the reference scene and run this again; the script never starts a game." }

$runningRecorders = @(Get-Process -Name ([IO.Path]::GetFileNameWithoutExtension($recorderExe)) -ErrorAction SilentlyContinue)
if ($runningRecorders.Count -gt 0 -and -not $StopRunningRecorder) {
  throw "A recorder already runs (pid $($runningRecorders.Id -join ', ')). Close it yourself or pass -StopRunningRecorder; its buffer is lost and it is restarted at the end."
}

if (-not $OutDir) { $OutDir = Join-Path $repo ('tmp\game-impact\' + (Get-Date -Format 'yyyy-MM-dd_HH-mm')) }
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
Write-Host "Game: $Process (pid $($game.Id -join ', ')). Output: $OutDir. $Runs runs of $Seconds s each, without and with the recorder."

# --- Recorder control -------------------------------------------------------------------------
$script:startedPid = $null

function Stop-ByPid([int[]]$ids) {
  foreach ($id in $ids) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
  foreach ($id in $ids) { Wait-Process -Id $id -Timeout 15 -ErrorAction SilentlyContinue }
}

function Start-Recorder {
  $text = & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'start-background.ps1') -Exe $recorderExe -WatchMs 500 2>&1 | Out-String
  if ($text -notmatch 'started=(\d+)') { throw "The recorder did not start:`n$text" }
  $script:startedPid = [int]$Matches[1]
}

function Stop-Recorder {
  if ($null -ne $script:startedPid) { Stop-ByPid @($script:startedPid); $script:startedPid = $null }
}

# Waits for the recorder's own "the pipeline runs for <game>" line written after $logOffset.
function Wait-Buffering([long]$logOffset) {
  $deadline = (Get-Date).AddSeconds($PipelineWaitSeconds)
  while ((Get-Date) -lt $deadline) {
    if ((Get-RecorderLog $logOffset) -match 'control the pipeline runs for') { return $true }
    Start-Sleep -Milliseconds 500
  }
  return $false
}

function Get-LogLength { if (Test-Path -LiteralPath $RecorderLog) { (Get-Item -LiteralPath $RecorderLog).Length } else { 0 } }

function Get-RecorderLog([long]$offset) {
  if (-not (Test-Path -LiteralPath $RecorderLog)) { return '' }
  $stream = [IO.File]::Open($RecorderLog, 'Open', 'Read', 'ReadWrite')
  try {
    if ($stream.Length -gt $offset) { [void]$stream.Seek($offset, 'Begin') }
    return (New-Object IO.StreamReader($stream)).ReadToEnd()
  } finally { $stream.Dispose() }
}

# The focus poll of the tab-in windows (header comment, Tab-in windows).
Add-Type -Namespace Backspin -Name Foreground -MemberDefinition @'
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint processId);
'@

# The process id that owns the foreground window; 0 when no window has the focus.
function Get-ForegroundPid {
  $window = [Backspin.Foreground]::GetForegroundWindow()
  if ($window -eq [IntPtr]::Zero) { return 0 }
  [uint32]$owner = 0
  [void][Backspin.Foreground]::GetWindowThreadProcessId($window, [ref]$owner)
  return [int]$owner
}

# Polls the foreground until $capture exits and appends each tab-in of the measured game to
# `tabins.txt` (header comment, Tab-in windows); returns how many it saw.
function Watch-TabIns([Diagnostics.Process]$capture) {
  $file = Join-Path $OutDir 'tabins.txt'
  $ids = @($game.Id)
  $wasInFront = $ids -contains (Get-ForegroundPid)
  $polled = [Diagnostics.Stopwatch]::GetTimestamp()
  $seen = 0
  while (-not $capture.HasExited) {
    $isInFront = $ids -contains (Get-ForegroundPid)
    if ($isInFront -and -not $wasInFront) { Add-Content -LiteralPath $file -Value $polled; $seen++ }
    $wasInFront = $isInFront
    $polled = [Diagnostics.Stopwatch]::GetTimestamp()
    Start-Sleep -Milliseconds 10
  }
  return $seen
}

function Invoke-Capture([string]$name) {
  $csv = Join-Path $OutDir "$name.csv"
  Write-Host "  capturing $name for $Seconds s ..."
  $arguments = @('--process_name', $Process, '--timed', $Seconds, '--terminate_after_timed', '--output_file', "`"$csv`"",
    '--qpc_time', '--no_console_stats', '--session_name', 'BackspinGameImpact', '--stop_existing_session')
  $capture = Start-Process -FilePath $PresentMon -ArgumentList $arguments -NoNewWindow -PassThru `
    -RedirectStandardOutput (Join-Path $OutDir "$name.presentmon.txt")
  $null = $capture.Handle # keeps the exit code readable after the exit
  $tabIns = Watch-TabIns $capture
  $capture.WaitForExit()
  if ($capture.ExitCode -ne 0 -or -not (Test-Path -LiteralPath $csv)) { throw "PresentMon failed for $name (exit $($capture.ExitCode))" }
  if ($tabIns -gt 0) { Write-Host "    $tabIns tab-in(s) noted" }
  $m = Get-RunMetrics $csv
  if ($null -eq $m) { Write-Warning "$name has fewer than 100 usable frames: is $Process presenting in the foreground?" }
  else { Write-Host ('    {0} frames, avg {1:N2} fps, 1% low {2:N3} ms' -f $m.Frames, $m.AvgFps, $m.Low1Ms) }
}

# A 3 s probe proves the rights and the CSV column before the first long capture.
$probe = Join-Path $OutDir 'probe.csv'
& $PresentMon --process_name $Process --timed 3 --terminate_after_timed --output_file $probe --qpc_time --no_console_stats --session_name BackspinGameImpact --stop_existing_session | Out-Null
if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $probe)) { throw "The PresentMon probe failed (exit $LASTEXITCODE): rights or session problem." }
$probeRows = @(Import-Csv -LiteralPath $probe)
if ($probeRows.Count -eq 0) { throw "The probe saw no frames of $Process in 3 s: is the game running and presenting (not minimized)?" }
$probeNames = @($probeRows[0].PSObject.Properties.Name)
Write-Host ("Probe ok: column " + (Get-FrameColumn $probeNames $probe) + ", " + $probeRows.Count + " frames in 3 s.")
$qpcColumn = Get-QpcColumn $probeNames
if ($null -eq $qpcColumn) { Write-Warning "No QPC column in the probe, so no tab-in windows (columns: $($probeNames -join ', '))." }
else { Write-Host "Tab-in windows: column $qpcColumn." }
Remove-Item -LiteralPath $probe
$restart = $false
try {
  if ($runningRecorders.Count -gt 0) { Stop-ByPid $runningRecorders.Id; $restart = $true }
  for ($i = 1; $i -le $Runs; $i++) {
    Write-Host "Run pair $i of $Runs"
    Invoke-Capture ("without-{0:D2}" -f $i)

    $offset = Get-LogLength
    Start-Recorder
    if (Wait-Buffering $offset) { Write-Host '  recorder is buffering (its log says the pipeline runs)' }
    else { Write-Warning "The recorder's log showed no 'the pipeline runs for' within $PipelineWaitSeconds s; the run counts as 'with' only if the recorder buffers. Check the log." }
    Start-Sleep -Seconds $WarmupSeconds
    Invoke-Capture ("with-{0:D2}" -f $i)
    $issues = @((Get-RecorderLog $offset) -split "`r?`n" | Where-Object { $_ -match '\b(WARN|ERROR)\b' })
    Write-Host ("  recorder log during the run: {0} WARN/ERROR line(s)" -f $issues.Count)
    $issues | Select-Object -First 5 | ForEach-Object { Write-Host "    $($_.Substring(0, [Math]::Min(200, $_.Length)))" }
    Stop-Recorder
  }
} finally {
  Stop-Recorder
  if ($restart) { Start-Recorder; $script:startedPid = $null; Write-Host 'The recorder that ran before was started again (empty buffer).' }
}

Write-Host ''
Write-Summary $OutDir
