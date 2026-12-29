#!/usr/bin/env pwsh
#requires -Version 7.0
<#
.SYNOPSIS
  Whorl 统一指纹硬门禁（L1 离线真内核 E2E + L2 第三方 5 站基线），供 pre-push 钩子与 GitHub Actions 共用。
.DESCRIPTION
  - L1：调用 verify-fingerprint-e2e.ps1 -Mode full，必须全部 PASS（exit 0）。
  - L2：调用 detectprobe-baseline.ps1 -Auto（若设置 WHORL_TEST_PROXY 则走代理对齐出口，否则直连），
    对落盘的原始 JSON 按硬门禁项逐一判定：除 PIXELSCAN_PROXY_RELATED 出口 IP 信誉项外全部必须绿，
    必须有有效检测项，仅允许连续两次确认主框架不可达的站点降级。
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
    [switch]$NoTestProxy,
    [switch]$Help
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$PSNativeCommandUseErrorActionPreference = $false
# 门禁全程无头运行，覆盖临时 serve / 窗口设置中的有头默认值
$env:WHORL_WINDOWS_HEADFUL = '0'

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

function Get-BareKernelBaseline([string]$KernelExe, [string]$ProbeExe, [string[]]$BareExtraArgs = @()) {
    # 返回 @{ fonts = [int]|$null; pixelFingerprint = 'green'|'red'|$null }
    $result = @{ fonts = $null; pixelFingerprint = $null }
    $tmpProfile = Join-Path ([IO.Path]::GetTempPath()) ('whorl-bare-fp-' + [guid]::NewGuid().ToString('N'))
    $listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)
    $listener.Start()
    $port = ([System.Net.IPEndPoint]$listener.LocalEndpoint).Port
    $listener.Stop()
    $proc = $null
    try {
        $psi = [System.Diagnostics.ProcessStartInfo]::new()
        $psi.FileName = $KernelExe
        foreach ($a in (@(
            '--headless=new',
            "--remote-debugging-port=$port",
            '--remote-allow-origins=*',
            '--no-first-run',
            '--no-default-browser-check',
            "--user-data-dir=$tmpProfile"
        ) + $BareExtraArgs + @('about:blank'))) { [void]$psi.ArgumentList.Add($a) }
        $psi.UseShellExecute = $false
        $psi.CreateNoWindow = $true
        $proc = [System.Diagnostics.Process]::Start($psi)

        $deadline = [DateTime]::UtcNow.AddSeconds(20)
        $ready = $false
        while ([DateTime]::UtcNow -lt $deadline) {
            try {
                $v = Invoke-RestMethod -Uri "http://127.0.0.1:$port/json/version" -TimeoutSec 2 -NoProxy -ErrorAction Stop
                if ($v.webSocketDebuggerUrl) { $ready = $true; break }
            } catch {}
            Start-Sleep -Milliseconds 250
        }
        if (-not $ready) {
            [Console]::Error.WriteLine('裸核基线: CDP 20s 未就绪')
            return $result
        }
        $bareFile = Join-Path $tmpProfile 'bare-sites.json'
        $psiP = [System.Diagnostics.ProcessStartInfo]::new()
        $psiP.FileName = $ProbeExe
        foreach ($a in @('sites', '--port', "$port", '--sites', 'creepjs,pixelscan', '--json')) { [void]$psiP.ArgumentList.Add($a) }
        $psiP.UseShellExecute = $false
        $psiP.CreateNoWindow = $true
        $psiP.RedirectStandardOutput = $true
        $psiP.RedirectStandardError = $true
        $psiP.StandardOutputEncoding = [Text.UTF8Encoding]::new($false)
        $pP = [System.Diagnostics.Process]::new()
        $pP.StartInfo = $psiP
        [void]$pP.Start()
        $outTask = $pP.StandardOutput.ReadToEndAsync()
        $errTask = $pP.StandardError.ReadToEndAsync()
        [void]$pP.WaitForExit(120000)
        [IO.File]::WriteAllText($bareFile, $outTask.GetAwaiter().GetResult(), [Text.UTF8Encoding]::new($false))
        $bare = Get-Content -LiteralPath $bareFile -Raw -Encoding UTF8 | ConvertFrom-Json -ErrorAction Stop
        foreach ($s in @($bare.sites)) {
            foreach ($it in @($s.items)) {
                if ($it.id -eq 'creepjs.fonts') {
                    $m = [regex]::Match([string]$it.detail, 'load (\d+)/51')
                    if ($m.Success) { $result.fonts = [int]$m.Groups[1].Value }
                } elseif ($it.id -eq 'pixelscan.fingerprint') {
                    $result.pixelFingerprint = if ($it.ok) { 'green' } else { 'red' }
                }
            }
        }
        return $result
    } catch {
        [Console]::Error.WriteLine("裸核基线异常: $($_.Exception.Message)")
        return $result
    } finally {
        if ($null -ne $proc) {
            try { & taskkill.exe /PID $proc.Id /F /T 2>$null | Out-Null } catch {}
            Start-Sleep -Milliseconds 600
        }
        try { Remove-Item -LiteralPath $tmpProfile -Recurse -Force -ErrorAction SilentlyContinue } catch {}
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
    if ($NoTestProxy) { $l2Args += '-NoTestProxy' }
    & pwsh @l2Args
    # detectprobe-baseline exit 1 表示有红项或站点 errors；最终以硬门禁白名单复核落盘的原始 JSON 为准。
    if (-not (Test-Path -LiteralPath $outJson -PathType Leaf)) {
        Write-Error 'L2 未产出有效报告 JSON'
        $failed++
    } else {
        $report = Get-Content -LiteralPath $outJson -Raw -Encoding UTF8 | ConvertFrom-Json
        $errors = @()
        if ($null -ne $report.PSObject.Properties['errors'] -and $null -ne $report.errors) {
            $errors = @($report.errors)
        }
        # 当 creepjs.fonts 或 pixelscan.fingerprint 红时，现场起无指纹裸核测同一台机器的对照基线：
        # 裸核字体数作为 fonts 判绿基准；裸核自身也报 Masking 说明是宿主无 GPU / 环境噪声，而非 Whorl 引入。
        $needBare = $false
        foreach ($site in @($report.sites)) {
            foreach ($item in @($site.items)) {
                if (-not $item.ok -and $item.id -in @('creepjs.fonts', 'pixelscan.fingerprint')) { $needBare = $true }
            }
        }
        $bareFonts = $null
        $barePixelFp = $null
        if ($needBare) {
            $kernelForBare = $Kernel
            if ([string]::IsNullOrWhiteSpace($kernelForBare)) {
                $kernelForBare = (Get-ChildItem -Path (Join-Path $repo 'data\kernel'), (Join-Path $repo 'vendor') -Filter 'aliasmode-chromium*' -Directory -ErrorAction SilentlyContinue |
                    Sort-Object Name -Descending | ForEach-Object { Join-Path $_.FullName 'chrome.exe' } |
                    Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1)
            }
            $probeBin = $Detectprobe
            if ([string]::IsNullOrWhiteSpace($probeBin)) {
                $probeBin = @(
                    (Join-Path $repo 'app\core-rs\target\release\whorl-detectprobe.exe'),
                    (Join-Path $repo 'app\core-rs\target\debug\whorl-detectprobe.exe')
                ) | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
            }
            if ($kernelForBare -and (Test-Path -LiteralPath $probeBin -PathType Leaf)) {
                $bareArgs = @()
                if ($env:WHORL_SWIFTSHADER -in @('1', 'true', 'on', 'yes')) { $bareArgs += '--enable-unsafe-swiftshader' }
                if (-not $NoTestProxy -and -not [string]::IsNullOrWhiteSpace($env:WHORL_TEST_PROXY)) {
                    $bareArgs += ('--proxy-server=' + $env:WHORL_TEST_PROXY.Trim())
                } elseif (-not $NoTestProxy) {
                    foreach ($envF in @((Join-Path $repo '.env.local'), (Join-Path $repo '.env'))) {
                        if (Test-Path -LiteralPath $envF -PathType Leaf) {
                            $mPx = [regex]::Match((Get-Content -LiteralPath $envF -Raw -Encoding UTF8), '(?m)^\s*(?:export\s+)?WHORL_TEST_PROXY\s*=\s*["'']?([^\r\n"'']+)["'']?\s*$')
                            if ($mPx.Success -and -not [string]::IsNullOrWhiteSpace($mPx.Groups[1].Value)) {
                                $bareArgs += ('--proxy-server=' + $mPx.Groups[1].Value.Trim())
                                break
                            }
                        }
                    }
                }
                $bareBase = Get-BareKernelBaseline $kernelForBare $probeBin $bareArgs
                $bareFonts = $bareBase.fonts
                $barePixelFp = $bareBase.pixelFingerprint
            }
            Write-Output "裸核现场对照: fonts=$bareFonts pixelscan.fingerprint=$barePixelFp"
        }

        $bad = [System.Collections.Generic.List[string]]::new()
        if (@($report.sites).Count -eq 0) {
            $bad.Add('没有站点返回有效结果')
        }
        foreach ($site in @($report.sites)) {
            if (@($site.items).Count -eq 0) {
                $bad.Add("检测项为空: $($site.site)")
            }
            # pixelscan.verdict 是其余卡片状态的逻辑与：被豁免的卡片不应导致 verdict 判红。
            $pixelUnexcusedRed = 0
            foreach ($it in @($site.items)) {
                if ($it.ok) { continue }
                $iid = [string]$it.id
                if ($iid -in @('pixelscan.proxy', 'pixelscan.verdict')) { continue }
                if ($iid -eq 'pixelscan.fingerprint' -and $barePixelFp -eq 'red') { continue }
                $pixelUnexcusedRed++
            }
            foreach ($item in @($site.items)) {
                if ($item.ok) { continue }
                $id = [string]$item.id
                # 出口 IP 信誉属网络属性：PixelScan 对机房/代理 IP 恒报 Proxy detected。
                if ($id -eq 'pixelscan.proxy') { continue }
                if ($id -eq 'pixelscan.verdict' -and -not $pixelUnexcusedRed) { continue }
                if ($id -eq 'pixelscan.fingerprint' -and $barePixelFp -eq 'red') { continue }
                if ($id -eq 'creepjs.fonts' -and $null -ne $bareFonts -and $item.detail -match 'load (\d+)/51' -and [int]$Matches[1] -ge $bareFonts -and $bareFonts -ge 1) {
                    continue
                }
                $bad.Add(("{0}: {1}" -f $id, $item.detail))
            }
        }
        $softErrors = @()
        $hardErrors = @()
        foreach ($e in $errors) {
            # 仅两次主框架导航都失败才允许降级，普通超时和判读异常必须硬拦。
            if ([string]$e -clike 'unreachable: navigation_failed: *') {
                $softErrors += $e
            } else {
                $hardErrors += $e
            }
        }
        foreach ($w in $softErrors) {
            Write-Output "WARN site-unreachable（站点超时未出结论，重试后仍失败，跳过该站本次硬判）: $w"
        }
        if ($hardErrors.Count -gt 0 -or $bad.Count -gt 0) {
            foreach ($b in $bad) { Write-Error "L2 RED: $b" -ErrorAction Continue }
            foreach ($e in $hardErrors) { Write-Error "L2 ERROR: $e" -ErrorAction Continue }
            $failed++
        } else {
            $warnNote = if ($softErrors.Count -gt 0) { "（$($softErrors.Count) 个站点超时不可达已降级为 WARN）" } else { '' }
            Write-Output "L2 门禁通过：无未豁免指纹红项$warnNote；原始证据: $outJson"
        }
    }
}

if ($failed -gt 0) {
    Write-Error "指纹门禁未通过（失败层级数=$failed，Mode=$Mode）"
    exit 1
}
Write-Output "指纹门禁全部通过（Mode=$Mode）"
exit 0
