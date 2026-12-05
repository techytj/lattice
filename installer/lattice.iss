; Lattice installer (Inno Setup 6). Built by tools/vm-build.sh.
; Per-user install: no admin prompt, lives in %LOCALAPPDATA%\Programs\Lattice.

#define AppName "Lattice"
#define AppVersion "0.3.1"
#define AppExe "lattice.exe"

[Setup]
AppId={{6F1C2A8E-5B7D-4E39-9C1A-4C4154544943}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=TechyTJ
DefaultDirName={localappdata}\Programs\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
OutputDir=..\dist
OutputBaseFilename=Lattice-Setup-{#AppVersion}
SetupIconFile=..\res\lattice.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
WizardStyle=modern
WizardSizePercent=110
Compression=lzma2/ultra
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
; A running copy is stopped by [Code] below.
CloseApplications=no
RestartApplications=no

[Tasks]
Name: "startup"; Description: "Start Lattice when I sign in to Windows"; GroupDescription: "Options:"
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Options:"; Flags: unchecked

[Files]
Source: "..\target\release\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\WebView2Loader.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\docs\README.txt"; DestDir: "{app}"; Flags: ignoreversion isreadme

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"; Parameters: "--settings"; Comment: "Automatic tiling for Windows"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Registry]
; Same value the tray menu's "Start with Windows" toggles.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Lattice"; ValueData: """{app}\{#AppExe}"""; Tasks: startup; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueName: "Lattice"; Flags: dontcreatekey uninsdeletevalue
Root: HKCU; Subkey: "Software\Lattice"; Flags: uninsdeletekey

[Run]
Filename: "{app}\{#AppExe}"; Parameters: "--settings"; Description: "Start Lattice and open Settings"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; Settings in %APPDATA%\Lattice are kept so a reinstall remembers them.
Type: files; Name: "{app}\*"

[Code]
// Stop a running copy before files are replaced or removed: ask it to quit,
// then force it if it's still there. (Restart Manager can't see a tray-only app.)
procedure StopLattice(Exe: String);
var
  Code: Integer;
begin
  if FileExists(Exe) then
    Exec(Exe, '--quit', '', SW_HIDE, ewNoWait, Code);  // never wait: an old build may not know --quit
  Sleep(800);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/im {#AppExe} /f', '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  StopLattice(ExpandConstant('{app}\{#AppExe}'));
  Result := '';
end;

function InitializeUninstall(): Boolean;
var
  Code: Integer;
begin
  StopLattice(ExpandConstant('{app}\{#AppExe}'));
  // "Run as administrator" + "Start with Windows" uses an elevated sign-in task,
  // which only an administrator can delete: ask once, and only if it's there.
  if Exec(ExpandConstant('{sys}\schtasks.exe'), '/Query /TN Lattice', '', SW_HIDE, ewWaitUntilTerminated, Code) and (Code = 0) then
    ShellExec('runas', ExpandConstant('{sys}\schtasks.exe'), '/Delete /TN Lattice /F', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Result := True;
end;
