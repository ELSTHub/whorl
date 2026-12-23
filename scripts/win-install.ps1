# win-install.ps1 —— 把目录分发版安装到当前用户（HKCU，不需要管理员）
#
#   .\scripts\win-install.ps1                               # 装到 %LOCALAPPDATA%\Programs\whorl
#   .\scripts\win-install.ps1 -InstallDir C:\Apps\whorl     # 指定安装目录
#   .\scripts\win-install.ps1 -Source .\dist\whorl-win32-x64 -Force -Run
#   .\scripts\win-install.ps1 -DesktopShortcut              # 同时建桌面快捷方式
#   .\scripts\win-install.ps1 -Help
#
# 做的事：
#   1. 把目录分发版（whorl.exe + resources\app\{desktop,ui,core\bin\whorl.exe}，后端为 Rust 构建产物
#      + resources\vendor\<指纹内核>\）复制到安装目录；安装后整棵目录自带内核，不需要联网或手工拷贝
#   2. 写安装标记 whorl-install.json，并把 win-uninstall.ps1 拷进安装目录
#   3. 用 WScript.Shell COM 建开始菜单快捷方式 Whorl.lnk（-DesktopShortcut 再建桌面快捷方式）
#   4. 写 HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\whorl
#      （Windows 设置 → 应用 里可卸载；NoModify/NoRepair）
#   5. 不写系统级位置、不需要管理员；默认安装目录已存在且非空时要 -Force 才覆盖。
#
# 数据位置（卸载脚本按这两个路径处理）：
#   - 壳 userData：%APPDATA%\whorl（Electron 的 app.getPath('userData')，日志等）
#   - 后端数据：   <安装目录>\resources\data（whorl serve --home；WHORL_HOME 有值时以环境变量为准）
# 覆盖安装（-Force）：/MIR 同步包括 resources\vendor 在内的全部文件；只排除旧的 resources\data，旧数据保留。
# 卸载：win-uninstall.ps1 删除整个安装目录（含 resources\vendor 与 resources\data）和 %APPDATA%\whorl。
#

param(
    [string]$Source = "",
    [string]$InstallDir = "",
    [switch]$Force,
    [switch]$Run,
    [switch]$DesktopShortcut,
    [switch]$Help
)

$ErrorActionPreference = "Stop"

function Fail([string]$msg) {
    [Console]::Error.WriteLine("win-install: $msg")
    exit 1
}

if ($Help) {
    foreach ($line in Get-Content -LiteralPath $PSCommandPath) {
        if ($line -notmatch '^#') { break }
        Write-Host ($line -replace '^# ?', '')
    }
    exit 0
}

function Resolve-Abs([string]$p) {
    if ([string]::IsNullOrWhiteSpace($p)) { return "" }
    return [IO.Path]::GetFullPath($p).TrimEnd('\')
}

function Get-ProtectedDirs {
    $list = @()
    foreach ($p in @(
            $env:USERPROFILE, $env:APPDATA, $env:LOCALAPPDATA, $env:TEMP,
            $env:ProgramFiles, ${env:ProgramFiles(x86)}, $env:SystemRoot,
            [Environment]::GetFolderPath("Desktop"),
            [Environment]::GetFolderPath("Programs"),
            [Environment]::GetFolderPath("Personal")
        )) {
        if ($p) { $list += (Resolve-Abs $p) }
    }
    return $list
}

function Assert-SafeTarget([string]$dir) {
    if ([string]::IsNullOrWhiteSpace($dir)) { Fail "安装目录为空，拒绝安装" }
    $full = Resolve-Abs $dir
    if (-not $full) { Fail "安装目录为空，拒绝安装" }
    $root = [IO.Path]::GetPathRoot($full)
    if ($root -and ($full -ieq $root.TrimEnd('\'))) { Fail "拒绝把盘符根 $full 当安装目录" }
    foreach ($p in Get-ProtectedDirs) {
        if ($p -and ($full -ieq $p)) { Fail "拒绝把受保护目录 $full 当安装目录" }
    }
    return $full
}

$Root = Split-Path -Parent $PSScriptRoot
if (-not $Source) { $Source = Join-Path $Root "dist\whorl-win32-x64" }
if (-not $InstallDir) { $InstallDir = Join-Path $env:LOCALAPPDATA "Programs\whorl" }

$Source = Resolve-Abs $Source
if (-not (Test-Path -LiteralPath $Source -PathType Container)) {
    Fail "找不到源目录分发版：$Source（先跑 .\scripts\build-win.ps1）"
}
# 指纹内核目录名与桌面壳/Rust kernelpath 约定一致；安装前就校验，缺了明确报错而不是装完才炸。
$KernelDirName = "ungoogled-chromium_150.0.7871.186-1.1_windows_x64"
$kernelRel = "resources\vendor\$KernelDirName"
foreach ($need in @(
        "whorl.exe",
        "resources\app\package.json",
        "resources\app\desktop\src\main.js",
        "resources\app\ui\index.html",
        "resources\app\core\bin\whorl.exe",
        "$kernelRel\chrome.exe",
        "$kernelRel\chrome.dll"
    )) {
    if (-not (Test-Path -LiteralPath (Join-Path $Source $need) -PathType Leaf)) {
        if ($need -like "resources\vendor\*") {
            Fail "源目录缺少指纹内核：$Source\$need（先重跑 .\scripts\build-win.ps1 且不要用 -SkipKernel）"
        }
        Fail "源目录不像 whorl 目录分发版：缺少 $need（$Source）"
    }
}

$InstallDir = Assert-SafeTarget $InstallDir

if (Test-Path -LiteralPath $InstallDir) {
    $existing = @(Get-ChildItem -LiteralPath $InstallDir -Force -ErrorAction SilentlyContinue)
    if ($existing.Count -gt 0 -and -not $Force) {
        Fail "安装目录已存在且非空：$InstallDir（加 -Force 覆盖安装）"
    }
}

$uninstallerSrc = Join-Path $PSScriptRoot "win-uninstall.ps1"
if (-not (Test-Path -LiteralPath $uninstallerSrc -PathType Leaf)) {
    Fail "找不到卸载脚本：$uninstallerSrc"
}

$pkg = Get-Content -LiteralPath (Join-Path $Source "resources\app\package.json") -Raw | ConvertFrom-Json
$Version = if ($pkg.version) { [string]$pkg.version } else { "0.0.0" }

$userDataDir = Resolve-Abs (Join-Path $env:APPDATA "whorl")
$backendDataDir = Join-Path $InstallDir "resources\data"
$dataDir = if ($env:WHORL_HOME) { Resolve-Abs $env:WHORL_HOME } else { $backendDataDir }

Write-Host "install: $InstallDir"
Write-Host "source:  $Source"
Write-Host "version: $Version"

try {
    New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null

    # 覆盖安装时保留旧的 resources\data（后端数据目录）——镜像复制，但排除它。
    # 源里的 resources\vendor（指纹内核）不在排除项里：覆盖安装会一并更新到最新内核。
    $roboArgs = @($Source, $InstallDir, "/MIR", "/NFL", "/NDL", "/NJH", "/NJS", "/NP", "/R:2", "/W:2")
    if (Test-Path -LiteralPath $backendDataDir) { $roboArgs += @("/XD", $backendDataDir) }
    & robocopy @roboArgs | Out-Host
    $rc = $LASTEXITCODE
    if ($rc -ge 8) { Fail "robocopy 复制失败（退出码 $rc）" }
    foreach ($need in @("whorl.exe", "resources\app\core\bin\whorl.exe", "$kernelRel\chrome.exe", "$kernelRel\chrome.dll")) {
        if (-not (Test-Path -LiteralPath (Join-Path $InstallDir $need) -PathType Leaf)) {
            Fail "安装后校验失败：$InstallDir\$need 不存在（robocopy 退出码 $rc）"
        }
    }

    Copy-Item -LiteralPath $uninstallerSrc -Destination (Join-Path $InstallDir "win-uninstall.ps1") -Force

    $installedAt = (Get-Date).ToString("o")
    $manifest = [ordered]@{
        name         = "whorl"
        version      = $Version
        installedAt  = $installedAt
        installDir   = $InstallDir
        source       = $Source
        kernelDir    = $kernelRel
        dataDir      = $dataDir
        userDataDir  = $userDataDir
        uninstaller  = "win-uninstall.ps1"
    }
    $manifest | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $InstallDir "whorl-install.json") -Encoding UTF8

    $targetExe = Join-Path $InstallDir "whorl.exe"

    $shell = New-Object -ComObject WScript.Shell
    function New-WhorlShortcut([string]$lnkPath) {
        $sc = $shell.CreateShortcut($lnkPath)
        $sc.TargetPath = $targetExe
        $sc.WorkingDirectory = $InstallDir
        $sc.IconLocation = "$targetExe,0"
        $sc.Description = "Whorl"
        $sc.Save()
    }

    $startMenuDir = [Environment]::GetFolderPath("Programs")
    $startMenuLnk = Join-Path $startMenuDir "Whorl.lnk"
    New-WhorlShortcut $startMenuLnk
    Write-Host "shortcut: $startMenuLnk"

    if ($DesktopShortcut) {
        $desktopDir = [Environment]::GetFolderPath("Desktop")
        $desktopLnk = Join-Path $desktopDir "Whorl.lnk"
        New-WhorlShortcut $desktopLnk
        Write-Host "shortcut: $desktopLnk"
    }

    $regPath = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\whorl"
    New-Item -Path $regPath -Force | Out-Null
    $estKB = [int](((Get-ChildItem -LiteralPath $InstallDir -Recurse -File | Measure-Object Length -Sum).Sum) / 1KB)
    $shellExe = "powershell.exe"
    $pwshCmd = Get-Command pwsh.exe -ErrorAction SilentlyContinue
    if ($pwshCmd) { $shellExe = $pwshCmd.Source }
    $uninstallString = "`"$shellExe`" -NoProfile -ExecutionPolicy Bypass -File `"$InstallDir\win-uninstall.ps1`" -InstallDir `"$InstallDir`""

    Set-ItemProperty -Path $regPath -Name "DisplayName"    -Value "Whorl"
    Set-ItemProperty -Path $regPath -Name "DisplayVersion" -Value $Version
    Set-ItemProperty -Path $regPath -Name "InstallLocation" -Value $InstallDir
    Set-ItemProperty -Path $regPath -Name "UninstallString" -Value $uninstallString
    Set-ItemProperty -Path $regPath -Name "Publisher"      -Value "Whorl"
    Set-ItemProperty -Path $regPath -Name "DisplayIcon"    -Value "$targetExe,0"
    Set-ItemProperty -Path $regPath -Name "InstallDate"    -Value (Get-Date -Format "yyyyMMdd")
    New-ItemProperty -Path $regPath -Name "EstimatedSize" -Value $estKB -PropertyType DWord -Force | Out-Null
    New-ItemProperty -Path $regPath -Name "NoModify"      -Value 1 -PropertyType DWord -Force | Out-Null
    New-ItemProperty -Path $regPath -Name "NoRepair"      -Value 1 -PropertyType DWord -Force | Out-Null
    Write-Host "registry: $regPath"

    Write-Host "installed: $InstallDir (version $Version)"
    Write-Host "kernel:    $InstallDir\$kernelRel\chrome.exe"
    Write-Host "data:      $dataDir"
    Write-Host "userData:  $userDataDir"

    if ($Run) {
        Start-Process -FilePath $targetExe -WorkingDirectory $InstallDir
        Write-Host "started: $targetExe"
    }
    exit 0
} catch {
    [Console]::Error.WriteLine("win-install: $($_.Exception.Message)")
    exit 1
}
