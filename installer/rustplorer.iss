; Rustplorer Windows Installer Script (Inno Setup 6)
; Compiles to ..\dist\Rustplorer-Setup-x64.exe

#define MyAppName "Rustplorer"
#define MyAppVersion "0.1.0"
#define MyAppPublisher "Rustplorer Contributors"
#define MyAppURL "https://github.com/crayy0ns/rustplorer"
#define MyAppExeName "Rustplorer.exe"

[Setup]
AppId={{8E3C9D4A-7F1B-4C5A-9E2D-6B4A8F1C3E90}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
AppUpdatesURL={#MyAppURL}
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
AllowNoIcons=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
SetupIconFile=..\assets\rustplorer.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
UninstallDisplayName={#MyAppName}
OutputDir=..\dist
OutputBaseFilename=Rustplorer-Setup-x64
VersionInfoVersion=0.1.0.0
VersionInfoCompany={#MyAppPublisher}
VersionInfoDescription={#MyAppName} Windows Setup
VersionInfoProductName={#MyAppName}
VersionInfoProductVersion={#MyAppVersion}

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "startmenuicon"; Description: "Create a &Start Menu shortcut"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "..\dist\Rustplorer-Windows-x64\Rustplorer.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\Rustplorer-Windows-x64\WebView2Loader.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\Rustplorer-Windows-x64\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: startmenuicon
Name: "{group}\{cm:UninstallProgram,{#MyAppName}}"; Filename: "{uninstallexe}"; Tasks: startmenuicon
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: files; Name: "{app}\*.log"
Type: dirifempty; Name: "{app}"

[Code]
const
  WEBVIEW2_CLIENT_GUID = '{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';
  WEBVIEW2_DOWNLOAD_URL = 'https://developer.microsoft.com/en-us/microsoft-edge/webview2/';

function HasWebView2Version(const RootKey: Integer; const SubKey: String): Boolean;
var
  Version: String;
begin
  Result := RegQueryStringValue(RootKey, SubKey, 'pv', Version) and
    (Trim(Version) <> '') and (Trim(Version) <> '0.0.0.0');
end;

function IsWebView2Installed(): Boolean;
var
  ClientSubKey: String;
  Wow64ClientSubKey: String;
begin
  ClientSubKey := 'Software\Microsoft\EdgeUpdate\Clients\' + WEBVIEW2_CLIENT_GUID;
  Wow64ClientSubKey := 'SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\' + WEBVIEW2_CLIENT_GUID;

  Result :=
    HasWebView2Version(HKLM64, Wow64ClientSubKey) or
    HasWebView2Version(HKLM64, ClientSubKey) or
    HasWebView2Version(HKLM32, ClientSubKey) or
    HasWebView2Version(HKCU64, ClientSubKey) or
    HasWebView2Version(HKCU32, ClientSubKey) or
    HasWebView2Version(HKCU64, Wow64ClientSubKey);
end;

function InitializeSetup(): Boolean;
var
  ErrorCode: Integer;
  Msg: String;
begin
  Result := True;

  if (not IsWebView2Installed()) and (not WizardSilent()) then
  begin
    Msg :=
      'Microsoft Edge WebView2 Runtime was not detected on this system.' + #13#10 + #13#10 +
      'Rustplorer requires the Microsoft Edge WebView2 Runtime (Evergreen) to render web pages.' + #13#10 +
      'Official download page:' + #13#10 +
      WEBVIEW2_DOWNLOAD_URL + #13#10 + #13#10 +
      'Would you like to open the Microsoft WebView2 download page in your browser now? ' +
      '(Installation will continue either way.)';

    if SuppressibleMsgBox(Msg, mbInformation, MB_YESNO, IDNO) = IDYES then
    begin
      ShellExec('open', WEBVIEW2_DOWNLOAD_URL, '', '', SW_SHOWNORMAL, ewNoWait, ErrorCode);
    end;
  end;
end;

procedure RemoveDirIfEmpty(const DirPath: String);
begin
  if DirExists(DirPath) then
  begin
    RemoveDir(DirPath);
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  LocalDataDir: String;
  LocalParentDir: String;
  RoamingConfigDir: String;
  RoamingParentDir: String;
  HasUserData: Boolean;
  PromptMsg: String;
begin
  if (CurUninstallStep = usPostUninstall) and (not UninstallSilent()) then
  begin
    LocalParentDir := ExpandConstant('{localappdata}\rustplorer');
    LocalDataDir := LocalParentDir + '\Rustplorer';
    RoamingParentDir := ExpandConstant('{userappdata}\rustplorer');
    RoamingConfigDir := RoamingParentDir + '\Rustplorer';

    HasUserData := DirExists(LocalDataDir) or DirExists(RoamingConfigDir);
    if HasUserData then
    begin
      PromptMsg :=
        'Do you also want to remove your Rustplorer user data (profiles, bookmarks, history, and settings)?' + #13#10 + #13#10 +
        'Choose No to keep your browsing data for future installations.';

      if SuppressibleMsgBox(PromptMsg, mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES then
      begin
        if DirExists(LocalDataDir) then
        begin
          DelTree(LocalDataDir, True, True, True);
          RemoveDirIfEmpty(LocalParentDir);
        end;
        if DirExists(RoamingConfigDir) then
        begin
          DelTree(RoamingConfigDir, True, True, True);
          RemoveDirIfEmpty(RoamingParentDir);
        end;
      end;
    end;
  end;
end;
