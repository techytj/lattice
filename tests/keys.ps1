# Press a key combo with SendInput, e.g. -Combo "win,alt,J"  (names or hex VKs).
param([string]$Combo)
Add-Type -TypeDefinition @"
using System; using System.Runtime.InteropServices;
public static class K {
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
}
"@
$map = @{ win = 0x5B; alt = 0x12; shift = 0x10; ctrl = 0x11; enter = 0x0D; backslash = 0xDC; backspace = 0x08; tab = 0x09; backtick = 0xC0; left = 0x25; up = 0x26; right = 0x27; down = 0x28; equals = 0xBB; minus = 0xBD; esc = 0x1B }
$vks = $Combo.Split(",") | ForEach-Object { $k = $_.Trim().ToLower(); if ($map.ContainsKey($k)) { $map[$k] } elseif ($k.Length -eq 1) { [int][char]$k.ToUpper() } else { [Convert]::ToInt32($k, 16) } }
foreach ($v in $vks) { [K]::keybd_event([byte]$v, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 30 }
[array]::Reverse($vks)
foreach ($v in $vks) { [K]::keybd_event([byte]$v, 0, 2, [UIntPtr]::Zero); Start-Sleep -Milliseconds 30 }
