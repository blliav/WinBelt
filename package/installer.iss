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
Name: colour; Description: "Keyboard colour by input language (installs a background service)"; Flags: unchecked

[Files]
Source: "..\target\release\winbelt.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\winbelt_menu.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\WinBelt.msix"; DestDir: "{app}"; Flags: ignoreversion
Source: "WinBelt.cer"; DestDir: "{app}"; Flags: ignoreversion

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "WinBelt"; ValueData: """{app}\winbelt.exe"""; Tasks: autostart; Flags: uninsdeletevalue

[Run]
; Close a running tray app so its files can be replaced, then trust the package certificate.
Filename: "{sys}\certutil.exe"; Parameters: "-f -addstore TrustedPeople ""{app}\WinBelt.cer"""; Flags: runhidden
Filename: "{app}\winbelt.exe"; Parameters: "install-service --quiet"; Tasks: colour; Flags: runhidden waituntilterminated
; Drop an older right-click package (same version number) so the tray app adds the new one.
Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -NonInteractive -Command ""Get-AppxPackage -Name WinBelt | Remove-AppxPackage"""; Flags: runhidden waituntilterminated runasoriginaluser
Filename: "{app}\winbelt.exe"; Description: "Start WinBelt now"; Flags: postinstall nowait runasoriginaluser

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM winbelt.exe /FI ""USERNAME ne SYSTEM"""; Flags: runhidden; RunOnceId: "StopTray"
Filename: "{app}\winbelt.exe"; Parameters: "uninstall-service --quiet"; Flags: runhidden waituntilterminated; RunOnceId: "Service"
Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -NonInteractive -Command ""Get-AppxPackage -AllUsers -Name WinBelt | Remove-AppxPackage -AllUsers"""; Flags: runhidden waituntilterminated; RunOnceId: "Package"
Filename: "{sys}\certutil.exe"; Parameters: "-delstore TrustedPeople WinBelt"; Flags: runhidden; RunOnceId: "Cert"
Filename: "{sys}\reg.exe"; Parameters: "delete HKCU\Software\WinBelt /f"; Flags: runhidden; RunOnceId: "Settings"
; The tray app can add the startup entry itself (Settings), so remove it whether or not the task did.
Filename: "{sys}\reg.exe"; Parameters: "delete HKCU\Software\Microsoft\Windows\CurrentVersion\Run /v WinBelt /f"; Flags: runhidden; RunOnceId: "Autostart"
; Windows leaves this behind when the right-click package is removed.
Filename: "{sys}\reg.exe"; Parameters: "delete HKCU\Software\Microsoft\Windows\CurrentVersion\BackgroundAccessApplications\WinBelt_yks4ekja6rkjr /f"; Flags: runhidden; RunOnceId: "BackgroundAccess"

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
  if (CurStep = ssPostInstall) and ServiceWasInstalled and not WizardIsTaskSelected('colour') then
    Exec(ExpandConstant('{sys}\net.exe'), 'start WinBelt', '', SW_HIDE, ewWaitUntilTerminated, R);
end;
