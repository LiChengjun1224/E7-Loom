#ifndef MyAppName
  #define MyAppName "E7-Loom"
#endif
#ifndef MyAppVersion
  #define MyAppVersion "0.1.5"
#endif
#ifndef MySourceDir
  #define MySourceDir "..\release\e7-shop-bot-rs-portable"
#endif
#ifndef MyOutputDir
  #define MyOutputDir "..\release"
#endif
#ifndef MyOutputBaseFilename
  #define MyOutputBaseFilename "E7-Loom-v" + MyAppVersion + "-windows-x64-setup"
#endif

[Setup]
AppId={{7B7E100E-5F2A-4D7E-A7C2-E71000000001}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher=E7-Loom Contributors
AppPublisherURL=https://github.com/LiChengjun1224/E7-Loom
AppSupportURL=https://github.com/LiChengjun1224/E7-Loom/issues
DefaultDirName={localappdata}\Programs\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#MyOutputDir}
OutputBaseFilename={#MyOutputBaseFilename}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
LicenseFile={#MySourceDir}\LICENSE.txt
UninstallDisplayIcon={app}\e7-shop-bot.exe
#ifdef MyIconFile
SetupIconFile={#MyIconFile}
#endif

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "{#MySourceDir}\e7-shop-bot.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MySourceDir}\README.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MySourceDir}\LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MySourceDir}\version.json"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MySourceDir}\DEPENDENCIES.json"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MySourceDir}\SHA256SUMS.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\e7-shop-bot.exe"
Name: "{group}\{cm:UninstallProgram,{#MyAppName}}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\e7-shop-bot.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\e7-shop-bot.exe"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent
Filename: "{app}\e7-shop-bot.exe"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent
