# Starts GUI apps without taking the user's foreground window (ship step, rule `rust`):
#   pwsh -NoProfile -File scripts/start-background.ps1 [-Exe 'dist/Backspin Recorder.exe']
#   & scripts/start-background.ps1 -Exe 'dist/Backspin Recorder.exe', 'dist/Backspin.exe'   # from PowerShell
# -Exe defaults to 'dist/Backspin.exe'; any other executable works the same way. Several executables
# (an array, which `pwsh -File` cannot pass) start one after the other, in the order given, under one
# watch: the ship starts the recorder and the app in one call, so it pays the C# below and the watch
# once (4.8 s a call through `pwsh -File` with the 4 s watch). Below, "the started app" is any of them,
# and the summary line names their process ids as `started=<pid>,<pid>`.
# Start-Process activates the new window; a start with STARTUPINFO.wShowWindow = SW_SHOWNOACTIVATE (4)
# does not. Use 7 (SW_SHOWMINNOACTIVE) to start minimized. Prints whether focus moved to the new process.
# Passes `--background` by default (-Arguments overrides it): the app is expected to open its window
# without activating it and behind the foreground window, since winit would activate it despite
# wShowWindow, so a click meant for that window cannot land on the new one and activate it.
# The start goes through WMI (Win32_Process.Create, -Show as Win32_ProcessStartup.ShowWindow), so the
# WMI provider host creates the process, not the caller: an agent's shell runs in its session's job,
# and every process it starts ends with that session.
# CREATE_BREAKAWAY_FROM_JOB does not help there: an agent harness's job can forbid breakaway
# (the start then fails with ERROR_ACCESS_DENIED). A WMI start is in no job,
# runs in the caller's session on WinSta0\Default at the normal priority class and medium integrity,
# as an Explorer start does (measured; a child of the agent's shell got below-normal), and
# gets the user's own environment from the registry, not the caller's: an agent's shell carries
# NO_COLOR, session markers and tokens that would reach the app and every terminal and CLI it opens.
# A started process that is still in a job fails the start; the summary line reports `in_job=`.
# Any failure to start ends the script with exit 1.
# This script is a developer probe, never shipped: the hooks below watch the user's desktop for the
# few seconds of the start. The app itself never hooks input (rule `anticheat`, AC-03).
# For -WatchMs after the start, a WinEvent hook records every foreground change with the process that
# got it, and whether the window that held the foreground was shown, hidden, minimized or destroyed
# just before: Windows then hands the foreground to the next window in the z-order (often the new
# one) without anyone asking, which tells that apart from a program taking it. It also records when
# a top-level window of the started app is shown, hidden, minimized or destroyed (`app-<what>`), so
# the app's own sequence (a show that activates, a hide, the first show) reads in order. Output: the
# summary line (`stole_focus=...`), then one `events=[...]` line, each event as
# `<ms>ms:<what>:<process>`; a foreground event and an `app-` event add the window (`class`, for the
# started app its `title`, `visible`, `top`: no owner, no parent, `zoomed`, `cloaked` by DWM, `size`
# in physical pixels) and `by=`, the process of the thread that raised the event. The hooks run out
# of context: an event arrives a few to some tens of milliseconds after it happened, and the window's
# state is read when it arrives, so two events close together can show the state after both.
# A low-level mouse hook records every button press as `<ms>ms:press:<process>(...)`: the process of
# the top-level window under the pointer, `injected=1` for input a program synthesized (SendInput,
# LLMHF_INJECTED) rather than the user's mouse, and `over_foreground=1` when the press landed inside
# the rectangle of the window holding the foreground, so the window it hit covered that window there.
# No position is logged. Each foreground change to the started app gets a cause in `causes=[...]`:
# `click` (the user pressed on the app's window where the foreground window does not cover it),
# `taskbar` (the user pressed on the taskbar), `click-over-foreground` (the app's window lay on top
# of the foreground window and caught a press meant for it), `injected-click`, or `self` (no press
# before it). `stole_focus=True` when any change has one of the last three: the user's own clicks
# are no steal.
# Then the app's start diagnosis, when it logs one: the lines of its log (-Log) written since the
# start that carry `::start_trace:` are printed as `app: ...`. Their times count from the app's own
# start; `started_at` is the wall clock at the start, the log lines carry theirs.
param([string[]]$Exe = (Join-Path $PSScriptRoot '..\dist\Backspin.exe'), [int]$Show = 4,
  [string]$Arguments = '--background', [int]$WatchMs = 4000,
  [string]$Log = (Join-Path $env:LOCALAPPDATA 'Backspin\logs\backspin.log'))
$ErrorActionPreference = 'Stop'
Add-Type @"
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;
public static class BgStart {
  [StructLayout(LayoutKind.Sequential)]
  public struct MSG { public IntPtr h; public uint m; public IntPtr w, l; public uint t; public int x, y; }
  [StructLayout(LayoutKind.Sequential)]
  public struct POINT { public int x, y; }
  [StructLayout(LayoutKind.Sequential)]
  public struct RECT { public int l, t, r, b; }
  [StructLayout(LayoutKind.Sequential)]
  public struct MOUSELL { public POINT pt; public uint data, flags, time; public IntPtr extra; }
  public delegate void WinEventProc(IntPtr hook, uint ev, IntPtr hwnd, int idObject, int idChild, uint thread, uint time);
  public delegate IntPtr MouseProc(int code, IntPtr wparam, ref MOUSELL info);
  const int PROCESS_QUERY_LIMITED_INFORMATION = 0x1000;
  const uint EVENT_SYSTEM_FOREGROUND = 0x0003, EVENT_SYSTEM_MINIMIZESTART = 0x0016;
  // One hook covers DESTROY to HIDE, SHOW between them included.
  const uint EVENT_OBJECT_DESTROY = 0x8001, EVENT_OBJECT_SHOW = 0x8002, EVENT_OBJECT_HIDE = 0x8003, WINEVENT_OUTOFCONTEXT = 0;
  const uint DWMWA_CLOAKED = 14;
  const int WH_MOUSE_LL = 14, WM_LBUTTONDOWN = 0x0201, WM_RBUTTONDOWN = 0x0204, WM_MBUTTONDOWN = 0x0207;
  const uint LLMHF_INJECTED = 1, GA_ROOT = 2;
  // How long before a foreground change a press counts as its cause; our own budget, well above
  // the 1 to 25 ms between the press and the activation in the traced starts.
  const long PRESS_CAUSES_MS = 1000;
  [DllImport("kernel32.dll", SetLastError=true)] static extern IntPtr OpenProcess(int access, bool inherit, int pid);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
  [DllImport("kernel32.dll", SetLastError=true)] static extern bool IsProcessInJob(IntPtr process, IntPtr job, out bool result);
  // Whether any started process is in a job.
  public static bool StartedInJob;
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern int GetWindowThreadProcessId(IntPtr h, out int pid);
  [DllImport("user32.dll")] static extern IntPtr SetWinEventHook(uint min, uint max, IntPtr module, WinEventProc proc, uint pid, uint thread, uint flags);
  [DllImport("user32.dll")] static extern bool UnhookWinEvent(IntPtr hook);
  [DllImport("user32.dll")] static extern uint MsgWaitForMultipleObjects(uint count, IntPtr[] handles, bool all, uint ms, uint mask);
  [DllImport("user32.dll")] static extern bool PeekMessageW(out MSG m, IntPtr h, uint min, uint max, uint remove);
  [DllImport("user32.dll")] static extern bool TranslateMessage(ref MSG m);
  [DllImport("user32.dll")] static extern IntPtr DispatchMessageW(ref MSG m);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassNameW(IntPtr h, StringBuilder name, int max);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr h, uint cmd);
  [DllImport("user32.dll")] static extern IntPtr GetParent(IntPtr h);
  [DllImport("kernel32.dll")] static extern IntPtr OpenThread(int access, bool inherit, uint tid);
  [DllImport("kernel32.dll")] static extern int GetProcessIdOfThread(IntPtr thread);
  [DllImport("user32.dll")] static extern IntPtr SetWindowsHookExW(int id, MouseProc proc, IntPtr module, uint thread);
  [DllImport("user32.dll")] static extern bool UnhookWindowsHookEx(IntPtr hook);
  [DllImport("user32.dll")] static extern IntPtr CallNextHookEx(IntPtr hook, int code, IntPtr wparam, ref MOUSELL info);
  [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(POINT pt);
  [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr h, uint flags);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] static extern bool IsZoomed(IntPtr h);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowTextW(IntPtr h, StringBuilder text, int max);
  [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, uint attribute, out int value, int size);

  public static List<string> Changes = new List<string>();
  public static List<string> Events = new List<string>();
  public static List<string> Causes = new List<string>();
  public static bool Stole;
  // The started processes, each added once it is started; foreground changes to them get a cause.
  public static HashSet<int> StartedPids = new HashSet<int>();
  static bool IsStarted(int pid) { return pid != 0 && StartedPids.Contains(pid); }
  static IntPtr mouseHook;
  // The last press: when, on which process, and how (see the header).
  static long pressAt = -1;
  static int pressPid;
  static bool pressInjected, pressOverForeground, pressOnTaskbar;
  static Stopwatch clock;
  static IntPtr holder;
  // Named when it takes the foreground: a destroyed window no longer names its process.
  static string holderName;
  // The started app's top-level windows seen so far: a destroyed one no longer names its process.
  static HashSet<IntPtr> appWindows = new HashSet<IntPtr>();
  // Kept in a field: the hook calls it after Watch has returned into the message loop.
  static WinEventProc callback = OnEvent;
  static MouseProc mouseCallback = OnMouse;

  // Whether the started process `pid` is in a job (header); a process that cannot be asked counts as in one.
  public static bool InJob(int pid) {
    IntPtr h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid);
    if (h == IntPtr.Zero) return true;
    try {
      bool inJob;
      bool result = !IsProcessInJob(h, IntPtr.Zero, out inJob) || inJob;
      StartedInJob |= result;
      return result;
    } finally { CloseHandle(h); }
  }

  public static int PidOf(IntPtr window) { int p; GetWindowThreadProcessId(window, out p); return p; }
  public static int ForegroundPid() { return PidOf(GetForegroundWindow()); }

  public static string NameOf(int pid) {
    if (pid == 0) return "none";
    try { return Process.GetProcessById(pid).ProcessName; } catch (ArgumentException) { return "pid" + pid; }
  }

  // Hooks are set before the start, so nothing between the start and the first event is missed.
  public static void Hook(out IntPtr[] hooks) {
    clock = Stopwatch.StartNew();
    holder = GetForegroundWindow();
    holderName = NameOf(PidOf(holder));
    hooks = new IntPtr[] {
      SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, IntPtr.Zero, callback, 0, 0, WINEVENT_OUTOFCONTEXT),
      SetWinEventHook(EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZESTART, IntPtr.Zero, callback, 0, 0, WINEVENT_OUTOFCONTEXT),
      SetWinEventHook(EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, IntPtr.Zero, callback, 0, 0, WINEVENT_OUTOFCONTEXT),
    };
    mouseHook = SetWindowsHookExW(WH_MOUSE_LL, mouseCallback, IntPtr.Zero, 0);
  }

  // Pumps this thread's messages (the hook's events arrive through them) until `ms` have passed.
  public static void Watch(IntPtr[] hooks, long ms) {
    while (clock.ElapsedMilliseconds < ms) {
      MsgWaitForMultipleObjects(0, null, false, (uint)Math.Max(1, ms - clock.ElapsedMilliseconds), 0x04FF);
      MSG m;
      while (PeekMessageW(out m, IntPtr.Zero, 0, 0, 1)) { TranslateMessage(ref m); DispatchMessageW(ref m); }
    }
    foreach (var hook in hooks) if (hook != IntPtr.Zero) UnhookWinEvent(hook);
    if (mouseHook != IntPtr.Zero) UnhookWindowsHookEx(mouseHook);
  }

  // A button press anywhere: which top-level window it hits and whether that window covered the
  // foreground window at that spot. Runs before the press reaches any window, so `holder` is still
  // the window that held the foreground.
  static IntPtr OnMouse(int code, IntPtr wparam, ref MOUSELL info) {
    int message = (int)wparam;
    if (code >= 0 && (message == WM_LBUTTONDOWN || message == WM_RBUTTONDOWN || message == WM_MBUTTONDOWN)) {
      IntPtr hit = GetAncestor(WindowFromPoint(info.pt), GA_ROOT);
      RECT r;
      bool overForeground = hit != holder && holder != IntPtr.Zero && IsWindowVisible(holder) && !IsIconic(holder)
        && GetWindowRect(holder, out r) && info.pt.x >= r.l && info.pt.x < r.r && info.pt.y >= r.t && info.pt.y < r.b;
      var cls = new StringBuilder(64);
      GetClassNameW(hit, cls, cls.Capacity);
      pressAt = clock.ElapsedMilliseconds;
      pressPid = PidOf(hit);
      pressInjected = (info.flags & LLMHF_INJECTED) != 0;
      pressOverForeground = overForeground;
      pressOnTaskbar = cls.ToString() == "Shell_TrayWnd" || cls.ToString() == "Shell_SecondaryTrayWnd";
      Events.Add(pressAt + "ms:press:" + NameOf(pressPid) + "(injected=" + (pressInjected ? 1 : 0) + ",over_foreground=" + (overForeground ? 1 : 0) + ")");
    }
    return CallNextHookEx(IntPtr.Zero, code, wparam, ref info);
  }

  // Why the foreground went to the started app (see the header).
  static string CauseOf(long at) {
    if (pressAt < 0 || at - pressAt > PRESS_CAUSES_MS) return "self";
    if (pressInjected) return "injected-click";
    if (IsStarted(pressPid)) return pressOverForeground ? "click-over-foreground" : "click";
    return pressOnTaskbar ? "taskbar" : "self";
  }

  static bool IsTop(IntPtr hwnd) { return GetWindow(hwnd, 4) == IntPtr.Zero && GetParent(hwnd) == IntPtr.Zero; }

  // A window as the event names it (see the header): its class, the started app's title, whether
  // it is visible, top-level, maximized and cloaked, its size, and the process of the thread that
  // raised the event. Other programs' titles stay out: a browser's names the user's page.
  static string Describe(IntPtr hwnd, uint thread) {
    var cls = new StringBuilder(256);
    GetClassNameW(hwnd, cls, cls.Capacity);
    string title = "";
    if (IsStarted(PidOf(hwnd))) {
      var text = new StringBuilder(256);
      GetWindowTextW(hwnd, text, text.Capacity);
      title = ",title=" + text.ToString().Replace(' ', '_');
    }
    int cloaked;
    bool isCloaked = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, out cloaked, 4) == 0 && cloaked != 0;
    RECT r;
    string size = GetWindowRect(hwnd, out r) ? (r.r - r.l) + "x" + (r.b - r.t) : "?";
    int by = 0;
    IntPtr t = OpenThread(0x0800, false, thread);
    if (t != IntPtr.Zero) { by = GetProcessIdOfThread(t); CloseHandle(t); }
    return "(class=" + cls.ToString().Replace(' ', '_') + title + ",visible=" + (IsWindowVisible(hwnd) ? 1 : 0) + ",top=" + (IsTop(hwnd) ? 1 : 0)
      + ",zoomed=" + (IsZoomed(hwnd) ? 1 : 0) + ",cloaked=" + (isCloaked ? 1 : 0) + ",size=" + size + ",by=" + NameOf(by) + "/" + thread + ")";
  }

  static void OnEvent(IntPtr hook, uint ev, IntPtr hwnd, int idObject, int idChild, uint thread, uint time) {
    long at = clock.ElapsedMilliseconds;
    if (ev == EVENT_SYSTEM_FOREGROUND) {
      int pid = PidOf(hwnd);
      string name = NameOf(pid);
      Changes.Add(at + "ms:" + name);
      if (IsStarted(pid)) {
        string cause = CauseOf(at);
        Causes.Add(at + "ms:" + cause);
        if (cause != "click" && cause != "taskbar") Stole = true;
      }
      Events.Add(at + "ms:foreground:" + name + Describe(hwnd, thread));
      holder = hwnd;
      holderName = name;
      return;
    }
    // Only whole windows, not their children's parts.
    if (idObject != 0 || idChild != 0) return;
    string what = ev == EVENT_SYSTEM_MINIMIZESTART ? "minimized" : ev == EVENT_OBJECT_HIDE ? "hidden" : ev == EVENT_OBJECT_SHOW ? "shown" : "destroyed";
    if (hwnd == holder) {
      Events.Add(at + "ms:holder-" + what + ":" + holderName);
      return;
    }
    // The started app's own top-level windows; a destroyed one is known only from before.
    bool isApp = ev == EVENT_OBJECT_DESTROY ? appWindows.Contains(hwnd) : IsStarted(PidOf(hwnd)) && IsTop(hwnd);
    if (!isApp) return;
    appWindows.Add(hwnd);
    Events.Add(at + "ms:app-" + what + (ev == EVENT_OBJECT_DESTROY ? "" : Describe(hwnd, thread)));
  }
}
"@
# Starts $exe through WMI (header) and returns its process id; throws when WMI refuses or the process
# landed in a job.
function Start-Outside([string]$exe) {
  $startup = New-CimInstance -ClientOnly -ClassName Win32_ProcessStartup -Property @{ ShowWindow = [uint16]$Show }
  $r = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{
    CommandLine = "`"$exe`" $Arguments"; CurrentDirectory = (Split-Path $exe); ProcessStartupInformation = $startup }
  if ($r.ReturnValue -ne 0) { throw "Win32_Process.Create refused $exe (return value $($r.ReturnValue))" }
  $id = [int]$r.ProcessId
  if ([BgStart]::InJob($id)) { throw "$exe (pid $id) started inside a job and would end with it" }
  $id
}
$full = @($Exe | ForEach-Object { (Resolve-Path $_).Path })
$before = [BgStart]::ForegroundPid()
$beforeName = [BgStart]::NameOf($before)
$logStart = if (Test-Path $Log) { (Get-Item $Log).Length } else { 0 }
$startedAt = (Get-Date).ToUniversalTime().ToString('o')
$hooks = $null
[BgStart]::Hook([ref]$hooks)
try {
  $started = @(foreach ($f in $full) {
    $id = Start-Outside $f
    [void][BgStart]::StartedPids.Add($id)
    $id
  })
} catch {
  # The ship calls this script in its own process: never leave the hooks set behind a failure.
  [BgStart]::Watch($hooks, 0)
  throw
}
[BgStart]::Watch($hooks, $WatchMs)
$after = [BgStart]::ForegroundPid()
"started=$($started -join ',') foreground_before=$before ($beforeName) foreground_after=$after ($([BgStart]::NameOf($after))) changes=[$([BgStart]::Changes -join ' ')] args='$Arguments' started_at=$startedAt causes=[$([BgStart]::Causes -join ' ')] stole_focus=$([BgStart]::Stole) in_job=$([BgStart]::StartedInJob)"
"events=[$([BgStart]::Events -join ' ')]"
# The app's log lines written since the start (its writer thread appends them within milliseconds).
if (Test-Path $Log) {
  $stream = [System.IO.File]::Open($Log, 'Open', 'Read', 'ReadWrite')
  try {
    if ($stream.Length -ge $logStart) { [void]$stream.Seek($logStart, 'Begin') }
    $text = (New-Object System.IO.StreamReader($stream)).ReadToEnd()
  } finally { $stream.Dispose() }
  $text -split "`n" | Where-Object { $_ -match '::start_trace:' } | ForEach-Object { "app: " + $_.Trim() }
} else { "app: no log at $Log" }
