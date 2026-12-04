# Send a window (found by title substring) a close or minimize: -Title Downloads -Do close|min|restore
param([string]$Title, [string]$Do)
Add-Type -TypeDefinition @"
using System; using System.Runtime.InteropServices;
public static class M {
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
}
"@
$line = Get-Content C:\lattice\test-out\_list.txt | ? { ($_ -split '\|')[2] -like "*$Title*" } | select -First 1
$h = [IntPtr][long](($line -split '\|')[0])
switch ($Do) { "close" { [M]::PostMessage($h, 0x10, 0, 0) | Out-Null } "min" { [M]::ShowWindow($h, 6) | Out-Null } "restore" { [M]::ShowWindow($h, 9) | Out-Null } }
