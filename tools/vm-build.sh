#!/usr/bin/env bash
# Build Lattice on the Windows VM (and the installer, if Inno Setup is there).
#   tools/vm-build.sh          release build + installer
#   tools/vm-build.sh test     run unit tests on Windows
set -euo pipefail
cd "$(dirname "$0")/.."
# Machine-specific values live in tools/local.env (git-ignored):
#   LATTICE_VM=user@windows-host   LATTICE_MINGW='C:\path\to\mingw64\bin' (gnu toolchain only)
[ -f "$(dirname "$0")/local.env" ] && . "$(dirname "$0")/local.env"
VM="${LATTICE_VM:?set LATTICE_VM in tools/local.env}"
MINGW="${LATTICE_MINGW:-}"
ENV="set PATH=%USERPROFILE%\.cargo\bin;$MINGW;%PATH%"

ssh -o BatchMode=yes "$VM" "if not exist C:\lattice mkdir C:\lattice"
tar -czf - Cargo.toml build.rs src ui res installer docs tests $( [ -f Cargo.lock ] && echo Cargo.lock ) \
  | ssh -o BatchMode=yes "$VM" "tar -xzf - -C C:/lattice"

if [[ "${1:-}" == test ]]; then
  ssh -o BatchMode=yes "$VM" "$ENV && cd /d C:\lattice && cargo test --release 2>&1"
  exit
fi
ssh -o BatchMode=yes "$VM" "taskkill /im lattice.exe /f >nul 2>&1" || true
LOG=$(mktemp)
if ssh -o BatchMode=yes "$VM" "$ENV && cd /d C:\lattice && cargo build --release 2>&1" > "$LOG" ; then
  grep -vE '^\s+(Compiling|Downloaded|Downloading)' "$LOG" || true; echo "BUILD OK"; rm -f "$LOG"
else
  grep -vE '^\s+(Compiling|Downloaded|Downloading)' "$LOG"; echo "BUILD FAILED"; rm -f "$LOG"; exit 1
fi
scp -q "$VM:C:/lattice/Cargo.lock" Cargo.lock 2>/dev/null || true
# The Settings window needs Microsoft's WebView2 loader next to lattice.exe.
ssh -o BatchMode=yes "$VM" "powershell -NoProfile -ExecutionPolicy Bypass -File C:\lattice\installer\copy-loader.ps1"

ISCC='"%LOCALAPPDATA%\Programs\Inno Setup 6\ISCC.exe"'
if ssh -o BatchMode=yes "$VM" "if exist $ISCC (exit 0) else (exit 1)"; then
  ssh -o BatchMode=yes "$VM" "cd /d C:\lattice && $ISCC /Q installer\lattice.iss" && echo "INSTALLER OK"
  mkdir -p dist
  scp -q "$VM:C:/lattice/dist/*.exe" dist/
  ls -la dist
else
  echo "(Inno Setup not found on the VM; skipped the installer)"
fi
