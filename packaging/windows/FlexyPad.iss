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
ChangesAssociations=yes

[Tasks]
Name: "explorercontextmenu"; Description: "Add Open with FlexyPad to the File Explorer context menu"

[Registry]
Root: HKCU; Subkey: "Software\Classes\*\shell\FlexyPad"; Flags: deletekey dontcreatekey; Tasks: not explorercontextmenu
Root: HKCU; Subkey: "Software\Classes\*\shell\FlexyPad"; ValueType: string; ValueName: "MUIVerb"; ValueData: "Open with FlexyPad"; Flags: uninsdeletekey; Tasks: explorercontextmenu
Root: HKCU; Subkey: "Software\Classes\*\shell\FlexyPad"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\FlexyPad.exe"",0"; Tasks: explorercontextmenu
Root: HKCU; Subkey: "Software\Classes\*\shell\FlexyPad\command"; ValueType: string; ValueData: """{app}\FlexyPad.exe"" ""%1"""; Tasks: explorercontextmenu

[Files]
Source: "{#AppBinary}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{group}\FlexyPad"; Filename: "{app}\FlexyPad.exe"
