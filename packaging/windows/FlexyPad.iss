[Setup]
AppId={{39CF45D6-A9E9-48C2-89A2-476F554CCF6F}
AppName=FlexyPad
AppVersion={#AppVersion}
AppPublisher=Sergey Gulyaev
AppPublisherURL=https://github.com/ambyte/flexypad
DefaultDirName={localappdata}\Programs\FlexyPad
DefaultGroupName=FlexyPad
UninstallDisplayIcon={app}\FlexyPad.exe
SetupIconFile=..\..\assets\flexypad.ico
ArchitecturesAllowed={#AppArch}
ArchitecturesInstallIn64BitMode={#AppArch}
PrivilegesRequired=lowest
CloseApplications=yes
RestartApplications=no
WizardStyle=modern

[Files]
Source: "{#AppBinary}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{group}\FlexyPad"; Filename: "{app}\FlexyPad.exe"
