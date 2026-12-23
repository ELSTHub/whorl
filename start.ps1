# start.ps1 —— Whorl Windows 启动脚本（对应 start.sh）
#
#   .\start.ps1                 # 桌面壳（Electron，原生窗口）
#   .\start.ps1 -Mode web       # Rust 服务 + 静态前端，打印可点的 URL
#   .\start.ps1 -Mode serve     # 只起 Rust 服务（前台，Ctrl-C 退出）
#   .\start.ps1 -Port 52800     # 指定 API 端口（占用则顺延）
#   .\start.ps1 -DataDir C:\data  # 指定数据目录
#
# 与 start.sh 的差异：没有 Xvfb/DISPLAY（Windows 原生窗口），没有 POSIX 进程组
# （子进程由各自的控制台/Job 管理；-Mode serve 是前台进程，Ctrl-C 即退）。

param(
    [ValidateSet("desktop", "web", "serve")]
    [string]$Mode = "desktop",
    [int]$Port = 52800,
    [string]$DataDir = "",
    [switch]$Help
)

$ErrorActionPreference = "Stop"

if ($Help) {
    Get-Content $PSCommandPath | Select-Object -First 12 | ForEach-Object { $_ -replace '^# ?', '' }
    exit 0
}

$Root = Split-Path -Parent $MyInvocation.MyCommand.Path
$Core = Join-Path $Root "app\core-rs"
$CoreBin = Join-Path $Core "target\release\whorl.exe"
if (-not (Test-Path $CoreBin)) { $CoreBin = Join-Path $Core "target\debug\whorl.exe" }
$UiDir = Join-Path $Root "app\ui"
$DesktopDir = Join-Path $Root "app\desktop"
$LogDir = Join-Path $Root "logs"
$DataDir = if ($DataDir) { $DataDir } elseif ($env:WHORL_HOME) { $env:WHORL_HOME } else { Join-Path $Root "data" }

function Fail($msg) { Write-Host "  x $msg" -ForegroundColor Red; exit 1 }
function Say($msg)  { Write-Host "  $msg" }

if (-not (Test-Path $LogDir)) { New-Item -ItemType Directory -Force -Path $LogDir | Out-Null }
if (-not (Test-Path $DataDir)) { New-Item -ItemType Directory -Force -Path $DataDir | Out-Null }
$env:WHORL_HOME = $DataDir

if (-not (Test-Path $CoreBin)) {
    Fail "找不到 Rust 后端 $CoreBin（先 cd app\core-rs; cargo build --release --bin whorl）"
}

# 端口：被占就顺延（最多试 20 个）
function Get-FreePort([int]$start) {
    for ($p = $start; $p -lt $start + 20; $p++) {
        try {
            $l = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, $p)
            $l.Start(); $l.Stop(); return $p
        } catch { }
    }
    return 0
}
$apiPort = Get-FreePort $Port
if ($apiPort -eq 0) { Fail "端口 $Port..$($Port+19) 全被占用" }
if ($apiPort -ne $Port) { Write-Host "  ! API 端口 $Port 被占，顺延到 $apiPort" -ForegroundColor Yellow }

# 读 api-key（与 start.sh 同一路径：whorl apikey --home）
$key = (& $CoreBin apikey --home $DataDir 2>$null | Select-Object -Last 1)
if (-not $key) { Fail "读不到 api-key（$CoreBin apikey --home $DataDir）" }
$env:WHORL_CORE_PORT = "$apiPort"

switch ($Mode) {
    "serve" {
        Say "前台运行 Rust 服务，Ctrl-C 退出"
        & $CoreBin serve --port $apiPort --home $DataDir
        exit $LASTEXITCODE
    }

    "web" {
        Say "Rust 服务 + 静态前端"
        # Rust 服务自己托管静态前端（--ui），不需要额外的静态服务器
        $url = "http://127.0.0.1:$apiPort/index.html?base=http%3A%2F%2F127.0.0.1%3A$apiPort&key=$key"
        Start-Process -FilePath $CoreBin -ArgumentList @(
            "serve", "--port", "$apiPort", "--home", $DataDir, "--ui", $UiDir
        ) -WorkingDirectory $Core -RedirectStandardOutput (Join-Path $LogDir "serve.log") `
          -RedirectStandardError (Join-Path $LogDir "serve.err.log") -NoNewWindow
        $ok = $false
        for ($i = 0; $i -lt 60; $i++) {
            Start-Sleep -Milliseconds 250
            try {
                $r = Invoke-WebRequest -Uri "http://127.0.0.1:$apiPort/health" -UseBasicParsing -TimeoutSec 2
                if ($r.StatusCode -eq 200) { $ok = $true; break }
            } catch { }
        }
        if (-not $ok) { Fail "服务没起来（见 logs\serve.log）" }
        Say "打开这个 URL 就是真后端数据："
        Say "  $url"
        Say "干净地址（需在页面里手填 key）：http://127.0.0.1:$apiPort/"
        Say "停止：.\stop.ps1"
        exit 0
    }

    "desktop" {
        $electron = Join-Path $DesktopDir "node_modules\electron\dist\electron.exe"
        if (-not (Test-Path $electron)) { $electron = Join-Path $DesktopDir "node_modules\.bin\electron.cmd" }
        if (-not (Test-Path $electron)) { Fail "找不到 Electron（$DesktopDir\node_modules\electron）—— 先 cd $DesktopDir; npm install" }
        $env:WHORL_CORE_PORT = "$apiPort"
        $env:WHORL_USER_DATA = Join-Path $LogDir "electron-profile"
        $env:WHORL_NO_SANDBOX = "1"
        # 环境窗口默认无头（与 start.sh 一致，避免 CSS @media 泄漏真实分辨率）；
        # 需要原生有头窗口时显式设置环境变量 WHORL_WINDOWS_HEADFUL=1（或在启动 Electron 时传 --headful-windows）。
        Say "启动桌面壳（API 端口 $apiPort）"
        Push-Location $DesktopDir
        try { & $electron . --no-sandbox --disable-gpu } finally { Pop-Location }
        exit $LASTEXITCODE
    }
}
