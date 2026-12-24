# start-gui.ps1 —— 重启并弹出 Whorl 桌面管理窗口（Tauri 桌面壳）
# 用法：双击同目录的 start-gui.cmd，或在 PowerShell 中执行：
#   powershell -NoProfile -ExecutionPolicy Bypass -File .\start-gui.ps1

$ErrorActionPreference = "SilentlyContinue"

Add-Type -AssemblyName System.Windows.Forms
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class WhorlWin32 {
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern IntPtr FindWindow(string lpClassName, string lpWindowName);
    [DllImport("user32.dll")]
    public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")]
    public static extern bool ShowWindowAsync(IntPtr hWnd, int nCmdShow);
    [DllImport("user32.dll")]
    public static extern bool BringWindowToTop(IntPtr hWnd);
}
"@

function Show-Fatal($msg) {
    [System.Windows.Forms.MessageBox]::Show($msg, "Whorl 启动失败", "OK", "Error") | Out-Null
    exit 1
}

$Root = $PSScriptRoot
if (-not $Root) { $Root = (Get-Location).Path }

$CoreBin = Join-Path $Root "app\core-rs\target\release\whorl.exe"
if (-not (Test-Path $CoreBin)) { $CoreBin = Join-Path $Root "app\core-rs\target\debug\whorl.exe" }

$TargetDir = Join-Path $Root "app\desktop-tauri\src-tauri\target"
$ShellBin = @(
    (Join-Path $TargetDir "release\whorl-desktop-tauri.exe"),
    (Join-Path $TargetDir "release\Whorl.exe"),
    (Join-Path $TargetDir "debug\whorl-desktop-tauri.exe")
) | Where-Object { Test-Path $_ } | Select-Object -First 1

if (-not $ShellBin) { Show-Fatal "找不到桌面壳程序 whorl-desktop-tauri.exe，请先执行 cargo build --release（app\desktop-tauri\src-tauri）。" }
if (-not (Test-Path $CoreBin)) { Show-Fatal "找不到后端 whorl.exe，请先编译 app\core-rs。" }

# 读取壳配置里的后端端口（默认 52800）
$Port = 52800
$CfgFile = Join-Path $env:APPDATA "io.whorl.desktop\shell-config.json"
if (Test-Path $CfgFile) {
    try {
        $cfg = Get-Content $CfgFile -Raw | ConvertFrom-Json
        if ($cfg.port -and [int]$cfg.port -gt 0) { $Port = [int]$cfg.port }
    } catch {}
}

# 1. 彻底退出旧桌面壳（避免关窗进托盘 / 单实例锁拦截新窗口）
Get-Process whorl-desktop-tauri, Whorl -ErrorAction SilentlyContinue | ForEach-Object {
    if ($_.Path -and $_.Path.StartsWith($Root, [System.StringComparison]::OrdinalIgnoreCase)) {
        Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue
    }
}
Start-Sleep -Milliseconds 500

# 2. 清理旧 whorl serve（stop.ps1 只匹配本项目 app\core-rs 下的 whorl.exe，不误伤其他程序）
$StopScript = Join-Path $Root "stop.ps1"
if (Test-Path $StopScript) { & $StopScript | Out-Null }

# 3. 等后端端口释放，避免壳复用残留旧进程
for ($i = 0; $i -lt 40; $i++) {
    $busy = Get-NetTCPConnection -LocalPort $Port -State Listen -ErrorAction SilentlyContinue
    if (-not $busy) { break }
    Start-Sleep -Milliseconds 250
}

# 4. 显式设置数据目录与后端二进制路径（壳会把 WHORL_HOME 传给 sidecar 和 apikey）
$env:WHORL_HOME = Join-Path $Root "data"
$env:WHORL_BIN = $CoreBin

$proc = Start-Process -FilePath $ShellBin -WorkingDirectory $Root -PassThru
if (-not $proc) { Show-Fatal "启动桌面壳进程失败。" }

# 5. 等主窗口（标题 Whorl）出现后还原并置前
$hwnd = [IntPtr]::Zero
$deadline = (Get-Date).AddSeconds(30)
while ((Get-Date) -lt $deadline) {
    Start-Sleep -Milliseconds 300
    $proc.Refresh()
    if ($proc.HasExited) { Show-Fatal "桌面壳进程提前退出（退出码 $($proc.ExitCode)），请检查日志或重新编译。" }
    $hwnd = [WhorlWin32]::FindWindow($null, "Whorl")
    if ($hwnd -eq [IntPtr]::Zero -and $proc.MainWindowHandle -ne [IntPtr]::Zero) {
        $hwnd = $proc.MainWindowHandle
    }
    if ($hwnd -ne [IntPtr]::Zero) { break }
}

if ($hwnd -eq [IntPtr]::Zero) { Show-Fatal "已启动进程，但 30 秒内未检测到 Whorl 管理窗口。" }

[WhorlWin32]::ShowWindowAsync($hwnd, 9) | Out-Null   # SW_RESTORE
[WhorlWin32]::BringWindowToTop($hwnd) | Out-Null
[WhorlWin32]::SetForegroundWindow($hwnd) | Out-Null

# 6. 简短确认后端健康状态
$healthy = $false
for ($i = 0; $i -lt 20; $i++) {
    try {
        $r = Invoke-WebRequest -Uri "http://127.0.0.1:$Port/health" -UseBasicParsing -TimeoutSec 1
        if ($r.StatusCode -eq 200) { $healthy = $true; break }
    } catch {}
    Start-Sleep -Milliseconds 250
}

Write-Host "Whorl GUI started (PID $($proc.Id), backend port $Port, healthy=$healthy)"
exit 0
