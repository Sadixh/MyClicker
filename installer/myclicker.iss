; MyClicker installer (Inno Setup 6).
;
; Build after `cargo xtask dist`:
;   iscc /DAppVersion=0.1.0 /DArch=x64 installer\myclicker.iss
;   cargo xtask sums
;
; Tested with Inno Setup 6.7.4, per-user mode (see docs/BUILDING.md#installer).

#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif
#ifndef Arch
  #define Arch "x64"
#endif

#define AppName "MyClicker"
#define AppExe "MyClicker.exe"
#define SourceExe "MyClicker-" + AppVersion + "-windows-" + Arch + ".exe"

[Setup]
; Never change AppId: Windows uses it to recognise upgrades and uninstalls.
AppId={{58934A2E-00BD-41A0-BD5A-22DC7F03E39F}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=MyClicker contributors
AppCopyright=Copyright (c) MyClicker contributors. MIT License.
VersionInfoVersion={#AppVersion}
VersionInfoDescription={#AppName} installer
DefaultDirName={autopf}\{#AppName}
DisableProgramGroupPage=yes
DisableDirPage=auto
; Per-user install only: no administrator prompt, and everything the app
; and uninstaller touch (%APPDATA%, HKCU) belongs to the installing account.
; An all-users mode would need per-user cleanup it can't do, so it isn't
; offered.
PrivilegesRequired=lowest
#if Arch == "arm64"
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
#else
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#endif
; Windows 10 version 1809 or later. The newest functions MyClicker imports
; are from 1607 (per-monitor DPI); the high-resolution timer needs 1803 and
; falls back to the standard one before that. 1809 is the oldest Windows 10
; release still serviced (LTSC). Only Windows 11 has actually been tested.
MinVersion=10.0.17763
LicenseFile=..\LICENSE
SetupIconFile=..\assets\myclicker.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
OutputDir=..\dist
OutputBaseFilename=MyClicker-{#AppVersion}-windows-{#Arch}-setup
; A running MyClicker is closed through Restart Manager before its files are
; replaced; it stops clicking and saves its settings on the way out. No
; AppMutex: that would make silent upgrades fail instead of closing the app.
CloseApplications=yes
CloseApplicationsFilter=MyClicker.exe
RestartApplications=no

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\dist\{#SourceExe}"; DestDir: "{app}"; DestName: "{#AppExe}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\THIRD_PARTY_NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent

[Registry]
; MyClicker writes this value only if you turn on Start with Windows.
; The uninstaller removes it if it exists; it never creates it.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "MyClicker"; Flags: uninsdeletevalue dontcreatekey

[Code]
// Settings live in %APPDATA%\MyClicker. Keep them unless the person
// uninstalling says otherwise; a silent uninstall always keeps them.
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Dir: String;
begin
  if CurUninstallStep = usPostUninstall then
  begin
    Dir := ExpandConstant('{userappdata}\MyClicker');
    if DirExists(Dir) and not UninstallSilent then
    begin
      if MsgBox('Also delete your MyClicker settings and profiles?' + #13#10#13#10 +
                'They are in ' + Dir + '. Choose No to keep them for a later install.',
                mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
        DelTree(Dir, True, True, True);
    end;
  end;
end;
