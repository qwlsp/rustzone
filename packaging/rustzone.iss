#ifndef AppVersion
  #define AppVersion "0.9.4"
#endif

[Setup]
AppId={{B48C2E6F-8F37-4B94-9E71-5A0D3F1C8B2E}
AppName=RustZone
AppVersion={#AppVersion}
AppVerName=RustZone {#AppVersion}
AppPublisher=qwlp
AppPublisherURL=https://github.com/qwlsp/rustzone
AppSupportURL=https://github.com/qwlsp/rustzone/issues
AppUpdatesURL=https://github.com/qwlsp/rustzone/releases
DefaultDirName={autopf}\RustZone
DefaultGroupName=RustZone
AllowNoIcons=yes
LicenseFile=..\LICENSE
OutputDir=..\target\release
OutputBaseFilename=RustZone-{#AppVersion}-x86_64-setup
SetupIconFile=rustzone.ico
UninstallDisplayIcon={app}\rustzone.exe
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
CloseApplications=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\target\release\rustzone.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\THIRD_PARTY_NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\RustZone"; Filename: "{app}\rustzone.exe"; AppUserModelID: "RustZone"
Name: "{group}\{cm:UninstallProgram,RustZone}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\RustZone"; Filename: "{app}\rustzone.exe"; AppUserModelID: "RustZone"; Tasks: desktopicon

[Run]
Filename: "{app}\rustzone.exe"; Description: "{cm:LaunchProgram,RustZone}"; Flags: nowait postinstall skipifsilent runasoriginaluser
Filename: "{app}\rustzone.exe"; Flags: nowait skipifnotsilent runasoriginaluser; Check: ShouldRelaunchAfterSilentInstall

[Code]
function ShouldRelaunchAfterSilentInstall: Boolean;
var
  Tail: String;
begin
  Tail := UpperCase(GetCmdTail);
  Result := (Pos('/RESTARTAPPLICATIONS', Tail) > 0) or (Pos('/RELAUNCH', Tail) > 0);
end;
