; Installer-ul NexusDeck pentru Windows (Inno Setup 6).
; Se compilează în workflow-ul de release, după `cargo build --release`:
;   ISCC.exe /DAppVersion=2.0.0 /DAppVersionNum=2.0.0 packaging\windows\nexusdeck.iss
; Implicit se instalează doar pentru utilizatorul curent (fără drepturi de administrator), în
; %LOCALAPPDATA%\Programs\NexusDeck; în dialog se poate alege instalarea pentru toți utilizatorii.
; Setările și biblioteca (%APPDATA%\nexusdeck) nu se ating nici la dezinstalare.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
; Partea numerică (2.0.0 din 2.0.0-beta.5): informațiile de versiune ale fișierului cer doar cifre
#ifndef AppVersionNum
  #define AppVersionNum "0.0.0"
#endif
#ifndef SourceExe
  #define SourceExe "..\..\target\release\nexusdeck.exe"
#endif
#ifndef OutputDir
  #define OutputDir "..\..\dist"
#endif

[Setup]
AppId={{A11EC53B-A41A-43C7-AACE-369A4F864987}
AppName=NexusDeck
AppVersion={#AppVersion}
AppVerName=NexusDeck {#AppVersion}
AppPublisher=NexusDeck
AppPublisherURL=https://github.com/mavericul/nexus-deck
AppSupportURL=https://github.com/mavericul/nexus-deck/issues
AppUpdatesURL=https://github.com/mavericul/nexus-deck/releases
DefaultDirName={autopf}\NexusDeck
DefaultGroupName=NexusDeck
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
LicenseFile=..\..\..\LICENSE
SetupIconFile=..\..\assets\icons\nexusdeck.ico
UninstallDisplayIcon={app}\NexusDeck.exe
UninstallDisplayName=NexusDeck
OutputDir={#OutputDir}
OutputBaseFilename=NexusDeck-{#AppVersion}-x64-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
; NexusDeck poate rula ascuns în tray: se închide înainte de a înlocui fișierele
CloseApplications=force
RestartApplications=no
VersionInfoVersion={#AppVersionNum}
VersionInfoProductName=NexusDeck
VersionInfoDescription=NexusDeck Setup

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "NexusDeck.exe"; Flags: ignoreversion
Source: "..\..\..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\NexusDeck"; Filename: "{app}\NexusDeck.exe"; Comment: "Steam, Epic, GOG and emulators in one launcher"
Name: "{autoprograms}\NexusDeck Big Picture"; Filename: "{app}\NexusDeck.exe"; Parameters: "--bp"; Comment: "NexusDeck in Big Picture mode"
Name: "{autodesktop}\NexusDeck"; Filename: "{app}\NexusDeck.exe"; Tasks: desktopicon

[Registry]
; Pornirea automată (Launcher Config → Start with system) se scrie din aplicație; la dezinstalare se șterge
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "NexusDeck"; Flags: uninsdeletevalue

[Run]
Filename: "{app}\NexusDeck.exe"; Description: "{cm:LaunchProgram,NexusDeck}"; Flags: nowait postinstall skipifsilent
; Actualizarea din aplicație rulează installer-ul cu /SILENT /RELAUNCH=1: NexusDeck repornește singur
Filename: "{app}\NexusDeck.exe"; Flags: nowait runasoriginaluser; Check: ShouldRelaunch

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM NexusDeck.exe"; Flags: runhidden; RunOnceId: "StopNexusDeck"

[Code]
function ShouldRelaunch: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:relaunch|0}') = '1');
end;
