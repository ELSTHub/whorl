# win-uninstall.ps1 —— 卸载 win-install.ps1 安装的 Whorl
#
#   .\scripts\win-uninstall.ps1
#   .\scripts\win-uninstall.ps1 -InstallDir "$env:TEMP\whorl-install-test"
#   .\scripts\win-uninstall.ps1 -KeepData          # 保留 %APPDATA%\whorl（壳 userData）
#   .\scripts\win-uninstall.ps1 -Force             # 先停掉从该安装目录启动的进程
#   .\scripts\win-uninstall.ps1 -Help
#
# 做的事：
#   1. 解析并打印将要删除的绝对路径（安装目录 / 开始菜单快捷方式 / 桌面快捷方式 / 卸载登记项 / 用户数据）
#   2. 停止从该安装目录启动的 whorl.exe 进程（-Force 时）
#   3. 删除指向该安装目录的快捷方式（只删 TargetPath 在安装目录内的 Whorl.lnk）
#   4. 删除 HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\whorl（InstallLocation 必须对得上）
#   5. 删除安装目录（含 resources\vendor 指纹内核与 resources\data 后端数据）
#   6. 默认也删除 %APPDATA%\whorl（Electron userData：日志等）；-KeepData 保留它
#
# 数据目录说明：
#   - 壳 userData：%APPDATA%\whorl（Electron app.getPath('userData')，日志在 logs\）
#   - 内置内核：   <安装目录>\resources\vendor\<指纹内核>\（随安装目录一起删除，卸载后需重装才能恢复）
#   - 后端数据：   <安装目录>\resources\data（壳用 `whorl serve --home` 指向这里）
#   - WHORL_HOME 环境变量指定的自定义数据目录不碰，脚本只提示路径。
#
# 安全：拒绝空路径 / 盘符根 / 受保护目录 / 不像 whorl 安装目录的路径；
#       安装目录必须同时有 whorl.exe 和 resources\app\package.json，否则拒绝删除。

param(
    [string]$InstallDir = "",
    [switch]$KeepData,
    [switch]$Force,
    [switch]$Help
)

$ErrorActionPreference = "Stop"

function Fail([string]$msg) {
    [Console]::Error.WriteLine("win-uninstall: $msg")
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

function Assert-SafeDir([string]$dir, [string]$what) {
    if ([string]::IsNullOrWhiteSpace($dir)) { Fail "$what 为空，拒绝删除" }
    $full = Resolve-Abs $dir
    if (-not $full) { Fail "$what 为空，拒绝删除" }
    $root = [IO.Path]::GetPathRoot($full)
    if ($root -and ($full -ieq $root.TrimEnd('\'))) { Fail "拒绝删除盘符根：$full" }
    foreach ($p in Get-ProtectedDirs) {
        if ($p -and ($full -ieq $p)) { Fail "拒绝删除受保护目录：$full" }
    }
    return $full
}

function Test-WhorlInstallDir([string]$dir) {
    if (-not (Test-Path -LiteralPath $dir -PathType Container)) { return $false }
    if (Test-Path -LiteralPath (Join-Path $dir ".git")) { return $false }
    if (-not (Test-Path -LiteralPath (Join-Path $dir "whorl.exe") -PathType Leaf)) { return $false }
    $pkgPath = Join-Path $dir "resources\app\package.json"
    if (-not (Test-Path -LiteralPath $pkgPath -PathType Leaf)) { return $false }
    try {
        $pkg = Get-Content -LiteralPath $pkgPath -Raw | ConvertFrom-Json
        if ([string]$pkg.name -ne "whorl") { return $false }
    } catch { return $false }
    return $true
}

function Get-InstallDir {
    $candidates = @()
    if ($InstallDir) { $candidates += $InstallDir }
    else {
        $manifest = Join-Path $PSScriptRoot "whorl-install.json"
        if (Test-Path -LiteralPath $manifest -PathType Leaf) {
            try {
                $m = Get-Content -LiteralPath $manifest -Raw | ConvertFrom-Json
                if ($m.installDir) { $candidates += [string]$m.installDir }
            } catch { }
        }
        $regPath = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\whorl"
        if (Test-Path -LiteralPath $regPath) {
            try {
                $loc = (Get-ItemProperty -Path $regPath -Name "InstallLocation" -ErrorAction Stop).InstallLocation
                if ($loc) { $candidates += [string]$loc }
            } catch { }
        }
    }
    foreach ($c in $candidates) {
        if (-not $c) { continue }
        $full = Assert-SafeDir $c "安装目录"
        if (Test-WhorlInstallDir $full) { return $full }
        Fail "拒绝卸载：$full 不像 whorl 安装目录（需要 whorl.exe 与 resources\app\package.json，且不可是仓库根）"
    }
    Fail "找不到安装目录（可显式传 -InstallDir；或安装目录里的 whorl-install.json / HKCU 卸载登记项）"
}

$InstallDir = Get-InstallDir
$userDataDir = Resolve-Abs (Join-Path $env:APPDATA "whorl")
$backendDataDir = Join-Path $InstallDir "resources\data"
$startMenuLnk = Join-Path ([Environment]::GetFolderPath("Programs")) "Whorl.lnk"
$desktopLnk = Join-Path ([Environment]::GetFolderPath("Desktop")) "Whorl.lnk"
$regPath = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\whorl"

Write-Host "uninstall: $InstallDir"
Write-Host "shortcut:  $startMenuLnk"
Write-Host "shortcut:  $desktopLnk"
Write-Host "registry:  $regPath"
Write-Host "data:      $backendDataDir (随安装目录删除)"
if ($KeepData) {
    if (Test-Path -LiteralPath $backendDataDir) {
        Write-Host "note:      后端数据在 $backendDataDir，随安装目录一并删除（-KeepData 只保留壳 userData）"
    }
    Write-Host "keepData:  $userDataDir (保留)"
} else {
    Write-Host "userData:  $userDataDir (将删除)"
}
if ($env:WHORL_HOME) {
    Write-Host "note:      WHORL_HOME=$env:WHORL_HOME 不触碰"
}

# 注册表 InstallLocation 必须指向这次要删的目录，否则拒绝（防止删错另一份安装的登记项）。
if (Test-Path -LiteralPath $regPath) {
    $loc = $null
    try { $loc = (Get-ItemProperty -Path $regPath -Name "InstallLocation" -ErrorAction Stop).InstallLocation } catch { }
    if ($loc -and ((Resolve-Abs $loc) -ine $InstallDir)) {
        Fail "拒绝卸载：注册表 InstallLocation=$loc 与本次目标 $InstallDir 不一致"
    }
}

if (Test-Path -LiteralPath $InstallDir) {
    if ($Force) {
        # 只停从该安装目录启动的进程（壳 + Go 后端）；Electron 有多个子进程，杀掉后还要等
        # 文件锁释放，否则 Remove-Item 会报 "Access to the path ... is denied"。
        for ($round = 0; $round -lt 20; $round++) {
            $procs = @(Get-CimInstance Win32_Process -Filter "Name='whorl.exe'" -ErrorAction SilentlyContinue |
                Where-Object { $_.ExecutablePath -and ((Resolve-Abs $_.ExecutablePath) -like "$InstallDir\*") })
            if ($procs.Count -eq 0) { break }
            foreach ($p in $procs) {
                Write-Host "stop:      pid $($p.ProcessId) $($p.ExecutablePath)"
                Stop-Process -Id $p.ProcessId -Force -ErrorAction SilentlyContinue
            }
            Start-Sleep -Milliseconds 500
        }
        $still = @(Get-CimInstance Win32_Process -Filter "Name='whorl.exe'" -ErrorAction SilentlyContinue |
            Where-Object { $_.ExecutablePath -and ((Resolve-Abs $_.ExecutablePath) -like "$InstallDir\*") })
        if ($still.Count -gt 0) {
            Fail "无法停止安装目录里的 whorl.exe（pid $($still.ProcessId -join ', ')）；手动退出后再卸载"
        }
    } else {
        $procs = @(Get-CimInstance Win32_Process -Filter "Name='whorl.exe'" -ErrorAction SilentlyContinue |
            Where-Object { $_.ExecutablePath -and ((Resolve-Abs $_.ExecutablePath) -like "$InstallDir\*") })
        if ($procs.Count -gt 0) {
            Fail "安装目录里有正在运行的 whorl.exe（pid $($procs.ProcessId -join ', ')）；先退出它或加 -Force"
        }
    }
}

function Remove-DirWithRetry([string]$dir, [int]$attempts = 20) {
    for ($i = 0; $i -lt $attempts; $i++) {
        if (-not (Test-Path -LiteralPath $dir)) { return $true }
        try {
            Remove-Item -LiteralPath $dir -Recurse -Force -ErrorAction Stop
            return $true
        } catch {
            if ($i -eq $attempts - 1) { return $false }
            Start-Sleep -Milliseconds 500
        }
    }
    return $false
}

function Remove-WhorlShortcut([string]$lnk) {
    if (-not (Test-Path -LiteralPath $lnk -PathType Leaf)) {
        Write-Host "skip:      $lnk（不存在）"
        return
    }
    $target = $null
    try {
        $sc = (New-Object -ComObject WScript.Shell).CreateShortcut($lnk)
        $target = $sc.TargetPath
    } catch { }
    if (-not $target -or ((Resolve-Abs $target) -notlike "$InstallDir\*")) {
        Write-Host "skip:      $lnk（指向 $target，不是本安装目录）"
        return
    }
    Remove-Item -LiteralPath $lnk -Force
    Write-Host "removed:   $lnk"
}

Remove-WhorlShortcut $startMenuLnk
Remove-WhorlShortcut $desktopLnk

if (Test-Path -LiteralPath $regPath) {
    Remove-Item -Path $regPath -Recurse -Force
    Write-Host "removed:   $regPath"
} else {
    Write-Host "skip:      $regPath（不存在）"
}

if (Test-Path -LiteralPath $InstallDir) {
    if (-not (Remove-DirWithRetry $InstallDir)) {
        [Console]::Error.WriteLine("win-uninstall: 删除安装目录失败（可能文件被占用）：$InstallDir")
        exit 1
    }
    Write-Host "removed:   $InstallDir"
} else {
    Write-Host "skip:      $InstallDir（不存在）"
}

if ($KeepData) {
    Write-Host "kept:      $userDataDir"
} else {
    if (Test-Path -LiteralPath $userDataDir) {
        $safeData = Assert-SafeDir $userDataDir "用户数据目录"
        $expected = Resolve-Abs (Join-Path $env:APPDATA "whorl")
        if ($safeData -ine $expected) { Fail "拒绝删除非预期用户数据目录：$safeData" }
        if (-not (Remove-DirWithRetry $safeData)) {
            [Console]::Error.WriteLine("win-uninstall: 删除用户数据目录失败（可能文件被占用）：$safeData")
            exit 1
        }
        Write-Host "removed:   $safeData"
    } else {
        Write-Host "skip:      $userDataDir（不存在）"
    }
}

$leftover = @()
if (Test-Path -LiteralPath $InstallDir) { $leftover += $InstallDir }
if (Test-Path -LiteralPath $startMenuLnk) { $leftover += $startMenuLnk }
if (Test-Path -LiteralPath $desktopLnk) { $leftover += $desktopLnk }
if (Test-Path -LiteralPath $regPath) { $leftover += $regPath }
if (-not $KeepData -and (Test-Path -LiteralPath $userDataDir)) { $leftover += $userDataDir }
if ($leftover.Count -gt 0) {
    [Console]::Error.WriteLine("win-uninstall: 以下路径未能清理：$($leftover -join '; ')")
    exit 1
}

Write-Host "uninstalled: $InstallDir"
exit 0
