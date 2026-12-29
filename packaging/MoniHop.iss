; Use build.ps1 -WithInstaller to supply the verified application and version.
#ifndef AppVersion
  #error AppVersion is required
#endif
#ifndef PublishDirectory
  #error PublishDirectory is required
#endif

#define AppName "MoniHop"
#define AppExe "MoniHop.exe"
#define Repo "https://github.com/ginsrc/monihop"

[Setup]
; Match the original per-user installation, including its selected directory.
AppId={{143343E8-6B18-4BD1-82D2-9BCCEA1B694C}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher=ginsrc
AppPublisherURL={#Repo}
AppSupportURL={#Repo}/issues
AppUpdatesURL={#Repo}/releases
VersionInfoProductName={#AppName}
VersionInfoVersion={#AppVersion}
VersionInfoTextVersion={#AppVersion}
VersionInfoProductVersion={#AppVersion}
VersionInfoProductTextVersion={#AppVersion}
OutputBaseFilename=MoniHop-{#AppVersion}-Windows-x64-Installer
SetupArchitecture=x64
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.22000
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\{#AppName}
UsePreviousAppDir=yes
; The 1.x uninstall log contained a recursive delete of the user's settings.
; Retire those instructions rather than inheriting them on a 1.x upgrade.
UninstallLogMode=overwrite
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
LicenseFile={#SourcePath}\..\LICENSE
SetupIconFile={#PublishDirectory}\MoniHop.ico
UninstallDisplayIcon={app}\{#AppExe}
WizardStyle=modern dynamic
Compression=lzma2
SolidCompression=yes
CloseApplications=no
RestartApplications=no
AppMutex=Local\MoniHop.Rust.Preview.v2,Local\MoniHop.Desktop.SingleInstance.v1

[Languages]
#if FileExists(AddBackslash(CompilerPath) + "Languages\ChineseSimplified.isl")
Name: "chinesesimplified"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"
#endif
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#PublishDirectory}\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PublishDirectory}\MoniHop.install"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourcePath}\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourcePath}\..\THIRD-PARTY-NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourcePath}\..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourcePath}\..\assets\brand\monihop-mark.png"; DestDir: "{app}\assets\brand"; Flags: ignoreversion
Source: "{#SourcePath}\..\docs\public\README.md"; DestDir: "{app}\docs\public"; Flags: ignoreversion
Source: "{#SourcePath}\..\docs\public\user-guide.md"; DestDir: "{app}\docs\public"; Flags: ignoreversion

[Icons]
Name: "{group}\MoniHop"; Filename: "{app}\{#AppExe}"
Name: "{autodesktop}\MoniHop"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,MoniHop}"; Flags: nowait postinstall skipifsilent

[Code]
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Destination, RegisteredDir: String;
begin
  Result := '';
  Destination := AddBackslash(WizardDirValue);
  { An in-place 1.x upgrade predates the channel marker. Only an existing
    installation at the registered location may replace an unmarked EXE. }
  if FileExists(Destination + 'portable.flag') or
     (FileExists(Destination + '{#AppExe}') and
      not FileExists(Destination + 'MoniHop.install') and
      not (RegQueryStringValue(HKCU,
        'Software\Microsoft\Windows\CurrentVersion\Uninstall\{143343E8-6B18-4BD1-82D2-9BCCEA1B694C}_is1',
        'InstallLocation', RegisteredDir) and
        (CompareText(AddBackslash(RegisteredDir), Destination) = 0))) then
    Result := 'A portable copy of MoniHop is already in this folder. Choose a different folder.';
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  RunKey, Command: String;
begin
  if CurUninstallStep = usUninstall then begin
    RunKey := 'Software\Microsoft\Windows\CurrentVersion\Run';
    if RegQueryStringValue(HKCU, RunKey, 'MoniHop.Rust', Command) and
       (CompareText(Command, '"' + ExpandConstant('{app}\{#AppExe}') + '"') = 0) then
      RegDeleteValue(HKCU, RunKey, 'MoniHop.Rust');
  end;
end;
