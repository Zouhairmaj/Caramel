; Caramel installer for Windows (CAR-175), compiled with Inno Setup (https://jrsoftware.org)
; by .github/workflows/build-windows.yml:
;
;   iscc /DAppVersion=0.4.0-beta.6 /DNumericVersion=0.4.0.6 ^
;        /DSourceExe=target\release\caramel.exe /DOutputDir=dist\windows packaging\windows\caramel.iss
;
; Gives Caramel-<AppVersion>-windows-x64-setup.exe:
; - per user, no administrator rights: the program goes to %LOCALAPPDATA%\Programs\Caramel,
;   the library (database, artwork, logs) lives in %LOCALAPPDATA%\Caramel (src/windows_app.rs)
;   and is kept when Caramel is uninstalled;
; - a Start menu shortcut, and « Start Caramel when I sign in » (the per-user Run value
;   "Caramel", the same one as the « Start with Windows » switch of the panel, src/autostart.rs).
;   Only a first install writes it, so an upgrade keeps what the person chose in the panel;
;   uninstalling always removes it;
; - Caramel starts at the end, also in silent mode (/VERYSILENT, used by
;   `irm https://caramel.video/install | iex`): an older Caramel still running is closed first.
;
; Works with Inno Setup 6.3 or later.

#ifndef AppVersion
  #error Pass /DAppVersion=<version>, e.g. /DAppVersion=0.4.0-beta.6
#endif
#ifndef NumericVersion
  #error Pass /DNumericVersion=<a.b.c.d>, e.g. /DNumericVersion=0.4.0.6
#endif
#ifndef SourceExe
  #error Pass /DSourceExe=<path to caramel.exe built with CARAMEL_WINDOWS_APP=1>
#endif
#ifndef OutputDir
  #define OutputDir "."
#endif

[Setup]
; Never change AppId: Windows recognises an installed Caramel (upgrades, uninstall) by it.
AppId={{6300B34A-B459-4F1F-8808-53AB57268036}
AppName=Caramel
AppVersion={#AppVersion}
AppVerName=Caramel {#AppVersion}
AppPublisher=Caramel
AppPublisherURL=https://caramel.video
AppSupportURL=https://github.com/Zouhairmaj/caramel/issues
AppUpdatesURL=https://github.com/Zouhairmaj/caramel/releases
VersionInfoVersion={#NumericVersion}
VersionInfoProductName=Caramel
VersionInfoDescription=Caramel installer
; Per user: {autopf} is %LOCALAPPDATA%\Programs without administrator rights.
PrivilegesRequired=lowest
DefaultDirName={autopf}\Caramel
DisableDirPage=yes
DefaultGroupName=Caramel
DisableProgramGroupPage=yes
DisableReadyPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Windows 10 1809: the first version where the WebView2 runtime (the panel) is supported.
MinVersion=10.0.17763
OutputDir={#OutputDir}
OutputBaseFilename=Caramel-{#AppVersion}-windows-x64-setup
SetupIconFile=caramel.ico
UninstallDisplayIcon={app}\caramel.exe
UninstallDisplayName=Caramel
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
; An older Caramel still running holds caramel.exe: close it (also in silent mode).
CloseApplications=force
CloseApplicationsFilter=caramel.exe
RestartApplications=no

[Tasks]
Name: "startup"; Description: "Start Caramel when I sign in"
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "caramel.exe"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Caramel"; Filename: "{app}\caramel.exe"
Name: "{autodesktop}\Caramel"; Filename: "{app}\caramel.exe"; Tasks: desktopicon

[Registry]
; First install only (see the top of this file); removed on uninstall by [Code].
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Caramel"; ValueData: """{app}\caramel.exe"" --tray"; Tasks: startup; Check: IsFirstInstall

[Run]
; No skipifsilent: the one-line install (silent) starts Caramel too.
Filename: "{app}\caramel.exe"; Description: "Start Caramel"; Flags: nowait postinstall

[UninstallRun]
; Stop this Caramel before its files are removed: only the caramel.exe of {app}, never
; another copy (a build from source, for instance).
Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -NonInteractive -Command ""Get-Process caramel -ErrorAction SilentlyContinue | Where-Object {{ $_.Path -eq '{code:InstalledExeForPowerShell}' } | Stop-Process -Force"""; Flags: runhidden waituntilterminated; RunOnceId: "StopCaramel"

[Code]
const
  // WebView2 runtime client id (Microsoft's documented detection key).
  WebView2Client = '{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';
  // Where Windows lists this per-user install (AppId + "_is1").
  UninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{6300B34A-B459-4F1F-8808-53AB57268036}_is1';
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';

var
  FirstInstall: Boolean;

// Set in InitializeSetup, before anything is written: Caramel was not installed for this user.
function IsFirstInstall(): Boolean;
begin
  Result := FirstInstall;
end;

// {app}\caramel.exe inside a single-quoted PowerShell string (a ' is doubled).
function InstalledExeForPowerShell(Param: String): String;
begin
  Result := ExpandConstant('{app}\caramel.exe');
  StringChangeEx(Result, '''', '''''', True);
end;

// The Run value goes with Caramel, whoever wrote it (installer or the panel's switch).
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    RegDeleteValue(HKCU, RunKey, 'Caramel');
end;

function WebView2Version(RootKey: Integer; SubKey: String): String;
begin
  if not RegQueryStringValue(RootKey, SubKey + WebView2Client, 'pv', Result) then
    Result := '';
end;

// The panel of the notification area is drawn by Microsoft Edge WebView2. It ships with
// Windows 11 and recent Windows 10; without it Caramel still serves the library, but its
// panel cannot open. Only a warning, and never in silent mode.
function InitializeSetup(): Boolean;
var
  Version: String;
  ErrorCode: Integer;
begin
  Result := True;
  FirstInstall := not RegKeyExists(HKCU, UninstallKey);
  Version :=WebView2Version(HKLM, 'SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\');
  if (Version = '') or (Version = '0.0.0.0') then
    Version := WebView2Version(HKCU, 'Software\Microsoft\EdgeUpdate\Clients\');
  if ((Version = '') or (Version = '0.0.0.0')) and not WizardSilent() then
  begin
    if MsgBox('Caramel''s panel needs Microsoft Edge WebView2, which is not installed on this PC.' + #13#10 + #13#10 +
      'Open the WebView2 download page now? Caramel installs either way.',
      mbConfirmation, MB_YESNO) = IDYES then
      ShellExec('open', 'https://developer.microsoft.com/microsoft-edge/webview2/', '', '',
        SW_SHOWNORMAL, ewNoWait, ErrorCode);
  end;
end;
