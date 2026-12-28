#ifndef MyAppName
  #define MyAppName "E7-Loom"
#endif
#ifndef MyAppVersion
  #define MyAppVersion "0.1.7"
#endif
#ifndef MySourceDir
  #define MySourceDir "..\release\E7-Loom-portable"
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
UninstallDisplayIcon={app}\E7-Loom.exe
#ifdef MyIconFile
SetupIconFile={#MyIconFile}
#endif

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[InstallDelete]
; 原位升级覆盖时清理旧版可执行文件，避免目录中残留双份主程序。
Type: files; Name: "{app}\e7-shop-bot.exe"

[Files]
Source: "{#MySourceDir}\E7-Loom.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MySourceDir}\README.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MySourceDir}\LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MySourceDir}\version.json"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MySourceDir}\DEPENDENCIES.json"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MySourceDir}\SHA256SUMS.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\E7-Loom.exe"
Name: "{group}\{cm:UninstallProgram,{#MyAppName}}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\E7-Loom.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\E7-Loom.exe"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent
