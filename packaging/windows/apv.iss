; APV — per-user Windows installer (Inno Setup 6).
;
; Built by .github/workflows/release.yml on windows-latest, with the
; git-derived version passed in:
;   iscc /DMyAppVersion=1.2.17 packaging\windows\apv.iss
;
; Design notes:
; - Installs to %LOCALAPPDATA%\Programs\APV: no admin prompt, and the user
;   can always write the directory — which is what lets the in-app
;   self-updater (Ctrl+Shift+U) rename apv.exe aside and drop a new one in
;   place without ever re-running this installer.
; - A fixed AppId means newer setup builds upgrade an existing install in
;   place (and the uninstaller stays registered).
; - Shortcuts pin WorkingDir={app} so the bundled libs\pdfium.dll is found
;   relative to the working directory.

#define MyAppName "APV"
#ifndef MyAppVersion
  #define MyAppVersion "0.0.0"
#endif
#define MyAppPublisher "OrangeKat"
#define MyAppURL "https://github.com/OrangeKat/A-PDF-Viewer"
#define MyAppExeName "apv.exe"
#define RepoRoot "..\.."

[Setup]
; Stable application identity — do not change between releases.
AppId={{9E4F2C7A-6D1B-4F8E-A3C2-7B5D9E0F1A2C}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
AppUpdatesURL={#MyAppURL}/releases
DefaultDirName={localappdata}\Programs\APV
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir={#RepoRoot}\dist
OutputBaseFilename=apv-setup-{#MyAppVersion}-windows-x64
SetupIconFile={#RepoRoot}\assets\apv.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
UninstallDisplayName={#MyAppName}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ChangesAssociations=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "associatepdf"; Description: "Open PDF files with APV"; GroupDescription: "File association:"; Flags: unchecked

[Files]
Source: "{#RepoRoot}\stage\windows-x64\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RepoRoot}\stage\windows-x64\libs\*"; DestDir: "{app}\libs"; Flags: ignoreversion
Source: "{#RepoRoot}\stage\windows-x64\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RepoRoot}\LICENSE-MIT"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RepoRoot}\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; WorkingDir: "{app}"
Name: "{group}\{cm:UninstallProgram,{#MyAppName}}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; WorkingDir: "{app}"; Tasks: desktopicon

[Registry]
; Opt-in association (per user). We never delete the user's .pdf value on
; uninstall — they may have switched to another app since.
Root: HKCU; Subkey: "Software\Classes\.pdf"; ValueType: string; ValueName: ""; ValueData: "APV.pdf"; Tasks: associatepdf
Root: HKCU; Subkey: "Software\Classes\APV.pdf"; ValueType: string; ValueName: ""; ValueData: "PDF document"; Flags: uninsdeletekey; Tasks: associatepdf
Root: HKCU; Subkey: "Software\Classes\APV.pdf\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\{#MyAppExeName},0"; Tasks: associatepdf
Root: HKCU; Subkey: "Software\Classes\APV.pdf\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: associatepdf
; "Open with" listing even without making APV the default.
Root: HKCU; Subkey: "Software\Classes\Applications\{#MyAppExeName}\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Flags: uninsdeletekey

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; Leftovers a self-update may leave behind.
Type: files; Name: "{app}\apv.exe.old"
Type: files; Name: "{app}\apv.exe.download"
