#!/usr/bin/env bash
# Run a command inside the logged-in desktop session on the VM (not the SSH session),
# so it can see and move real windows. Waits for it to finish.
#   tools/vm-run.sh 'powershell -File C:\lattice\tests\snap.ps1 -Name start'
set -euo pipefail
# Machine-specific values live in tools/local.env (git-ignored):
#   LATTICE_VM=user@windows-host   LATTICE_MINGW='C:\path\to\mingw64\bin' (gnu toolchain only)
[ -f "$(dirname "$0")/local.env" ] && . "$(dirname "$0")/local.env"
VM="${LATTICE_VM:?set LATTICE_VM in tools/local.env}"
CMD="$1"
printf '@echo off\r\n%s\r\necho done> C:\\lattice\\test-out\\.done\r\n' "$CMD" \
  | ssh -o BatchMode=yes "$VM" "(if not exist C:\lattice\test-out mkdir C:\lattice\test-out) & del /q C:\lattice\test-out\.done 2>nul & powershell -NoProfile -Command \"\$input | Set-Content -Encoding ascii C:\lattice\step.cmd\""
ssh -o BatchMode=yes "$VM" "schtasks /query /tn LatticeStep >nul 2>&1 || schtasks /create /tn LatticeStep /tr \"conhost.exe --headless C:\lattice\step.cmd\" /sc once /st 00:00 /it /f >nul 2>&1"
ssh -o BatchMode=yes "$VM" "schtasks /run /tn LatticeStep >nul"
for _ in $(seq 1 180); do
  ssh -o BatchMode=yes "$VM" "if exist C:\lattice\test-out\.done (exit 0) else (exit 1)" && exit 0
  sleep 1
done
echo "step timed out" >&2; exit 1
