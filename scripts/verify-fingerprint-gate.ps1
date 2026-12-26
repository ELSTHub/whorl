#!/usr/bin/env pwsh
#requires -Version 7.0
<#
.SYNOPSIS
  Whorl 统一指纹硬门禁（L1 离线真内核 E2E + L2 第三方 5 站基线），供 pre-push 钩子与 GitHub Actions 共用。
.DESCRIPTION
  - L1：调用 verify-fingerprint-e2e.ps1 -Mode full，必须全部 PASS（exit 0）。
  - L2：调用 detectprobe-baseline.ps1 -Auto（若设置 WHORL_TEST_PROXY 则走代理对齐出口，否则直连），
    对落盘的原始 JSON 按硬门禁项逐一判定：除 PIXELSCAN_PROXY_RELATED 出口 IP 信誉项外全部必须绿，
    且 report.errors 必须为空。
  退出码：0 = 所选层级全部通过；1 = 任意层级失败或环境前置缺失。
#>

[CmdletBinding()]
param(
    [ValidateSet('all', 'l1', 'l2')]
    [string]$Mode = 'all',
    [string]$Whorl = '',
    [string]$Detectprobe = '',
    [string]$Kernel = '',
    [string]$OutDir = '',
    [string]$Sites = '',
    [switch]$Help
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$PSNativeCommandUseErrorActionPreference = $false

$repo = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $repo 'app\evidence\gate'
}
[void][IO.Directory]::CreateDirectory($OutDir)
$stamp = [DateTime]::UtcNow.ToString("yyyyMMdd'T'HHmmss'Z'", [Globalization.CultureInfo]::InvariantCulture)

if ($Help) {
    Write-Output 'Usage: pwsh -NoProfile -File scripts/verify-fingerprint-gate.ps1 [-Mode all|l1|l2] [-Whorl <exe>] [-Detectprobe <exe>] [-Kernel <chrome.exe>] [-OutDir <dir>] [-Sites <csv>]'
    exit 0
}

function Find-File([string]$Explicit, [string[]]$Candidates, [string]$Label) {
    if (-not [string]::IsNullOrWhiteSpace($Explicit)) {
        if (Test-Path -LiteralPath $Explicit -PathType Leaf) { return (Resolve-Path -LiteralPath $Explicit).Path }
        throw "$Label 不存在: $Explicit"
    }
    foreach ($c in $Candidates) {
        if (Test-Path -LiteralPath $c -PathType Leaf) { return (Resolve-Path -LiteralPath $c).Path }
    }
    throw "未找到 $Label，请先执行: cargo build --manifest-path app/core-rs/Cargo.toml --release -p whorl-cli -p whorl-detectprobe"
}

$failed = 0

if ($Mode -in @('all', 'l1')) {
    Write-Output '=== [L1] Offline real-kernel fingerprint E2E (full) ==='
    $l1Args = @('-NoProfile', '-File', (Join-Path $PSScriptRoot 'verify-fingerprint-e2e.ps1'),
        '-Mode', 'full', '-OutDir', (Join-Path $OutDir 'l1'))
    if ($Whorl) { $l1Args += @('-Whorl', $Whorl) }
    if ($Detectprobe) { $l1Args += @('-Detectprobe', $Detectprobe) }
    if ($Kernel) { $l1Args += @('-Kernel', $Kernel) }
    & pwsh @l1Args
    if ($LASTEXITCODE -ne 0) {
        Write-Error "L1 指纹门禁失败 (exit=$LASTEXITCODE)"
        $failed++
    }
}

function Get-BareKernelFontCount([string]$KernelExe, [string]$ProbeExe) {
    # 启动无指纹参数的原生内核到本地空页，再用 whorl-detectprobe sites --sites creepjs 测本机裸核字体加载数。
    $tmpProfile = Join-Path ([IO.Path]::GetTempPath()) ('whorl-bare-fp-' + [guid]::NewGuid().ToString('N'))
    $port = 19280 + (Get-Random -Minimum 0 -Maximum 2000)
    $p = $null
    try {
        $p = Start-Process -FilePath $KernelExe -ArgumentList @(
            "--remote-debugging-port=$port",
            '--remote-allow-origins=*',
            '--no-first-run',
            '--no-default-browser-check',
            "--user-data-dir=$tmpProfile",
            'about:blank'
        ) -PassThru -WindowStyle Normal
        $deadline = [DateTime]::UtcNow.AddSeconds(20)
        $ready = $false
        while ([DateTime]::UtcNow -lt $deadline) {
            try {
                $v = Invoke-RestMethod -Uri "http://127.0.0.1:$port/json/version" -TimeoutSec 2 -NoProxy -ErrorAction Stop
                if ($v.webSocketDebuggerUrl) { $ready = $true; break }
            } catch {}
            Start-Sleep -Milliseconds 250
        }
        if (-not $ready) { return $null }
        $bareOut = & $ProbeExe sites --port $port --sites creepjs --json 2>$null
        $bare = ($bareOut -join "`n") | ConvertFrom-Json
        foreach ($s in @($bare.sites)) {
            foreach ($it in @($s.items)) {
                if ($it.id -eq 'creepjs.fonts' -and $it.detail -match 'load (\d+)/51') {
                    return [int]$Matches[1]
                }
            }
        }
        return $null
    } catch {
        return $null
    } finally {
        if ($null -ne $p) {
            try { & taskkill.exe /PID $p.Id /F /T 2>$null | Out-Null } catch {}
        }
        Remove-Item -LiteralPath $tmpProfile -Recurse -Force -ErrorAction SilentlyContinue
    }
}

if ($Mode -in @('all', 'l2')) {
    Write-Output '=== [L2] External 5-site detectprobe baseline ==='
    $outJson = Join-Path $OutDir ("l2-$stamp.json")
    $l2Args = @('-NoProfile', '-File', (Join-Path $PSScriptRoot 'detectprobe-baseline.ps1'),
        '-Auto', '-Out', $outJson)
    if ($Whorl) { $l2Args += @('-Whorl', $Whorl) }
    if ($Kernel) { $l2Args += @('-Kernel', $Kernel) }
    if ($Sites) { $l2Args += @('-Sites', $Sites) }
    & pwsh @l2Args
    # detectprobe-baseline exit 1 仅表示有红项；最终以硬门禁白名单复核落盘的原始 JSON 为准。
    if (-not (Test-Path -LiteralPath $outJson -PathType Leaf)) {
        Write-Error 'L2 未产出有效报告 JSON'
        $failed++
    } else {
        $report = Get-Content -LiteralPath $outJson -Raw -Encoding UTF8 | ConvertFrom-Json
        $errors = @()
        if ($null -ne $report.PSObject.Properties['errors'] -and $null -ne $report.errors) {
            $errors = @($report.errors)
        }
        # 若 creepjs.fonts 为红，先测本机裸核基线：Win10/Server2022 原生裸核为 12/51（缺 Win11 专属的 Segoe Fluent Icons），Win11 为 13/51。
        $needBareFonts = $false
        foreach ($site in @($report.sites)) {
            foreach ($item in @($site.items)) {
                if (-not $item.ok -and $item.id -eq 'creepjs.fonts') { $needBareFonts = $true }
            }
        }
        $bareFonts = $null
        if ($needBareFonts) {
            $kernelForBare = $Kernel
            if ([string]::IsNullOrWhiteSpace($kernelForBare)) {
                $kernelForBare = (Get-ChildItem -Path (Join-Path $repo 'data\kernel'), (Join-Path $repo 'vendor') -Filter 'aliasmode-chromium*' -Directory -ErrorAction SilentlyContinue |
                    Sort-Object Name -Descending | ForEach-Object { Join-Path $_.FullName 'chrome.exe' } |
                    Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1)
            }
            $probeBin = $Detectprobe
            if ([string]::IsNullOrWhiteSpace($probeBin)) {
                $probeBin = Join-Path $repo 'app\core-rs\target\release\whorl-detectprobe.exe'
            }
            if ($kernelForBare -and (Test-Path -LiteralPath $probeBin -PathType Leaf)) {
                $bareFonts = Get-BareKernelFontCount $kernelForBare $probeBin
            }
            Write-Output "裸核字体对照: bareFonts=$bareFonts"
        }

        $bad = [System.Collections.Generic.List[string]]::new()
        foreach ($site in @($report.sites)) {
            # pixelscan.verdict 是其余卡片状态的逻辑与：除 proxy 卡外其它卡全绿时，verdict 红只由 proxy 引起。
            $pixelOtherRed = @($site.items | Where-Object {
                -not $_.ok -and $_.id -like 'pixelscan.*' -and $_.id -notin @('pixelscan.proxy', 'pixelscan.verdict')
            }).Count -gt 0
            foreach ($item in @($site.items)) {
                if ($item.ok) { continue }
                $id = [string]$item.id
                # 出口 IP 信誉属网络属性：PixelScan 对机房/代理 IP 恒报 Proxy detected。
                if ($id -eq 'pixelscan.proxy') { continue }
                if ($id -eq 'pixelscan.verdict' -and -not $pixelOtherRed) { continue }
                if ($id -eq 'creepjs.fonts' -and $null -ne $bareFonts -and $item.detail -match 'load (\d+)/51' -and [int]$Matches[1] -ge $bareFonts -and $bareFonts -ge 1) {
                    continue
                }
                $bad.Add(("{0}: {1}" -f $id, $item.detail))
            }
        }
        if ($errors.Count -gt 0 -or $bad.Count -gt 0) {
            foreach ($b in $bad) { Write-Error "L2 RED: $b" }
            foreach ($e in $errors) { Write-Error "L2 ERROR: $e" }
            $failed++
        } else {
            Write-Output "L2 门禁通过：除出口 IP 信誉项与裸核一致的字体基线外无红项、无站点 errors；原始证据: $outJson"
        }
    }
}

if ($failed -gt 0) {
    Write-Error "指纹门禁未通过（失败层级数=$failed，Mode=$Mode）"
    exit 1
}
Write-Output "指纹门禁全部通过（Mode=$Mode）"
exit 0
