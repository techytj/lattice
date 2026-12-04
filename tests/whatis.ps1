param([long]$H)
Add-Type -TypeDefinition @"
using System; using System.Text; using System.Runtime.InteropServices;
public static class Q {
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
}
"@
$c = New-Object Text.StringBuilder 256; $t = New-Object Text.StringBuilder 256; $p = 0
[Q]::GetClassName([IntPtr]$H, $c, 256) | Out-Null; [Q]::GetWindowText([IntPtr]$H, $t, 256) | Out-Null
[Q]::GetWindowThreadProcessId([IntPtr]$H, [ref]$p) | Out-Null
"$H class=$c title=$t proc=$((Get-Process -Id $p).ProcessName)" | Set-Content C:\lattice\test-out\whatis.txt
