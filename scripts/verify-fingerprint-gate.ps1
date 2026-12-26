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
        $bad = [System.Collections.Generic.List[string]]::new()
        foreach ($site in @($report.sites)) {
            foreach ($item in @($site.items)) {
                if ($item.ok) { continue }
                $id = [string]$item.id
                # 出口 IP 信誉与代理检测属网络属性：pixelscan 对任意机房/代理 IP 均报 Proxy detected，
                # 与指纹注入无关（pixelscan.verdict 为 5 卡逻辑与，同样随之翻红）。
                if ($id -eq 'pixelscan.proxy' -or $id -eq 'pixelscan.verdict') { continue }
                $bad.Add(("{0}: {1}" -f $id, $item.detail))
            }
        }
        if ($errors.Count -gt 0 -or $bad.Count -gt 0) {
            foreach ($b in $bad) { Write-Error "L2 RED: $b" }
            foreach ($e in $errors) { Write-Error "L2 ERROR: $e" }
            $failed++
        } else {
            Write-Output "L2 门禁通过：排除出口 IP 信誉项 (pixelscan.proxy/verdict) 后无红项、无站点 errors；原始证据: $outJson"
        }
    }
}

if ($failed -gt 0) {
    Write-Error "指纹门禁未通过（失败层级数=$failed，Mode=$Mode）"
    exit 1
}
Write-Output "指纹门禁全部通过（Mode=$Mode）"
exit 0
