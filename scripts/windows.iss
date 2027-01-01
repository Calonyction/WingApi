[Setup]
AppId=local.wapi.desktop
AppName=Wapi
AppVersion={#Version}
DefaultDirName={autopf}\Wapi
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17134
UninstallDisplayIcon={app}\wapi-desktop.exe
Compression=lzma2

[Files]
Source: "{#Stage}\wapi-desktop.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\wapi.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\Licenses\*"; DestDir: "{app}\Licenses"; Flags: ignoreversion

[Icons]
Name: "{commonprograms}\Wapi"; Filename: "{app}\wapi-desktop.exe"
