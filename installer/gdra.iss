; Gdra setup wizard (Inno Setup 6). Built by .github/workflows/release.yml next to the portable exe:
;   iscc installer\gdra.iss /DAppVersion=0.3.5 /DSourceExe=out\Gdra-v0.3.5-windows-x64.exe /Oout
; Pages: install mode (me / all users), welcome, licence, folder, Start menu folder, options, ready, finish.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceExe
  #define SourceExe "..\target\release\image-converter.exe"
#endif

[Setup]
; Never change AppId: Windows uses it to find the installed copy for upgrades and uninstall.
AppId={{CB17B217-132D-46EB-B82F-C0045AB8F36B}
AppName=Gdra
AppVersion={#AppVersion}
AppVerName=Gdra {#AppVersion}
AppPublisher=Gdra contributors
AppPublisherURL=https://github.com/Glannt/Gdra
AppSupportURL=https://github.com/Glannt/Gdra/issues
AppUpdatesURL=https://github.com/Glannt/Gdra/releases
VersionInfoVersion={#AppVersion}
DefaultDirName={autopf}\Gdra
DefaultGroupName=Gdra
; Per-user install by default (no admin prompt); the first page offers "all users" instead.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
DisableWelcomePage=no
DisableDirPage=no
DisableProgramGroupPage=no
DisableReadyPage=no
AllowNoIcons=yes
LicenseFile=..\LICENSE
SetupIconFile=..\assets\app.ico
UninstallDisplayIcon={app}\Gdra.exe
UninstallDisplayName=Gdra
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
; The running app holds this mutex (platform::first_instance): setup asks to close it first.
AppMutex=Gdra.SingleInstance
CloseApplications=yes
OutputBaseFilename=Gdra-v{#AppVersion}-windows-x64-setup

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Shortcuts:"
Name: "autostart"; Description: "&Start Gdra with Windows (in the tray)"; GroupDescription: "Startup:"; Flags: unchecked

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "Gdra.exe"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\THIRD-PARTY-LICENSES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Gdra"; Filename: "{app}\Gdra.exe"
Name: "{group}\Uninstall Gdra"; Filename: "{uninstallexe}"
Name: "{autodesktop}\Gdra"; Filename: "{app}\Gdra.exe"; Tasks: desktopicon

[Registry]
; Same entry the app's own "Start with Windows" setting writes (platform::set_autostart).
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Gdra"; ValueData: """{app}\Gdra.exe"" --minimized"; Tasks: autostart

[Run]
Filename: "{app}\Gdra.exe"; Description: "Launch Gdra"; Flags: nowait postinstall skipifsilent

[Code]
const
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  // Starts Gdra for the Explorer menu (domain/menu.rs); it is there only while the menu is on.
  MenuKey = 'Software\Classes\CLSID\{A029D91A-A736-4D6C-8FB9-BF48ACC5A90D}\LocalServer32';

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Cmd: String;
  Code: Integer;
begin
  // Gdra knows every key of its Explorer menu, so it removes them itself, before its file goes. The portable exe may own them.
  if (CurUninstallStep = usUninstall) and RegQueryStringValue(HKCU, MenuKey, '', Cmd) and
     (Pos(Lowercase(ExpandConstant('"{app}\Gdra.exe"')), Lowercase(Cmd)) = 1) then
    Exec(ExpandConstant('{app}\Gdra.exe'), '--remove-menu', '', SW_HIDE, ewWaitUntilTerminated, Code);
  if CurUninstallStep = usPostUninstall then
  begin
    // Remove the startup entry only if it points at this copy (the portable exe may own it).
    if RegQueryStringValue(HKCU, RunKey, 'Gdra', Cmd) and (Pos(Lowercase(ExpandConstant('{app}')), Lowercase(Cmd)) > 0) then
      RegDeleteValue(HKCU, RunKey, 'Gdra');
    if DirExists(ExpandConstant('{userappdata}\Gdra')) and not UninstallSilent and
       (MsgBox('Also delete your Gdra settings, job history and quarantine (' + ExpandConstant('{userappdata}\Gdra') + ')?' + #13#10 +
               'This cannot be undone.', mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES) then
      DelTree(ExpandConstant('{userappdata}\Gdra'), True, True, True);
    // The downloaded FFmpeg (~200 MB) is a cache Gdra can fetch again, so it goes without asking.
    DelTree(ExpandConstant('{localappdata}\Gdra\ffmpeg'), True, True, True);
    RemoveDir(ExpandConstant('{localappdata}\Gdra')); // only succeeds if empty
  end;
end;
