# Left-click at screen coordinates (physical pixels): -X 100 -Y 200
param([int]$X, [int]$Y)
Add-Type -TypeDefinition @"
using System; using System.Runtime.InteropServices;
public static class Mo {
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr c);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, uint d, UIntPtr e);
}
"@
[Mo]::SetProcessDpiAwarenessContext([IntPtr](-4)) | Out-Null
[Mo]::SetCursorPos($X, $Y) | Out-Null; Start-Sleep -Milliseconds 80
[Mo]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 40; [Mo]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
