# Put Microsoft's WebView2 loader (built by webview2-com-sys) next to lattice.exe.
$src = Get-ChildItem "$PSScriptRoot\..\target\release\build" -Recurse -Filter WebView2Loader.dll |
  Where-Object FullName -like '*\x64\*' | Select-Object -First 1
if (-not $src) { Write-Error "WebView2Loader.dll not found"; exit 1 }
Copy-Item $src.FullName "$PSScriptRoot\..\target\release\" -Force
