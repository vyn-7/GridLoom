[Setup]
AppId=com.gridloom.desktop
AppName=GridLoom
AppVersion={#AppVersion}
AppPublisher=GridLoom contributors
AppPublisherURL=https://github.com/vyn-7/gridloom
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DefaultDirName={localappdata}\Programs\GridLoom
DisableProgramGroupPage=yes
UninstallDisplayIcon={app}\GridLoom.ico
SetupIconFile=..\..\target\GridLoom.ico
OutputDir=..\..\target\dist
OutputBaseFilename=GridLoom-Windows-x64

[Files]
Source: "..\..\target\release\gridloom-desktop.exe"; DestDir: "{app}"; DestName: "GridLoom.exe"; Flags: ignoreversion
Source: "..\..\target\GridLoom.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\assets\fonts\OFL.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\GridLoom"; Filename: "{app}\GridLoom.exe"; IconFilename: "{app}\GridLoom.ico"

[Run]
Filename: "{app}\GridLoom.exe"; Description: "Launch GridLoom"; Flags: nowait postinstall skipifsilent
