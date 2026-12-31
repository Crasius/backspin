# Captures the titled top-level window of a process to a PNG without activating it (rule ui,
# Acceptance). PrintWindow with PW_RENDERFULLCONTENT draws the window from its own surface, so the
# window may sit behind others; nothing here brings it forward, focuses it or sends it input. Behind
# others a window of winit's own comes first, visible, empty and without a title: it is never the one.
# Screenshots are for looking at next to the current screens; kittest stays the proof of behaviour, and the
# PNGs go to tmp/, never into the repository.
#
# Usage:
#   pwsh -NoProfile -File scripts/capture-window.ps1 -ProcessId <pid> [-Out tmp/shots/app.png]
#        [-ClientWidth 1440 -ClientHeight 932] [-NoResize] [-Crop Client|Page|Window]
#
#   -ClientWidth/-ClientHeight  resize the window first so its client area is this size in pixels
#                               (the reference size: 1440 by 932); -NoResize keeps the size it has. The
#                               resize moves no focus (SWP_NOACTIVATE, SWP_NOZORDER).
#   -Crop Client (default)      cuts away the window frame around the client area: the 8 px
#                               resize border at 100 % (more at higher scaling) that PrintWindow
#                               includes on the left, right and bottom. The page starts at the
#                               window's top, its head being the title bar, so this is
#                               the page as the design draws it.
#   -Crop Page                  also cuts the top 32 px (times the window's scale), where a caption
#                               strip stood in older builds; today that cuts the page head's top.
#   -Crop Window                keeps the whole window rect.
#
# Running the real app for a shot (never on the user's data, never with the recorder): a shot
# start (crates/bsp-app/src/shot.rs) keeps its settings, UI state, logs and caches under
# BSP_SHOT_DATA and reads clips from BSP_SHOT_CLIPS; it takes no single-instance marker, titles its
# window "Backspin (shot)", writes nothing next to a clip and never starts or reaches the
# recorder. From the repository root in PowerShell:
#
#   cargo build -p bsp-app            # under the resource guard (AGENTS.md, Commands)
#   $env:BSP_SHOT_DATA  = "$PWD\tmp\shot-data"
#   $env:BSP_SHOT_CLIPS = "$PWD\tmp\fixture-clips"
#   $app = Start-Process target\debug\backspin.exe -PassThru
#   Start-Sleep -Seconds 4            # the window and the library's first scan
#   pwsh -NoProfile -File scripts/capture-window.ps1 -ProcessId $app.Id -Out tmp\shots\app.png
#   Stop-Process -Id $app.Id
#
# Prints ok=<PrintWindow result>, the window's DPI and the window, client and saved sizes.
param(
    [Parameter(Mandatory)][int]$ProcessId,
    [string]$Out = (Join-Path (Get-Location) 'tmp\shots\app.png'),
    [int]$ClientWidth = 1440,
    [int]$ClientHeight = 932,
    [switch]$NoResize,
    [ValidateSet('Client', 'Page', 'Window')][string]$Crop = 'Client'
)
$ErrorActionPreference = 'Stop'
$folder = Split-Path -Parent $Out
if ($folder) { New-Item -ItemType Directory -Force -Path $folder | Out-Null }
Add-Type -ReferencedAssemblies System.Drawing.Common,System.Private.Windows.GdiPlus,System.Private.Windows.Core,System.Drawing.Primitives,System.Runtime.InteropServices,System.Threading.Thread,System.Runtime,netstandard @"
using System; using System.Drawing; using System.Drawing.Imaging; using System.Runtime.InteropServices;
public static class BspCapture {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int l, t, r, b; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int x, y; }
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll")] static extern int GetWindowThreadProcessId(IntPtr h, out int pid);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern int GetWindowTextLengthW(IntPtr h);
  [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr h, int c);
  [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr h, ref POINT p);
  [DllImport("user32.dll")] static extern bool AdjustWindowRectExForDpi(ref RECT r, uint style, bool menu, uint ex, uint dpi);
  [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] static extern int GetWindowLong(IntPtr h, int i);
  [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int hh, uint f);
  [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
  [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr c);
  const uint SWP_RESIZE_ONLY = 0x10 | 0x4 | 0x2; // NOACTIVATE | NOZORDER | NOMOVE
  const uint PW_RENDERFULLCONTENT = 2;
  const int CAPTION_STRIP = 32;
  public static IntPtr Find(int pid) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => { int p; GetWindowThreadProcessId(h, out p);
      if (p == pid && GetWindow(h, 4) == IntPtr.Zero && IsWindowVisible(h) && GetWindowTextLengthW(h) > 0) { found = h; return false; } return true; }, IntPtr.Zero);
    return found;
  }
  public static string Run(int pid, string path, int cw, int ch, bool resize, string crop) {
    SetProcessDpiAwarenessContext((IntPtr)(-4));
    IntPtr h = Find(pid); if (h == IntPtr.Zero) return "no window";
    uint dpi = GetDpiForWindow(h);
    if (resize) {
      RECT r = new RECT { l = 0, t = 0, r = cw, b = ch };
      AdjustWindowRectExForDpi(ref r, (uint)GetWindowLong(h, -16), false, (uint)GetWindowLong(h, -20), dpi);
      SetWindowPos(h, IntPtr.Zero, 0, 0, r.r - r.l, r.b - r.t, SWP_RESIZE_ONLY);
      System.Threading.Thread.Sleep(1500);
    }
    RECT c; GetClientRect(h, out c); RECT w; GetWindowRect(h, out w);
    POINT origin = new POINT { x = 0, y = 0 }; ClientToScreen(h, ref origin);
    int ww = w.r - w.l, wh = w.b - w.t;
    Rectangle keep = new Rectangle(0, 0, ww, wh);
    if (crop != "Window") {
      keep = new Rectangle(origin.x - w.l, origin.y - w.t, c.r - c.l, c.b - c.t);
      if (crop == "Page") {
        int strip = (int)Math.Round(CAPTION_STRIP * dpi / 96.0);
        keep = new Rectangle(keep.X, keep.Y + strip, keep.Width, keep.Height - strip);
      }
    }
    using (Bitmap whole = new Bitmap(ww, wh, PixelFormat.Format32bppArgb)) {
      bool ok;
      using (Graphics g = Graphics.FromImage(whole)) {
        IntPtr dc = g.GetHdc(); ok = PrintWindow(h, dc, PW_RENDERFULLCONTENT); g.ReleaseHdc(dc);
      }
      using (Bitmap part = whole.Clone(keep, PixelFormat.Format32bppArgb)) {
        part.Save(path, ImageFormat.Png);
      }
      return "ok=" + ok + " dpi=" + dpi + " window=" + ww + "x" + wh + " client=" + (c.r - c.l) + "x" + (c.b - c.t) + " saved=" + keep.Width + "x" + keep.Height;
    }
  }
}
"@
Write-Output ([BspCapture]::Run($ProcessId, $Out, $ClientWidth, $ClientHeight, -not $NoResize, $Crop))
