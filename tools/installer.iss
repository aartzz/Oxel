; Per-user installation. Existing data and settings survive uninstallation.
[Setup]
AppId=dev.oxel.Oxel
AppName=Oxel
AppVersion={#Version}
DefaultDirName={localappdata}\Programs\Oxel
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=Oxel-{#Version}-windows-x64
UninstallDisplayIcon={app}\oxel.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Files]
Source: "..\target\release\oxel.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\Oxel"; Filename: "{app}\oxel.exe"

[Run]
; Not in a silent installation, as in CI.
Filename: "{app}\oxel.exe"; Description: "{cm:LaunchProgram,Oxel}"; Flags: nowait postinstall skipifsilent
