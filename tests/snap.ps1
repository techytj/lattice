# Dump visible app windows (visible-frame rects) to JSON and take a screenshot.
param([string]$Name = "snap")
$ErrorActionPreference = "Stop"
Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @"
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public static class W {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc f, IntPtr l);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern int GetWindowLong(IntPtr h, int i);
  [DllImport("user32.dll")] public static extern IntPtr GetWindow(IntPtr h, uint c);
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr c);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr h, int a, out RECT r, int s);
  [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr h, int a, out int v, int s);
  public static List<string> List() {
    var o = new List<string>();
    EnumWindows((h, l) => {
      if (!IsWindowVisible(h) || GetWindow(h, 4) != IntPtr.Zero) return true;
      int ex = GetWindowLong(h, -20); if ((ex & 0x80) != 0) return true;
      int cl; DwmGetWindowAttribute(h, 14, out cl, 4); if (cl != 0) return true;
      var t = new StringBuilder(256); GetWindowText(h, t, 256); if (t.Length == 0) return true;
      var c = new StringBuilder(256); GetClassName(h, c, 256);
      RECT r; DwmGetWindowAttribute(h, 9, out r, 16);
      o.Add(String.Format("{0}|{1}|{2}|{3},{4},{5},{6}|{7}", h, c, t, r.L, r.T, r.R - r.L, r.B - r.T, IsIconic(h) ? "min" : ""));
      return true; }, IntPtr.Zero);
    return o;
  }
}
"@
[W]::SetProcessDpiAwarenessContext([IntPtr](-4)) | Out-Null
$out = "C:\lattice\test-out"; New-Item -ItemType Directory -Force $out | Out-Null
$lines = @("FOREGROUND|$([W]::GetForegroundWindow())") + [W]::List()
$lines | Set-Content "$out\$Name.txt" -Encoding utf8
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$b = [System.Windows.Forms.SystemInformation]::VirtualScreen
$bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
$g = [System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen($b.Left, $b.Top, 0, 0, $bmp.Size)
$bmp.Save("$out\$Name.png", [System.Drawing.Imaging.ImageFormat]::Png)
