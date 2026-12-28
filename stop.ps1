# stop.ps1 —— 停止由 start.ps1 / 桌面模式拉起的 Whorl 进程（对应 stop.sh）
#
#   .\stop.ps1           # 杀统一 Whorl.exe（桌面壳 + 内嵌后端）、独立 whorl serve 与内核进程
#   .\stop.ps1 -Force    # 同义（Windows 无优雅信号，统一 taskkill /T /F）
#
# 只认路径归属：进程可执行路径落在本项目 app\core-rs 或 app\desktop-tauri 下的才杀；chrome.exe 只杀
# 命令行里带本数据目录的，不会误伤用户自己的 chrome。

param(
    [switch]$Force,
    [switch]$Help
)

$ErrorActionPreference = "SilentlyContinue"

if ($Help) {
    Get-Content $PSCommandPath | Select-Object -First 8 | ForEach-Object { $_ -replace '^# ?', '' }
    exit 0
}

$Root = Split-Path -Parent $MyInvocation.MyCommand.Path
$Core = (Join-Path $Root "app\core-rs").ToLower()
$Desktop = (Join-Path $Root "app\desktop-tauri").ToLower()
$DataDir = if ($env:WHORL_HOME) { $env:WHORL_HOME } else { Join-Path $Root "data" }
$homeMarker = $DataDir.ToLower()

$killed = 0

# 1) 后端进程：独立 whorl.exe（app\core-rs 下）与统一 Whorl.exe（app\desktop-tauri 下，含桌面壳及其内嵌后端）
Get-CimInstance Win32_Process -Filter "Name = 'whorl.exe' OR Name = 'Whorl.exe'" | Where-Object {
    $_.ExecutablePath -and ($_.ExecutablePath.ToLower().StartsWith($Core) -or $_.ExecutablePath.ToLower().StartsWith($Desktop))
} | ForEach-Object {
    Write-Host "  kill $($_.Name) pid=$($_.ProcessId)"
    & taskkill /PID $_.ProcessId /T /F | Out-Null
    $killed++
}

# 2) 内核 chrome.exe：只杀 command line 带本数据目录的
Get-CimInstance Win32_Process -Filter "Name = 'chrome.exe'" | Where-Object {
    $_.CommandLine -and $_.CommandLine.ToLower().Contains($homeMarker)
} | ForEach-Object {
    Write-Host "  kill kernel chrome.exe pid=$($_.ProcessId)"
    & taskkill /PID $_.ProcessId /T /F | Out-Null
    $killed++
}

Write-Host "  killed=$killed"
exit 0
