; Inno Setup 6 脚本：hw-info 的 Windows 安装程序。
;
; 常规用法（由 PowerShell 包装脚本传入版本号与架构）：
;   ./scripts/bundle-windows-installer.ps1
;
; 手动编译（在本目录下执行，相对路径才有效）：
;   ISCC.exe /DMyAppVersion=0.1.8 hw-info.iss
;
; 相对路径都相对本文件所在目录：[Files] 指向 ..\dist\installer-stage，
; 图标指向 ..\assets\icon.ico。

#define MyAppName "hw-info"
#define MyAppDisplayName "系统硬件信息"
#define MyAppPublisher "hw-info"
#define MyAppURL "https://gitee.com/1099764422/hw-info"
#define MyAppExeName "hw-info.exe"

; --- 由 scripts/bundle-windows-installer.ps1 注入 -------------------------
#ifndef MyAppVersion
  #define MyAppVersion "0.0.0"
#endif
#ifndef OutputDir
  #define OutputDir "..\dist"
#endif
; win64 | winarm64
#ifndef MyArch
  #define MyArch "win64"
#endif

[Setup]
; AppId 是升级身份，永远不要改：换了 GUID 会变成并存安装。
AppId={{8F1C2E4A-9D3B-4C77-A1E6-5B2D7C4E9A31}
AppName={#MyAppDisplayName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppDisplayName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
AppUpdatesURL={#MyAppURL}
VersionInfoVersion={#MyAppVersion}
VersionInfoCompany={#MyAppPublisher}
VersionInfoDescription={#MyAppDisplayName} 安装程序
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppDisplayName}
DisableProgramGroupPage=yes
OutputDir={#OutputDir}
OutputBaseFilename={#MyAppName}-{#MyAppVersion}-{#MyArch}
SetupIconFile=..\assets\icon.ico
UninstallDisplayName={#MyAppDisplayName}
UninstallDisplayIcon={app}\{#MyAppExeName}
MinVersion=10.0
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
; 默认按用户安装：不触发 UAC，装到 %LOCALAPPDATA%\Programs，卸载项写 HKCU。
; 这个工具的数据本来就是按用户存的，提权安装没有收益；向导里仍可选“所有用户”。
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog commandline
#if MyArch == "winarm64"
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
#else
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#endif

[Languages]
; 顺序有意义：系统语言都不匹配时用第一个。中文优先，其他语言回落到英文。
; 中文语言包随仓库提供（scripts/inno/），不依赖编译机是否安装。
Name: "chinesesimplified"; MessagesFile: "inno\ChineseSimplified.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
chinesesimplified.CreateStartEntry=创建开始菜单快捷方式
english.CreateStartEntry=Create a Start Menu shortcut
chinesesimplified.AppDescription=查看本机硬件与系统信息
english.AppDescription=Show this machine's hardware and system information
chinesesimplified.DeleteSettingsPrompt=是否同时删除保存的界面偏好？
english.DeleteSettingsPrompt=Do you want to also remove the saved interface preference?

[Tasks]
Name: "startentry"; Description: "{cm:CreateStartEntry}"; GroupDescription: "{cm:AdditionalIcons}"
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
; 由 bundle-windows-installer.ps1 暂存：不带版本号的 hw-info.exe 与说明文档。
Source: "..\dist\installer-stage\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\{#MyAppDisplayName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: startentry
Name: "{autodesktop}\{#MyAppDisplayName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppDisplayName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent

[Code]
// 卸载时问一句要不要连界面偏好一起删（%APPDATA%\hw-info\ui.txt）。
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  ConfigDir: String;
begin
  if CurUninstallStep = usPostUninstall then
  begin
    ConfigDir := ExpandConstant('{userappdata}\{#MyAppName}');
    if DirExists(ConfigDir) then
    begin
      if SuppressibleMsgBox(
           CustomMessage('DeleteSettingsPrompt') + #13#10 + ConfigDir,
           mbConfirmation, MB_YESNO, IDNO) = IDYES then
        DelTree(ConfigDir, True, True, True);
    end;
  end;
end;
