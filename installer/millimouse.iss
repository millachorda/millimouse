; MilliMouse installer (Inno Setup 6). Build: cargo build --release, then iscc installer\millimouse.iss
#define AppName "MilliMouse"
#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif

[Setup]
AppId={{8C3F7A52-6D1E-4B8A-9C2F-3E5D7A1B9F40}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=MilliMouse contributors
AppPublisherURL=https://github.com/millachorda/millimouse
DefaultDirName={localappdata}\Programs\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir=..\dist
OutputBaseFilename=MilliMouse-Setup-{#AppVersion}
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\millimouse.exe
WizardStyle=modern
Compression=lzma2/ultra
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; The app holds this mutex while running; setup asks to close it before updating or uninstalling.
AppMutex=MilliMouseMutex
CloseApplications=yes

[Languages]
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
es.StartWithWindows=Iniciar MilliMouse con Windows
en.StartWithWindows=Start MilliMouse with Windows
es.LaunchNow=Abrir MilliMouse ahora
en.LaunchNow=Launch MilliMouse now

[Tasks]
Name: "autostart"; Description: "{cm:StartWithWindows}"
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\target\release\millimouse.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\millimouse.exe"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\millimouse.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "MilliMouse"; ValueData: """{app}\millimouse.exe"""; Tasks: autostart; Flags: uninsdeletevalue
; Remove the value on uninstall even if it was set later from the app's settings.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueName: "MilliMouse"; Flags: dontcreatekey uninsdeletevalue

[Run]
Filename: "{app}\millimouse.exe"; Description: "{cm:LaunchNow}"; Flags: nowait postinstall skipifsilent
