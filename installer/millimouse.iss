; MilliMouse installer (Inno Setup 6). Build: cargo build --release, then iscc installer\millimouse.iss
#define AppName "MilliMouse"
#ifndef AppVersion
  #define AppVersion "0.3.0"
#endif

[Setup]
AppId={{8C3F7A52-6D1E-4B8A-9C2F-3E5D7A1B9F40}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=MilliMouse contributors
AppPublisherURL=https://github.com/millachorda/millimouse
; Program Files: the app runs elevated, so its exe must not be writable by normal processes.
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=admin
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
; Automatic update (silent): restart the app, which shows an "updated" balloon.
Filename: "{app}\millimouse.exe"; Parameters: "--updated"; Flags: nowait; Check: WizardSilent

[UninstallDelete]
Type: filesandordirs; Name: "{app}\update"

[UninstallRun]
Filename: "{sys}\schtasks.exe"; Parameters: "/Delete /TN ""MilliMouse"" /F"; Flags: runhidden; RunOnceId: "DelTask"

[Code]
const
  OldKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{8C3F7A52-6D1E-4B8A-9C2F-3E5D7A1B9F40}_is1';

// 0.1.0 installed per user without admin rights; remove it so there is only one copy.
function InitializeSetup(): Boolean;
var
  Cmd: String;
  Code: Integer;
  Wnd: HWND;
begin
  Result := True;
  if RegQueryStringValue(HKCU, OldKey, 'UninstallString', Cmd) then
  begin
    Wnd := FindWindowByClassName('MilliMouseDaemon');
    if Wnd <> 0 then
    begin
      PostMessage(Wnd, 16, 0, 0); // WM_CLOSE: the app releases the cursor and exits
      Sleep(1500);
    end;
    Exec(RemoveQuotes(Cmd), '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART', '', SW_HIDE, ewWaitUntilTerminated, Code);
  end;
end;

// On-demand task with highest privileges. Every normal launch (shortcut, startup, double
// click) hands over to it, so MilliMouse runs elevated without a UAC prompt each time.
// No XML declaration, UserId or BOM: schtasks rejects encoding switches, and without UserId
// the task belongs to the account that runs setup (checked by hand on Windows 11).
// shortcut: if a standard user installs with another admin's credentials, the task belongs to
// that admin; and the XML is written as ANSI, so {app} must stay ASCII (Program Files is).
procedure CurStepChanged(CurStep: TSetupStep);
var
  Xml: String;
  Code: Integer;
begin
  if CurStep <> ssPostInstall then Exit;
  Xml :=
    '<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">' +
    '<RegistrationInfo><Description>MilliMouse (elevated)</Description></RegistrationInfo>' +
    '<Principals><Principal id="Author">' +
    '<LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>' +
    '<Settings><MultipleInstancesPolicy>Parallel</MultipleInstancesPolicy>' +
    '<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>' +
    '<ExecutionTimeLimit>PT0S</ExecutionTimeLimit><Priority>5</Priority></Settings>' +
    '<Actions Context="Author"><Exec><Command>' + ExpandConstant('{app}\millimouse.exe') + '</Command>' +
    '<Arguments>--from-task</Arguments></Exec></Actions></Task>';
  SaveStringToFile(ExpandConstant('{tmp}\task.xml'), Xml, False);
  if not Exec(ExpandConstant('{sys}\schtasks.exe'), '/Create /TN "MilliMouse" /XML "' + ExpandConstant('{tmp}\task.xml') + '" /F',
    '', SW_HIDE, ewWaitUntilTerminated, Code) or (Code <> 0) then
    Log('schtasks /Create failed: ' + IntToStr(Code));
end;
