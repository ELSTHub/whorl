# start.ps1 —— Whorl Windows 启动脚本（对应 start.sh）
#
# 统一可执行文件 Whorl.exe（桌面 + 内嵌后端/CLI）优先；未构建时退回独立 whorl.exe。
#
#   .\start.ps1                 # Web 控制台（Whorl CLI serve --ui app\ui\dist）
#   .\start.ps1 -Mode desktop   # 默认桌面模式（Whorl.exe，无参数）
#   .\start.ps1 -Mode serve     # 只起本机服务（前台，Ctrl-C 退出）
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
$UiSrcDir = Join-Path $Root "app\ui"
$UiDir = Join-Path $UiSrcDir "dist"
$DesktopDir = Join-Path $Root "app\desktop-tauri"
$UnifiedBin = Join-Path $DesktopDir "src-tauri\target\release\Whorl.exe"
$LogDir = Join-Path $Root "logs"
$DataDir = if ($DataDir) { $DataDir } elseif ($env:WHORL_HOME) { $env:WHORL_HOME } else { Join-Path $Root "data" }

function Fail($msg) { Write-Host "  x $msg" -ForegroundColor Red; exit 1 }
function Say($msg)  { Write-Host "  $msg" }

if (-not (Test-Path $LogDir)) { New-Item -ItemType Directory -Force -Path $LogDir | Out-Null }
if (-not (Test-Path $DataDir)) { New-Item -ItemType Directory -Force -Path $DataDir | Out-Null }
$env:WHORL_HOME = $DataDir

# CLI 后端：优先统一可执行文件（Whorl CLI <cmd>），否则独立 whorl.exe。
if (Test-Path $UnifiedBin) {
    $CliExe = $UnifiedBin
    $CliPrefix = @("CLI")
} elseif (Test-Path $CoreBin) {
    $CliExe = $CoreBin
    $CliPrefix = @()
} else {
    Fail "找不到可执行文件 $UnifiedBin 或 $CoreBin（先构建 app\desktop-tauri\src-tauri 或 app\core-rs）"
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

# 读 api-key（与 start.sh 同一路径：Whorl CLI apikey --home / whorl apikey --home）
$key = (& $CliExe @CliPrefix apikey --home $DataDir 2>$null | Select-Object -Last 1)
if (-not $key) { Fail "读不到 api-key（$CliExe $($CliPrefix -join ' ') apikey --home $DataDir）" }
$env:WHORL_CORE_PORT = "$apiPort"

if ($Mode -eq "desktop" -and -not (Test-Path $DesktopDir)) {
    Say "app\desktop-tauri 不存在，回退到 Web 控制台模式"
    $Mode = "web"
}

switch ($Mode) {
    "serve" {
        Say "前台运行 Whorl 服务，Ctrl-C 退出"
        & $CliExe @CliPrefix serve --port $apiPort --home $DataDir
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
        Say "Whorl 内嵌服务 + 静态前端"
        # 服务自己托管静态前端（--ui），不需要额外的静态服务器
        $url = "http://127.0.0.1:$apiPort/index.html?base=http%3A%2F%2F127.0.0.1%3A$apiPort&key=$key&mock=0"
        $serveArgs = @($CliPrefix) + @("serve", "--port", "$apiPort", "--home", $DataDir, "--ui", $UiDir)
        Start-Process -FilePath $CliExe -ArgumentList $serveArgs -WorkingDirectory $Root -RedirectStandardOutput (Join-Path $LogDir "serve.log") `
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
        if (-not (Test-Path $UnifiedBin)) {
            Fail "找不到统一可执行文件 $UnifiedBin（先构建：cargo build --release --manifest-path app\desktop-tauri\src-tauri\Cargo.toml --features tauri/custom-protocol）"
        }
        Say "启动 Whorl 桌面模式（默认桌面 + 内嵌后端）"
        & $UnifiedBin
        exit $LASTEXITCODE
    }
}
