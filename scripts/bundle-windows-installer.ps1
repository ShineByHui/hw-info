# 构建 Windows 安装程序（单个 exe），需要 Inno Setup 6.3+。
#
# 与 scripts/bundle-windows.ps1 相互独立：那个产出免安装目录 + zip，
# 这个产出 dist\hw-info-<版本>-win64.exe。
#
# 用法：
#   ./scripts/bundle-windows-installer.ps1
#   ./scripts/bundle-windows-installer.ps1 -SkipBuild      # 复用 target\release\hw-info.exe
#   ./scripts/bundle-windows-installer.ps1 -IsccPath "C:\Program Files (x86)\Inno Setup 6\ISCC.exe"
#
# 安装 Inno Setup：
#   winget install --id JRSoftware.InnoSetup -e
#
# 安装界面与文件清单在 scripts/hw-info.iss 里。

param(
    [switch]$SkipBuild,
    [string]$IsccPath,
    # 首选安装盘（默认 D:）；该盘不是固定磁盘时安装程序会自动退回标准目录。
    [string]$DataDrive
)

$ErrorActionPreference = "Stop"

$Root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
Set-Location $Root

function Find-Iscc {
    param([string]$Explicit)

    if ($Explicit) {
        if (Test-Path $Explicit) { return $Explicit }
        throw "ISCC.exe not found at $Explicit"
    }

    $candidates = @()
    if ($env:LOCALAPPDATA) {
        $candidates += (Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 7\ISCC.exe")
        $candidates += (Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 6\ISCC.exe")
    }
    if ($env:ProgramFiles) {
        $candidates += (Join-Path $env:ProgramFiles "Inno Setup 7\ISCC.exe")
        $candidates += (Join-Path $env:ProgramFiles "Inno Setup 6\ISCC.exe")
    }
    if (${env:ProgramFiles(x86)}) {
        $candidates += (Join-Path ${env:ProgramFiles(x86)} "Inno Setup 7\ISCC.exe")
        $candidates += (Join-Path ${env:ProgramFiles(x86)} "Inno Setup 6\ISCC.exe")
    }

    # 兜底：从卸载信息里取自定义安装位置。
    foreach ($product in @("Inno Setup 7_is1", "Inno Setup 6_is1")) {
        foreach ($hive in @("HKLM:", "HKCU:")) {
            foreach ($key in @("$hive\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\$product",
                               "$hive\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\$product")) {
                if (Test-Path $key) {
                    $location = (Get-ItemProperty -Path $key -Name "InstallLocation" -ErrorAction SilentlyContinue).InstallLocation
                    if ($location) { $candidates += (Join-Path $location "ISCC.exe") }
                }
            }
        }
    }

    foreach ($candidate in $candidates) {
        if ($candidate -and (Test-Path $candidate)) { return $candidate }
    }

    $onPath = Get-Command "ISCC.exe" -ErrorAction SilentlyContinue
    if ($onPath) { return $onPath.Source }

    return $null
}

$Iscc = Find-Iscc -Explicit $IsccPath
if (-not $Iscc) {
    Write-Error "Inno Setup not found. Install it with 'winget install --id JRSoftware.InnoSetup -e' and re-run."
    exit 1
}
Write-Host "ISCC    $Iscc"

$Version = (Select-String -Path "Cargo.toml" -Pattern '^version = "(.*)"').Matches.Groups[1].Value
$Arch = if ($env:PROCESSOR_ARCHITECTURE -eq "ARM64") { "arm64" } else { "x86_64" }
$InnoArch = if ($Arch -eq "arm64") { "winarm64" } else { "win64" }

if (-not $SkipBuild) {
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
}

if (-not (Test-Path "target\release\hw-info.exe")) {
    throw "target\release\hw-info.exe is missing; run without -SkipBuild"
}

if (-not (Test-Path "assets\icon.ico")) {
    throw "assets\icon.ico is missing; regenerate it with: cargo test -- --ignored"
}

# 暂存安装包里的文件。exe 故意不带版本号：开始菜单快捷方式与卸载项
# 必须跨版本指向同一路径（免安装包正好相反）。
$Stage = "dist\installer-stage"
if (Test-Path $Stage) { Remove-Item -Recurse -Force $Stage }
New-Item -ItemType Directory -Path $Stage | Out-Null

Copy-Item "target\release\hw-info.exe" (Join-Path $Stage "hw-info.exe")
Copy-Item "README.md" $Stage

if (-not (Test-Path "dist")) { New-Item -ItemType Directory -Path "dist" | Out-Null }

# 先清掉上一轮的同名安装包，避免误认为这次编译成功。
$Setup = Join-Path $Root "dist\hw-info-$Version-$InnoArch.exe"
if (Test-Path $Setup) { Remove-Item -Force $Setup }

$Defines = @(
    "/DMyAppVersion=$Version",
    "/DOutputDir=$Root\dist",
    "/DMyArch=$InnoArch"
)
if ($DataDrive) { $Defines += "/DDataDrive=$DataDrive" }

& $Iscc @Defines (Join-Path $Root "scripts\hw-info.iss")

if ($null -ne $LASTEXITCODE -and $LASTEXITCODE -ne 0) {
    throw "ISCC failed with exit code $LASTEXITCODE"
}
if (-not (Test-Path $Setup)) {
    throw "ISCC did not produce $Setup; read the compiler output above"
}

$Bytes = (Get-Item $Setup).Length / 1MB
Write-Host ""
Write-Host ("Setup   {0} ({1:N1} MB)" -f $Setup, $Bytes)
Write-Host ("Staged  {0}" -f $Stage)
