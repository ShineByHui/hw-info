# 构建 Windows 分发包。
#
# 用法（在 PowerShell 中）：
#   ./scripts/bundle-windows.ps1
#   $env:PROFILE = "debug"; ./scripts/bundle-windows.ps1
#
# 产物：
#   dist\hw-info-<版本>-windows-<架构>\hw-info-<版本>.exe
#   dist\hw-info-<版本>-windows-<架构>.zip
#
# Cargo 固定输出 target\<profile>\hw-info.exe，版本号只在暂存时附加。
# 程序在代码里绘制窗口图标，exe 本身不带图标资源。
# 状态行保持 ASCII：宿主的控制台编码随系统代码页变化，中文输出在 GBK 与
# UTF-8 终端下表现不一致；注释用中文不受影响。

$ErrorActionPreference = "Stop"

$Root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
Set-Location $Root

$BuildProfile = if ($env:PROFILE) { $env:PROFILE } else { "release" }
$Version = (Select-String -Path "Cargo.toml" -Pattern '^version = "(.*)"').Matches.Groups[1].Value
$Arch = if ($env:PROCESSOR_ARCHITECTURE -eq "ARM64") { "arm64" } else { "x86_64" }
$Stage = "dist\hw-info-$Version-windows-$Arch"
$ExeName = "hw-info-$Version.exe"

if ($BuildProfile -eq "release") {
    cargo build --release
} else {
    cargo build
}
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

if (Test-Path $Stage) { Remove-Item -Recurse -Force $Stage }
New-Item -ItemType Directory -Path $Stage | Out-Null

Copy-Item "target\$BuildProfile\hw-info.exe" (Join-Path $Stage $ExeName)
Copy-Item "README.md" $Stage

$Zip = "$Stage.zip"
if (Test-Path $Zip) { Remove-Item -Force $Zip }
Compress-Archive -Path $Stage -DestinationPath $Zip

$Bytes = (Get-Item (Join-Path $Stage $ExeName)).Length / 1MB
Write-Host ("Bundled {0}" -f $Stage)
Write-Host ("Exe     {0} ({1:N1} MB)" -f $ExeName, $Bytes)
Write-Host ("Zip     {0}" -f $Zip)
