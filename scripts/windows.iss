[Setup]
AppId=local.wingapi.desktop
AppName=WingApi
AppVersion={#Version}
DefaultDirName={autopf}\WingApi
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17134
UninstallDisplayIcon={app}\wingapi-desktop.exe
Compression=lzma2

[Files]
Source: "{#Stage}\wingapi-desktop.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\wingapi.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\Licenses\*"; DestDir: "{app}\Licenses"; Flags: ignoreversion

[Icons]
Name: "{commonprograms}\WingApi"; Filename: "{app}\wingapi-desktop.exe"
