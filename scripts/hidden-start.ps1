# The background-start check (rule `crates`, Ship): runs an executable on a desktop of its own, so no
# window reaches the user's desktop, started the way the ship starts the app (STARTF_USESHOWWINDOW,
# SW_SHOWNOACTIVATE), and reports whether any of its windows was ever activated. A thread on that
# desktop reads every app thread's active window (GetGUIThreadInfo.hwndActive).
# Windows sets it for every in-thread activation request (ShowWindow with an activating command,
# SetWindowPos without SWP_NOACTIVATE, SetActiveWindow). It does
# not catch SetForegroundWindow reliably: a probe calling it after a non-activating show reported
# activated=True in 3 of 5 runs and False in 2, depending on the foreground
# lock of the session. Nor does it see activations from outside the app (other programs, the
# system handing on the foreground); `scripts/start-background.ps1` records those at the ship.
# An app that logs its start diagnosis to `foreground-start.log` next to the executable (lines with
# `::start_trace:`, `activation=true` for an activation) gets those lines printed as `app: ...` and
# counted (`trace_activations=`), which catches `SetForegroundWindow` too. Without such a log, pass
# -NoTrace; otherwise a missing trace fails the check, since the count would prove nothing.
# Prints `activated=False trace_activations=0` and exits 0 when the window was never activated.
#   pwsh -NoProfile -File scripts/hidden-start.ps1 [-Exe 'dist/Backspin.exe'] [-Arguments '--background']
# A test binary works the same way: -Exe target/debug/deps/<test>-<hash>.exe -Arguments '--ignored --exact <test> --test-threads=1'.
param([string]$Exe = (Join-Path $PSScriptRoot '..\dist\Backspin.exe'),
  [string]$Arguments = '--background',
  [int]$Show = 4, [int]$WaitMs = 40000, [switch]$NoTrace)
Add-Type @"
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Threading;
public static class HiddenStart {
  [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)]
  public struct SI { public int cb; public string r; public string d; public string t; public int x,y,xs,ys,xc,yc,fa,flags; public short show; public short r2; public IntPtr r3,i,o,e; }
  [StructLayout(LayoutKind.Sequential)]
  public struct PI { public IntPtr hp, ht; public int pid, tid; }
  [StructLayout(LayoutKind.Sequential)]
  public struct RECT { public int l, t, r, b; }
  [StructLayout(LayoutKind.Sequential)]
  public struct GTI { public int cb, flags; public IntPtr active, focus, capture, menuOwner, moveSize, caret; public RECT caretRect; }
  [DllImport("user32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
  public static extern IntPtr CreateDesktopW(string name, IntPtr d, IntPtr dm, int flags, uint access, IntPtr sa);
  [DllImport("user32.dll")] public static extern bool CloseDesktop(IntPtr h);
  [DllImport("user32.dll", SetLastError=true)] public static extern bool SetThreadDesktop(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetGUIThreadInfo(int tid, ref GTI info);
  [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
  public static extern bool CreateProcessW(string app, string cmd, IntPtr pa, IntPtr ta, bool inherit, int flags, IntPtr env, string dir, ref SI si, out PI pi);
  [DllImport("kernel32.dll")] public static extern uint WaitForSingleObject(IntPtr h, uint ms);
  [DllImport("kernel32.dll")] public static extern bool GetExitCodeProcess(IntPtr h, out uint code);
  [DllImport("kernel32.dll")] public static extern bool TerminateProcess(IntPtr h, uint code);
  [DllImport("kernel32.dll")] public static extern bool CloseHandle(IntPtr h);
  public static string Run(string exe, string args, short show, uint waitMs) {
    string name = "hidden-" + Guid.NewGuid().ToString("N");
    IntPtr desk = CreateDesktopW(name, IntPtr.Zero, IntPtr.Zero, 0, 0x10000000u, IntPtr.Zero);
    if (desk == IntPtr.Zero) throw new System.ComponentModel.Win32Exception();
    try {
      var si = new SI(); si.cb = Marshal.SizeOf(si); si.d = "WinSta0\\" + name; si.flags = 1; si.show = show;
      PI pi;
      if (!CreateProcessW(exe, "\"" + exe + "\" " + args, IntPtr.Zero, IntPtr.Zero, false, 0, IntPtr.Zero, System.IO.Path.GetDirectoryName(exe), ref si, out pi)) throw new System.ComponentModel.Win32Exception();
      var clock = Stopwatch.StartNew();
      long activatedMs = -1; bool watching = false;
      var watcher = new Thread(() => {
        watching = SetThreadDesktop(desk);
        while (watching && WaitForSingleObject(pi.hp, 20) != 0) {
          try {
            foreach (ProcessThread t in Process.GetProcessById(pi.pid).Threads) {
              var info = new GTI(); info.cb = Marshal.SizeOf(info);
              if (GetGUIThreadInfo(t.Id, ref info) && info.active != IntPtr.Zero && activatedMs < 0) activatedMs = clock.ElapsedMilliseconds;
            }
          } catch (ArgumentException) { break; }
        }
      });
      watcher.Start();
      uint waited = WaitForSingleObject(pi.hp, waitMs);
      if (waited != 0) TerminateProcess(pi.hp, 1);
      watcher.Join();
      uint code; GetExitCodeProcess(pi.hp, out code);
      CloseHandle(pi.hp); CloseHandle(pi.ht);
      return "exited=" + (waited == 0) + " exit_code=" + code + " watched=" + watching + " activated=" + (activatedMs >= 0) + (activatedMs >= 0 ? " after_ms=" + activatedMs : "");
    } finally { CloseDesktop(desk); }
  }
}
"@
$full = (Resolve-Path $Exe).Path
$result = [HiddenStart]::Run($full, $Arguments, [int16]$Show, [uint32]$WaitMs)
$trace = @(Get-Content -ErrorAction SilentlyContinue (Join-Path (Split-Path $full) 'foreground-start.log') | Where-Object { $_ -match '::start_trace:' })
$activations = @($trace | Where-Object { $_ -match 'activation=true' }).Count
$trace | ForEach-Object { "app: " + $_.Trim() }
"$result trace_lines=$($trace.Count) trace_activations=$activations"
# A test binary exits by itself and must exit 0; an app still running after -WaitMs was ended by
# this script, and only its activation counts.
if ($result -notmatch 'watched=True activated=False') { exit 1 }
if ($result -match '^exited=True' -and $result -notmatch 'exit_code=0 ') { exit 1 }
# No trace at all means the diagnosis did not run, so the activation count proves nothing.
if ($activations -ne 0 -or ($trace.Count -eq 0 -and -not $NoTrace)) { exit 1 }
exit 0
