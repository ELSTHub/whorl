#!/usr/bin/env pwsh
#requires -Version 7.0
<#
.SYNOPSIS
  L3 production zero-CDP headful manual verification launcher for Whorl.
.DESCRIPTION
  Creates 1..4 isolated Stealth profiles in a temporary WHORL_HOME (never touches
  repository data\) and opens them in production zero-CDP headful mode (NO --debug-cdp),
  prints verification URLs and a 5-step manual checklist, and cleanly closes/removes
  everything on Enter.
#>

[CmdletBinding()]
param(
    [string]$Whorl = '',
    [string]$Kernel = '',
    [string]$Proxy = '',
    [ValidateRange(1, 4)]
    [int]$Count = 2,
    [string[]]$Urls = @(
        'https://browserleaks.com/ip',
        'https://browserleaks.com/webrtc',
        'https://pixelscan.net/fingerprint-check',
        'https://abrahamjuliot.github.io/creepjs/',
        'https://tls.browserleaks.com/json'
    ),
    [switch]$KeepHome,
    [switch]$Help
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$script:RepoRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))

function Show-Usage {
    @'
open-manual-check.ps1 — Whorl L3 生产零 CDP 有头人工复核一键辅助脚本

用法（仓库根目录）:
  pwsh -NoProfile -File .\scripts\open-manual-check.ps1 [-Count 2] [-Kernel <chrome.exe>] [-Whorl <whorl.exe>] [-Proxy <proxyId>] [-KeepHome]
  pwsh -NoProfile -File .\scripts\open-manual-check.ps1 -Help

参数:
  -Whorl <path>    whorl.exe 路径（默认 target\release 后 target\debug）
  -Kernel <path>   chrome.exe 路径（优先 aliasmode-chromium*，回退 ungoogled-chromium_*）
  -Proxy <value>   可选代理标识（当前 CLI `whorl create --proxy` 接收代理 id；若传入 URL 将在提示中说明如何于控制台绑定真代理做出口校验）
  -Count <1..4>    同时打开的独立 seed 窗口数量（默认 2）
  -Urls <list>     需在窗口中核对的第三方检测站列表
  -KeepHome        退出后保留临时 WHORL_HOME
  -Help            打印帮助并退出 0
'@
}

if ($Help) {
    Show-Usage
    exit 0
}

function Resolve-WhorlExe([string]$Explicit) {
    if (-not [string]::IsNullOrWhiteSpace($Explicit)) {
        if (-not (Test-Path -LiteralPath $Explicit -PathType Leaf)) { throw "指定的 -Whorl 不存在: $Explicit" }
        return (Resolve-Path -LiteralPath $Explicit).Path
    }
    foreach ($rel in @('app\core-rs\target\release\whorl.exe', 'app\core-rs\target\debug\whorl.exe')) {
        $p = Join-Path $script:RepoRoot $rel
        if (Test-Path -LiteralPath $p -PathType Leaf) { return (Resolve-Path -LiteralPath $p).Path }
    }
    throw '未找到 whorl.exe，请先执行 cargo build --manifest-path app\core-rs\Cargo.toml --release -p whorl-cli'
}

function Resolve-KernelExe([string]$Explicit) {
    if (-not [string]::IsNullOrWhiteSpace($Explicit)) {
        if (-not (Test-Path -LiteralPath $Explicit -PathType Leaf)) { throw "指定的 -Kernel 不存在: $Explicit" }
        return (Resolve-Path -LiteralPath $Explicit).Path
    }
    if (-not [string]::IsNullOrWhiteSpace($env:WHORL_KERNEL) -and (Test-Path -LiteralPath $env:WHORL_KERNEL -PathType Leaf)) {
        return (Resolve-Path -LiteralPath $env:WHORL_KERNEL).Path
    }
    $specs = @(
        @{ Base = (Join-Path $script:RepoRoot 'data\kernel'); Filter = 'aliasmode-chromium*' },
        @{ Base = (Join-Path $script:RepoRoot 'vendor'); Filter = 'aliasmode-chromium*' },
        @{ Base = (Join-Path $script:RepoRoot 'data\kernel'); Filter = 'ungoogled-chromium_*' },
        @{ Base = (Join-Path $script:RepoRoot 'vendor'); Filter = 'ungoogled-chromium_*' }
    )
    foreach ($s in $specs) {
        if (-not (Test-Path -LiteralPath $s.Base -PathType Container)) { continue }
        $hit = Get-ChildItem -LiteralPath $s.Base -Directory -Filter $s.Filter -ErrorAction SilentlyContinue |
            Sort-Object Name -Descending |
            ForEach-Object { Join-Path $_.FullName 'chrome.exe' } |
            Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } |
            Select-Object -First 1
        if ($hit) { return (Resolve-Path -LiteralPath $hit).Path }
    }
    throw '未找到可用内核。请先执行 whorl kernel install 159.0.8154.113 或传入 -Kernel <chrome.exe>'
}

$origHome = $env:WHORL_HOME
$origKernel = $env:WHORL_KERNEL
$origKernelDir = $env:WHORL_KERNEL_DIR
$tempHome = ''
$openedIds = [System.Collections.Generic.List[string]]::new()
$whorlExe = ''

try {
    $whorlExe = Resolve-WhorlExe $Whorl
    $kernelExe = Resolve-KernelExe $Kernel
    $vi = (Get-Item -LiteralPath $kernelExe).VersionInfo
    $kVer = if ($vi.ProductVersion) { $vi.ProductVersion.Trim() } else { 'unknown' }

    $tempHome = Join-Path ([IO.Path]::GetTempPath()) ('whorl-manual-l3-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Force -Path $tempHome | Out-Null

    $env:WHORL_HOME = $tempHome
    $env:WHORL_KERNEL = $kernelExe
    Remove-Item Env:WHORL_KERNEL_DIR -ErrorAction SilentlyContinue

    Write-Output '== Whorl L3 Production Zero-CDP Manual Check =='
    Write-Output "whorl:   $whorlExe"
    Write-Output "kernel:  $kernelExe (v$kVer)"
    Write-Output "home:    $tempHome (isolated; real data untouched)"
    Write-Output 'mode:    production zero-CDP + headful (NO --debug-cdp)'
    if (-not [string]::IsNullOrWhiteSpace($Proxy)) {
        if ($Proxy -match '^[a-zA-Z]+://') {
            Write-Output "proxy:   提示 — 当前临时目录为空，CLI `whorl create --proxy` 接收已注册代理 ID 而非直接 URL。如需真代理端到端验证，请在 Whorl 控制台绑定代理并点「出口 IP 与时区对齐」后再以零 CDP 打开。"
        } else {
            Write-Output "proxyId: $Proxy"
        }
    }
    Write-Output ''

    for ($i = 1; $i -le $Count; $i++) {
        $createArgs = @('create', '--name', "manual-check-$i", '--os', 'windows', '--json')
        if (-not [string]::IsNullOrWhiteSpace($Proxy) -and $Proxy -notmatch '^[a-zA-Z]+://') {
            $createArgs += @('--proxy', $Proxy)
        }
        $raw = & $whorlExe @createArgs
        if ($LASTEXITCODE -ne 0) { throw "whorl create 失败 (exit=$LASTEXITCODE)" }
        $created = @($raw | ConvertFrom-Json)
        $id = [string]$created[0].id
        & $whorlExe open $id --headful --detach | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "whorl open $id --headful --detach 失败 (exit=$LASTEXITCODE)" }
        $openedIds.Add($id)
        Write-Output "  [opened] window #$i : $id (zero-CDP headful)"
    }

    Write-Output ''
    Write-Output '建议在各个窗口（及宿主机官方 Chrome 对照组）依次打开以下检测页:'
    foreach ($u in $Urls) { Write-Output "  - $u" }
    Write-Output ''
    Write-Output '5 步人工复核 Checklist:'
    Write-Output '  [1] 双窗互异：两个窗口的 Canvas / WebGL / Audio 哈希不同，且 Cookie / localStorage / IndexedDB 隔离。'
    Write-Output '  [2] 重开稳定：关闭任意窗口后用同一 WHORL_HOME 重开，指纹哈希与时区/语言保持一致。'
    Write-Output '  [3] 出口一致：IP / DNS / WebRTC 无真实本地或直连 IP 泄漏，时区与语言与代理出口地理对齐。'
    Write-Output '  [4] TLS 正常：tls.browserleaks.com/json 呈现正常 Chrome TLS(JA3/JA4) 与 HTTP/2 特征。'
    Write-Output '  [5] 业务实测：打开真实目标业务站确认无验证码风暴、风控拦截或页面功能异常。'
    Write-Output ''
    [void](Read-Host '完成核对后按回车键关闭全部测试窗口并清理临时目录')
} finally {
    try {
        foreach ($id in $openedIds) {
            try { & $whorlExe close $id 2>$null | Out-Null } catch {}
        }
        if (-not [string]::IsNullOrWhiteSpace($tempHome)) {
            $norm = $tempHome.TrimEnd('\')
            $esc = $norm.Replace('\', '\\')
            $alive = @(Get-CimInstance Win32_Process -Filter "Name='chrome.exe'" -ErrorAction SilentlyContinue |
                Where-Object { $_.CommandLine -and ($_.CommandLine -like "*$norm*" -or $_.CommandLine -like "*$esc*") -and $_.CommandLine -notmatch '--type=' })
            foreach ($p in $alive) {
                try { & taskkill.exe /PID $p.ProcessId /F /T 2>$null | Out-Null } catch {}
            }
            if (-not $KeepHome -and (Test-Path -LiteralPath $tempHome)) {
                Remove-Item -LiteralPath $tempHome -Recurse -Force -ErrorAction SilentlyContinue
            }
        }
        if ($null -ne $origHome) { $env:WHORL_HOME = $origHome } else { Remove-Item Env:WHORL_HOME -ErrorAction SilentlyContinue }
        if ($null -ne $origKernel) { $env:WHORL_KERNEL = $origKernel } else { Remove-Item Env:WHORL_KERNEL -ErrorAction SilentlyContinue }
        if ($null -ne $origKernelDir) { $env:WHORL_KERNEL_DIR = $origKernelDir } else { Remove-Item Env:WHORL_KERNEL_DIR -ErrorAction SilentlyContinue }
    } catch {
        Write-Warning "open-manual-check cleanup warning: $($_.Exception.Message)"
    }
}
