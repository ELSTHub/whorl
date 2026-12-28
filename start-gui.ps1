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

$TargetDir = Join-Path $Root "app\desktop-tauri\src-tauri\target"
$ShellBin = @(
    (Join-Path $TargetDir "release\Whorl.exe"),
    (Join-Path $TargetDir "debug\Whorl.exe")
) | Where-Object { Test-Path $_ } | Select-Object -First 1

if (-not $ShellBin) { Show-Fatal "找不到统一可执行文件 Whorl.exe，请先执行 cargo build --release --features tauri/custom-protocol（app\desktop-tauri\src-tauri）。" }

# 1. 彻底退出旧 Whorl（统一可执行文件同时承载桌面壳与内嵌后端；避免关窗进托盘 / 单实例锁拦截新窗口）
Get-Process Whorl -ErrorAction SilentlyContinue | ForEach-Object {
    if ($_.Path -and $_.Path.StartsWith($Root, [System.StringComparison]::OrdinalIgnoreCase)) {
        Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue
    }
}
Start-Sleep -Milliseconds 500

# 2. 清理旧后端（stop.ps1 只匹配本项目产物，不误伤其他程序）
$StopScript = Join-Path $Root "stop.ps1"
if (Test-Path $StopScript) { & $StopScript | Out-Null }

# 3. 显式设置数据目录。统一 Whorl.exe 默认进入桌面模式，并以自身镜像的 CLI 模式拉起内嵌后端。
$env:WHORL_HOME = Join-Path $Root "data"

$proc = Start-Process -FilePath $ShellBin -WorkingDirectory $Root -PassThru
if (-not $proc) { Show-Fatal "启动桌面壳进程失败。" }

# 4. 等主窗口（标题 Whorl）出现后还原并置前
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

Write-Host "Whorl GUI started (PID $($proc.Id))"
exit 0
