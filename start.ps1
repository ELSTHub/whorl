# start.ps1 —— Whorl Windows 启动脚本（对应 start.sh）
#
#   .\start.ps1                 # Web 控制台（whorl serve --ui app\ui\dist）
#   .\start.ps1 -Mode desktop   # Tauri v2 桌面壳（app\desktop-tauri 存在时）
#   .\start.ps1 -Mode serve     # 只起 Rust 服务（前台，Ctrl-C 退出）
#   .\start.ps1 -Port 52800     # 指定 API 端口（占用则顺延）
#   .\start.ps1 -DataDir C:\data  # 指定数据目录
#
# 与 start.sh 的差异：没有 Xvfb/DISPLAY（Windows 原生窗口），没有 POSIX 进程组
# （子进程由各自的控制台/Job 管理；-Mode serve 是前台进程，Ctrl-C 即退）。

param(
    [ValidateSet("desktop", "web", "serve")]
    [string]$Mode = "web",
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
$UiSrcDir = Join-Path $Root "app\ui"
$UiDir = Join-Path $UiSrcDir "dist"
$DesktopDir = Join-Path $Root "app\desktop-tauri"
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

if ($Mode -eq "desktop" -and -not (Test-Path $DesktopDir)) {
    Say "app\desktop-tauri 不存在，回退到 Web 控制台模式"
    $Mode = "web"
}

switch ($Mode) {
    "serve" {
        Say "前台运行 Rust 服务，Ctrl-C 退出"
        & $CoreBin serve --port $apiPort --home $DataDir
        exit $LASTEXITCODE
    }

    "web" {
        $indexHtml = Join-Path $UiDir "index.html"
        if (-not (Test-Path -LiteralPath $indexHtml)) {
            $npmCmd = Get-Command npm, npm.cmd -ErrorAction SilentlyContinue | Select-Object -First 1
            if (-not $npmCmd) {
                Fail "缺少前端产物 $indexHtml 且本机未找到 npm；请安装 Node.js 后执行：npm --prefix app/ui install && npm --prefix app/ui run build"
            }
            if (-not (Test-Path -LiteralPath (Join-Path $UiSrcDir "node_modules"))) {
                Fail "缺少前端产物 $indexHtml 且未安装前端依赖（$UiSrcDir\node_modules 不存在）；请先运行：npm --prefix app/ui install && npm --prefix app/ui run build"
            }
            Say "未找到 $indexHtml，自动执行 npm --prefix app/ui run build ..."
            & $npmCmd.Source --prefix $UiSrcDir run build
            if ($LASTEXITCODE -ne 0) {
                Fail "前端构建失败（exit $LASTEXITCODE）；可手动排查：npm --prefix app/ui run build"
            }
            if (-not (Test-Path -LiteralPath $indexHtml)) {
                Fail "前端构建后仍未生成 $indexHtml"
            }
        }
        Say "Rust 服务 + 静态前端"
        # Rust 服务自己托管静态前端（--ui），不需要额外的静态服务器
        $url = "http://127.0.0.1:$apiPort/index.html?base=http%3A%2F%2F127.0.0.1%3A$apiPort&key=$key&mock=0"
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
        $shell = Get-ChildItem -Path (Join-Path $DesktopDir "src-tauri\target\release") -Filter "Whorl.exe" -ErrorAction SilentlyContinue | Select-Object -First 1
        if (-not $shell) {
            $shell = Get-ChildItem -Path (Join-Path $DesktopDir "src-tauri\target\release") -Filter "whorl-desktop-tauri.exe" -ErrorAction SilentlyContinue | Select-Object -First 1
        }
        if (-not $shell) {
            Fail "找不到 Tauri 桌面壳（先 cd app\desktop-tauri; cargo build --release --manifest-path src-tauri\Cargo.toml）"
        }
        $env:WHORL_BIN = $CoreBin
        Say "启动 Tauri v2 桌面壳（API 端口 $apiPort）"
        & $shell.FullName
        exit $LASTEXITCODE
    }
}
