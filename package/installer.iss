; WinBelt installer (Inno Setup 6). Build with package\build-installer.ps1.
; Installs to C:\Program Files\WinBelt and adds WinBelt to Settings > Apps > Installed apps.
; The tray app adds the right-click package itself (WinBelt.msix next to winbelt.exe) once
; the certificate below is trusted.

#define AppVersion "0.1.0"

[Setup]
AppId={{6C1E4B8A-3F2D-4E7B-9A51-2B7D0C4E8F13}
AppName=WinBelt
AppVersion={#AppVersion}
AppPublisher=WinBelt
DefaultDirName={autopf}\WinBelt
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.22000
OutputDir=..\target
OutputBaseFilename=WinBelt-Setup
SetupIconFile=..\assets\winbelt.ico
UninstallDisplayIcon={app}\winbelt.exe
UninstallDisplayName=WinBelt
CloseApplications=force
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Tasks]
Name: autostart; Description: "Start WinBelt with Windows"
Name: colour; Description: "Keyboard colour by input language (Razer DeathStalker V2 only; installs a background service)"; Flags: unchecked

[Files]
Source: "..\target\release\winbelt.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\winbelt_menu.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\WinBelt.msix"; DestDir: "{app}"; Flags: ignoreversion
Source: "WinBelt.cer"; DestDir: "{app}"; Flags: ignoreversion

[Registry]
; One startup entry for the whole PC, so it works whoever gave the admin password. Each user's
; tray switch "Start with Windows" is honoured by --autostart (see src\settings.rs).
Root: HKLM; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "WinBelt"; ValueData: """{app}\winbelt.exe"" --autostart"; Tasks: autostart; Flags: uninsdeletevalue
Root: HKLM; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "WinBelt"; Tasks: not autostart; Flags: deletevalue

[Run]
; Close a running tray app so its files can be replaced, then trust the package certificate.
Filename: "{sys}\certutil.exe"; Parameters: "-f -addstore TrustedPeople ""{app}\WinBelt.cer"""; Flags: runhidden
; C:\ProgramData\WinBelt with safe permissions (logs, the keyboard-colour switch).
Filename: "{app}\winbelt.exe"; Parameters: "secure-data"; Flags: runhidden waituntilterminated
Filename: "{app}\winbelt.exe"; Parameters: "install-service --quiet --if-keyboard"; Tasks: colour; Flags: runhidden waituntilterminated
; Drop an older right-click package (same version number) so the tray app adds the new one.
Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -NonInteractive -Command ""Get-AppxPackage -Name WinBelt | Remove-AppxPackage"""; Flags: runhidden waituntilterminated runasoriginaluser
Filename: "{app}\winbelt.exe"; Description: "Start WinBelt now"; Flags: postinstall nowait runasoriginaluser

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM winbelt.exe /FI ""USERNAME ne SYSTEM"""; Flags: runhidden; RunOnceId: "StopTray"
Filename: "{app}\winbelt.exe"; Parameters: "uninstall-service --quiet"; Flags: runhidden waituntilterminated; RunOnceId: "Service"
Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -NonInteractive -Command ""Get-AppxPackage -AllUsers -Name WinBelt | Remove-AppxPackage -AllUsers"""; Flags: runhidden waituntilterminated; RunOnceId: "Package"
Filename: "{sys}\certutil.exe"; Parameters: "-delstore TrustedPeople WinBelt"; Flags: runhidden; RunOnceId: "Cert"
; Per-user leftovers, for every signed-in user (not just the admin who runs the uninstall):
; settings, a startup entry written by the tray switch, the classic right-click entries, and the
; key Windows leaves behind when the right-click package is removed.
Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -NonInteractive -Command ""Get-ChildItem Registry::HKEY_USERS | Where-Object {{ $_.PSChildName -match '^S-1-5-21-[0-9-]+$' } | ForEach-Object {{ $u = $_.PSPath; $w = $u + '\Software\Microsoft\Windows\CurrentVersion'; Remove-Item -LiteralPath ($u + '\Software\WinBelt') -Recurse -Force -ErrorAction SilentlyContinue; Remove-ItemProperty -LiteralPath ($w + '\Run') -Name WinBelt -ErrorAction SilentlyContinue; Remove-Item -LiteralPath ($w + '\BackgroundAccessApplications\WinBelt_yks4ekja6rkjr') -Recurse -Force -ErrorAction SilentlyContinue; foreach ($e in 'pdf','png','jpg','jpeg','jfif') {{ Remove-Item -LiteralPath ($u + '\Software\Classes\SystemFileAssociations\.' + $e + '\shell\WinBelt.Crop') -Recurse -Force -ErrorAction SilentlyContinue } }"""; Flags: runhidden waituntilterminated; RunOnceId: "UserSettings"

[UninstallDelete]
; Logs and the keyboard-colour state written at run time (runs after [UninstallRun]).
Type: filesandordirs; Name: "{commonappdata}\WinBelt"

[Code]
var ServiceWasInstalled: Boolean;

function ServiceExists(): Boolean;
var R: Integer;
begin
  Result := Exec(ExpandConstant('{sys}\sc.exe'), 'query WinBelt', '', SW_HIDE, ewWaitUntilTerminated, R) and (R = 0);
end;

procedure CurStepChanged(CurStep: TSetupStep);
var R: Integer;
begin
  if CurStep = ssInstall then
  begin
    // An update: stop the service (it keeps winbelt.exe open) and the user's tray app.
    ServiceWasInstalled := ServiceExists();
    if ServiceWasInstalled then
      Exec(ExpandConstant('{sys}\net.exe'), 'stop WinBelt', '', SW_HIDE, ewWaitUntilTerminated, R);
    Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM winbelt.exe /FI "USERNAME ne SYSTEM"', '', SW_HIDE, ewWaitUntilTerminated, R);
    Sleep(1000);
  end;
  // Always: with the task ticked but no keyboard connected, install-service does nothing.
  if (CurStep = ssPostInstall) and ServiceWasInstalled then
    Exec(ExpandConstant('{sys}\net.exe'), 'start WinBelt', '', SW_HIDE, ewWaitUntilTerminated, R);
  // Uninstalling from Settings already asks once (plus the admin prompt): skip the uninstaller's
  // own "Are you sure?" and "was removed" messages, keeping only its progress window.
  if CurStep = ssPostInstall then
    RegWriteStringValue(HKLM, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{6C1E4B8A-3F2D-4E7B-9A51-2B7D0C4E8F13}_is1',
      'UninstallString', '"' + ExpandConstant('{uninstallexe}') + '" /SILENT /SUPPRESSMSGBOXES /NORESTART');
end;
