[Setup]
AppId=TRAZO.ConnorDarghaoui
AppName=TRAZO
AppVersion={#Version}
DefaultDirName={localappdata}\Programs\TRAZO
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DisableProgramGroupPage=yes
OutputBaseFilename=trazo-{#Version}-windows-x64-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"

[Files]
Source: "{#Binario}"; DestDir: "{app}"; DestName: "trazo.exe"; Flags: ignoreversion
Source: "..\..\crates\trazo-desktop\assets\fonts\cantarell-ofl.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\TRAZO"; Filename: "{app}\trazo.exe"; WorkingDir: "{userdocs}"
