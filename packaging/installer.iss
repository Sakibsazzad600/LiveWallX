; LiveWallX installer (Inno Setup 6).
; Built by CI:  ISCC /DAppVersion=0.2.0 /DSourceDir=dist\LiveWallX-0.2.0-windows-x64 /DOutDir=dist installer.iss

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\dist\LiveWallX-" + AppVersion + "-windows-x64"
#endif
#ifndef OutDir
  #define OutDir "..\dist"
#endif

[Setup]
AppId={{6C3A9F52-4B7E-4E0B-9D63-2A5F7B1C8E41}
AppName=LiveWallX
AppVersion={#AppVersion}
AppVerName=LiveWallX {#AppVersion}
AppPublisher=Sakib
AppPublisherURL=https://github.com/Sakibsazzad600/LiveWallX
AppSupportURL=https://github.com/Sakibsazzad600/LiveWallX/issues
DefaultDirName={localappdata}\Programs\LiveWallX
DefaultGroupName=LiveWallX
DisableProgramGroupPage=yes
; Per-user install: no admin rights needed.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir={#OutDir}
OutputBaseFilename=LiveWallX-Setup-{#AppVersion}
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\LiveWallXStudio.exe
UninstallDisplayName=LiveWallX
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=force
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts:"

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Excludes: "install.ps1,uninstall.ps1,Install.cmd"; Flags: ignoreversion recursesubdirs createallsubdirs

[Dirs]
Name: "{userdocs}\LiveWallX\Wallpapers"; Flags: uninsneveruninstall

[Icons]
Name: "{group}\LiveWallX"; Filename: "{app}\LiveWallXStudio.exe"
Name: "{group}\Wallpapers folder"; Filename: "{userdocs}\LiveWallX\Wallpapers"
Name: "{group}\Uninstall LiveWallX"; Filename: "{uninstallexe}"
Name: "{userdesktop}\LiveWallX"; Filename: "{app}\LiveWallXStudio.exe"; Tasks: desktopicon

[Registry]
; LiveWallX adds itself to startup (Settings > Start with Windows); remove it on uninstall.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueName: "LiveWallX"; Flags: uninsdeletevalue dontcreatekey

[Run]
Filename: "{app}\LiveWallX.exe"; Description: "Launch LiveWallX"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\LiveWallX.exe"; Parameters: "--quit"; Flags: runhidden waituntilterminated; RunOnceId: "QuitEngine"
Filename: "{cmd}"; Parameters: "/c taskkill /f /im LiveWallXStudio.exe"; Flags: runhidden; RunOnceId: "QuitStudio"

[UninstallDelete]
Type: filesandordirs; Name: "{app}"

[Code]
const
  WebView2Key = 'SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';
  WebView2KeyUser = 'Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';

function WebView2Installed(): Boolean;
var
  v: String;
begin
  Result := (RegQueryStringValue(HKLM, WebView2Key, 'pv', v) and (v <> '') and (v <> '0.0.0.0')) or
            (RegQueryStringValue(HKCU, WebView2KeyUser, 'pv', v) and (v <> '') and (v <> '0.0.0.0'));
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  rc: Integer;
begin
  // Stop a running copy so its files can be replaced.
  Exec(ExpandConstant('{cmd}'), '/c taskkill /f /im LiveWallX.exe & taskkill /f /im LiveWallXStudio.exe', '', SW_HIDE, ewWaitUntilTerminated, rc);
  Result := '';
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  rc: Integer;
  f: String;
begin
  // Web and editor wallpapers need the Microsoft WebView2 Runtime (built into Windows 11).
  if (CurStep = ssPostInstall) and not WebView2Installed() then
  begin
    try
      DownloadTemporaryFile('https://go.microsoft.com/fwlink/p/?LinkId=2124703', 'MicrosoftEdgeWebview2Setup.exe', '', nil);
      f := ExpandConstant('{tmp}\MicrosoftEdgeWebview2Setup.exe');
      Exec(f, '/silent /install', '', SW_HIDE, ewWaitUntilTerminated, rc);
    except
      MsgBox('Microsoft WebView2 Runtime could not be installed automatically. Web wallpapers need it: https://developer.microsoft.com/microsoft-edge/webview2/', mbInformation, MB_OK);
    end;
  end;
end;
