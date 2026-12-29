#!/usr/bin/env pwsh
#requires -Version 7.0
<#
.SYNOPSIS
  L1 offline real-kernel fingerprint regression suite for Whorl.
.DESCRIPTION
  Runs strictly offline (127.0.0.1 only, zero external network requests) inside an
  isolated temporary WHORL_HOME so repository data\ is never modified.

  Covers:
    L1.1  whorl verify <id> --json (hardFail == 0)
    L1.2  whorl-detectprobe offline anti-detection probe (red == 0)
    L1.3  Deep local probe: HTTP headers vs JS, Dedicated Worker consistency,
          pure CSS @media vs screen, Canvas/WebGL/Audio hashes + latency (<1500ms),
          WebRTC local ICE candidates, webdriver absence
    L1.4  Cross-restart determinism (same seed): hashes + UA/screen/tz/lang stable
          and localStorage marker persisted across close/reopen [full mode]
    L1.5  Cross-window isolation (different seeds): localStorage isolated and
          fingerprint signatures distinguishable [full mode]
    L1.6  Production zero-CDP launch checks (port=0, no debugging/automation flags,
          clean close with zero leftover processes)
#>

[CmdletBinding()]
param(
    [string]$Whorl = '',
    [string]$Detectprobe = '',
    [string]$Kernel = '',
    [ValidateSet('quick', 'full')]
    [string]$Mode = 'full',
    [string]$OutDir = '',
    [int]$OpenTimeoutSec = 45,
    [int]$CloseTimeoutSec = 15,
    [switch]$KeepHome,
    [switch]$Help
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$PSNativeCommandUseErrorActionPreference = $false

$script:Repo = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$script:Helper = Join-Path $PSScriptRoot 'verify-fingerprint-e2e-helper.mjs'
$script:Checks = [System.Collections.Generic.List[object]]::new()
$script:LogLines = [System.Collections.Generic.List[string]]::new()
$script:OriginalEnvHome = $env:WHORL_HOME
$script:OriginalEnvKernel = $env:WHORL_KERNEL
$script:OriginalEnvKernelDir = $env:WHORL_KERNEL_DIR
$script:OriginalEnvIpCheckUrl = $env:WHORL_IPCHECK_URL
$script:RunHome = ''

function Show-Usage {
    @'
verify-fingerprint-e2e.ps1 — Whorl L1 离线真内核指纹回归套件（零外网）

用法（仓库根目录）:
  pwsh -NoProfile -File .\scripts\verify-fingerprint-e2e.ps1 [参数]

参数:
  -Whorl <path>        whorl.exe 路径（默认 target\release 后 target\debug）
  -Detectprobe <path>  whorl-detectprobe.exe 路径（默认 target\release 后 target\debug）
  -Kernel <path>       chrome.exe 路径（默认按 WHORL_KERNEL -> data\kernel\aliasmode-*
                       -> vendor\aliasmode-* 自动查找）
  -Mode <quick|full>   quick = L1.1/L1.2/L1.3/L1.6；full = 全部含跨重启稳定与跨窗口隔离（默认 full）
  -OutDir <dir>        证据输出目录（默认 app\evidence\fingerprint-e2e）
  -OpenTimeoutSec <n>  开窗超时秒数（默认 45）
  -CloseTimeoutSec <n> 关窗超时秒数（默认 15）
  -KeepHome            保留临时 WHORL_HOME 供排障
  -Help                打印本帮助并退出 0

退出码:
  0 = 全部检查 PASS；1 = 任意检查 FAIL 或前置条件/运行错误。
'@
}

if ($Help) {
    Show-Usage
    exit 0
}

function Emit([string]$Line) {
    $script:LogLines.Add($Line)
    [Console]::Out.WriteLine($Line)
}

function Add-Check([string]$Name, [bool]$Ok, $Detail = $null) {
    $entry = [ordered]@{
        name   = $Name
        status = if ($Ok) { 'PASS' } else { 'FAIL' }
        detail = $Detail
    }
    $script:Checks.Add($entry)
    $shown = ''
    if ($null -ne $Detail) {
        $raw = if ($Detail -is [string]) { $Detail } else { $Detail | ConvertTo-Json -Compress -Depth 8 }
        $shown = if ($raw.Length -gt 240) { $raw.Substring(0, 240) + '...' } else { $raw }
    }
    Emit ("{0,-4} {1}{2}" -f $entry.status, $Name, $(if ($shown) { "  [$shown]" } else { '' }))
    return $Ok
}

function Resolve-Binary([string]$Explicit, [string[]]$RelCandidates, [string]$Label) {
    if (-not [string]::IsNullOrWhiteSpace($Explicit)) {
        if (-not (Test-Path -LiteralPath $Explicit -PathType Leaf)) {
            throw "$Label 不存在: $Explicit"
        }
        return (Resolve-Path -LiteralPath $Explicit).Path
    }
    foreach ($rel in $RelCandidates) {
        $cand = Join-Path $script:Repo $rel
        if (Test-Path -LiteralPath $cand -PathType Leaf) {
            return (Resolve-Path -LiteralPath $cand).Path
        }
    }
    throw "未找到 $Label。请先构建: cargo build --manifest-path app\core-rs\Cargo.toml --release -p whorl-cli -p whorl-detectprobe"
}

function Resolve-KernelPath([string]$Explicit) {
    if (-not [string]::IsNullOrWhiteSpace($Explicit)) {
        if (-not (Test-Path -LiteralPath $Explicit -PathType Leaf)) {
            throw "指定的 -Kernel 不存在: $Explicit"
        }
        return (Resolve-Path -LiteralPath $Explicit).Path
    }
    if (-not [string]::IsNullOrWhiteSpace($env:WHORL_KERNEL) -and (Test-Path -LiteralPath $env:WHORL_KERNEL -PathType Leaf)) {
        return (Resolve-Path -LiteralPath $env:WHORL_KERNEL).Path
    }
    $searchDirs = @(
        @{ Base = (Join-Path $script:Repo 'data\kernel'); Filter = 'aliasmode-chromium*' },
        @{ Base = (Join-Path $script:Repo 'vendor'); Filter = 'aliasmode-chromium*' }
    )
    foreach ($s in $searchDirs) {
        if (-not (Test-Path -LiteralPath $s.Base -PathType Container)) { continue }
        $hit = Get-ChildItem -LiteralPath $s.Base -Directory -Filter $s.Filter -ErrorAction SilentlyContinue |
            Sort-Object Name -Descending |
            ForEach-Object { Join-Path $_.FullName 'chrome.exe' } |
            Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } |
            Select-Object -First 1
        if ($hit) { return (Resolve-Path -LiteralPath $hit).Path }
    }
    throw "未找到可用 Chromium 内核。请先安装默认内核: whorl kernel install 159.0.8154.113（或通过 -Kernel / WHORL_KERNEL 指定 chrome.exe）"
}

function Get-ExeVersion([string]$Path) {
    $leaf = [IO.Path]::GetFileName($Path)
    if ($leaf -ieq 'chrome.exe') {
        $vi = (Get-Item -LiteralPath $Path).VersionInfo
        if ($vi.ProductVersion) { return $vi.ProductVersion.Trim() }
        if ($vi.FileVersion) { return $vi.FileVersion.Trim() }
    }
    return ''
}

function Get-KernelFlavor([string]$KernelPath, [string]$KernelVer) {
    $l = $KernelPath.ToLowerInvariant()
    if ($l -like '*aliasmode*' -or $l -like '*apostate*') { return 'aliasmode-chromium' }
    if ($KernelVer -match '^159\.') { return 'aliasmode-chromium' }
    return 'unknown'
}

function Invoke-Proc([string]$FilePath, [string[]]$ProcArgs, [int]$TimeoutMs = 45000) {
    $psi = [System.Diagnostics.ProcessStartInfo]::new()
    $psi.FileName = $FilePath
    $psi.WorkingDirectory = $script:Repo
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.RedirectStandardInput = $true
    $utf8 = [Text.UTF8Encoding]::new($false)
    $psi.StandardOutputEncoding = $utf8
    $psi.StandardErrorEncoding = $utf8
    foreach ($a in $ProcArgs) { [void]$psi.ArgumentList.Add([string]$a) }
    $p = [System.Diagnostics.Process]::new()
    $p.StartInfo = $psi
    [void]$p.Start()
    try { $p.StandardInput.Close() } catch {}
    $outTask = $p.StandardOutput.ReadToEndAsync()
    $errTask = $p.StandardError.ReadToEndAsync()
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $exited = $p.WaitForExit($TimeoutMs)
    $timedOut = -not $exited
    if ($timedOut) {
        try { & taskkill.exe /PID $p.Id /F /T 2>$null | Out-Null } catch {}
        try { [void]$p.WaitForExit(3000) } catch {}
    }
    $sw.Stop()
    try { [void][Threading.Tasks.Task]::WaitAll([Threading.Tasks.Task[]]@($outTask, $errTask), 3000) } catch {}
    $stdout = if ($outTask.IsCompleted) { $outTask.Result } else { '' }
    $stderr = if ($errTask.IsCompleted) { $errTask.Result } else { '' }
    $code = if ($exited) { $p.ExitCode } else { -999 }
    $p.Dispose()
    return [pscustomobject]@{
        ExitCode  = $code
        TimedOut  = $timedOut
        ElapsedMs = $sw.ElapsedMilliseconds
        StdOut    = $stdout.TrimEnd()
        StdErr    = $stderr.TrimEnd()
    }
}

function Get-FreeTcpPort {
    $listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)
    $listener.Start()
    $port = ([System.Net.IPEndPoint]$listener.LocalEndpoint).Port
    $listener.Stop()
    return $port
}

function Read-RuntimeSession([string]$HomeDir, [string]$WinId) {
    $rtFile = Join-Path $HomeDir 'runtime.json'
    if (-not (Test-Path -LiteralPath $rtFile -PathType Leaf)) { return $null }
    try {
        $rt = Get-Content -LiteralPath $rtFile -Raw -Encoding UTF8 | ConvertFrom-Json -AsHashtable
        if ($rt -and $rt.Contains('sessions') -and $rt.sessions.Contains($WinId)) {
            return $rt.sessions[$WinId]
        }
    } catch {}
    return $null
}

function Wait-CdpReady([int]$Port, [int]$TimeoutMs = 20000) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $url = "http://127.0.0.1:$Port/json/version"
    while ($sw.ElapsedMilliseconds -lt $TimeoutMs) {
        try {
            $info = Invoke-RestMethod -Uri $url -TimeoutSec 2 -NoProxy -ErrorAction Stop
            if ($info -and $info.webSocketDebuggerUrl) { return $info }
        } catch {}
        Start-Sleep -Milliseconds 200
    }
    return $null
}

function Get-HomeChromes([string]$HomeDir) {
    $norm = $HomeDir.TrimEnd('\')
    $esc = $norm.Replace('\', '\\')
    $all = @(Get-CimInstance Win32_Process -Filter "Name='chrome.exe'" -ErrorAction SilentlyContinue)
    return @($all | Where-Object { $_.CommandLine -and ($_.CommandLine -like "*$norm*" -or $_.CommandLine -like "*$esc*") })
}

function Open-DebugWindow([string]$WhorlExe, [string]$HomeDir, [string]$WinId) {
    $res = Invoke-Proc -FilePath $WhorlExe -ProcArgs @('open', $WinId, '--debug-cdp', '--detach') -TimeoutMs ($OpenTimeoutSec * 1000)
    if ($res.TimedOut -or $res.ExitCode -ne 0) {
        return [pscustomobject]@{ Ok = $false; Port = 0; Detail = "exit=$($res.ExitCode) timedOut=$($res.TimedOut) err=$($res.StdErr)" }
    }
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $rec = $null
    while ($sw.ElapsedMilliseconds -lt ($OpenTimeoutSec * 1000)) {
        $rec = Read-RuntimeSession $HomeDir $WinId
        if ($rec -and [int]$rec.port -gt 0) { break }
        Start-Sleep -Milliseconds 200
    }
    if (-not $rec -or [int]$rec.port -le 0) {
        return [pscustomobject]@{ Ok = $false; Port = 0; Detail = 'runtime.json missing debug-cdp port' }
    }
    $port = [int]$rec.port
    $ver = Wait-CdpReady $port 15000
    if (-not $ver) {
        return [pscustomobject]@{ Ok = $false; Port = $port; Detail = "CDP /json/version not reachable on port $port" }
    }
    return [pscustomobject]@{ Ok = $true; Port = $port; Pid = [int]$rec.pid; Browser = [string]$ver.Browser; Detail = "port=$port pid=$($rec.pid) elapsedMs=$($res.ElapsedMs)" }
}

function Close-WindowClean([string]$WhorlExe, [string]$HomeDir, [string]$WinId) {
    $res = Invoke-Proc -FilePath $WhorlExe -ProcArgs @('close', $WinId) -TimeoutMs ($CloseTimeoutSec * 1000)
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.ElapsedMilliseconds -lt ($CloseTimeoutSec * 1000)) {
        $left = @(Get-HomeChromes $HomeDir)
        $rec = Read-RuntimeSession $HomeDir $WinId
        if ($left.Count -eq 0 -and $null -eq $rec) { break }
        Start-Sleep -Milliseconds 200
    }
    $leftAfter = @(Get-HomeChromes $HomeDir)
    return [pscustomobject]@{
        Ok       = (-not $res.TimedOut -and $res.ExitCode -eq 0 -and $leftAfter.Count -eq 0)
        ExitCode = $res.ExitCode
        Leftover = $leftAfter.Count
        Detail   = "exit=$($res.ExitCode) leftoverChrome=$($leftAfter.Count) elapsedMs=$($res.ElapsedMs)"
    }
}

function Invoke-DeepProbe([int]$CdpPort, [int]$HttpPort, [string]$SetMarker) {
    $nodeArgs = @($script:Helper, '--cdp-port', "$CdpPort", '--http-port', "$HttpPort", '--timeout-ms', '30000')
    if (-not [string]::IsNullOrEmpty($SetMarker)) {
        $nodeArgs += @('--set-marker', $SetMarker)
    }
    $res = Invoke-Proc -FilePath 'node' -ProcArgs $nodeArgs -TimeoutMs 40000
    if ($res.TimedOut -or $res.ExitCode -ne 0) {
        return [pscustomobject]@{ Ok = $false; Data = $null; Detail = "exit=$($res.ExitCode) timedOut=$($res.TimedOut) err=$($res.StdErr)" }
    }
    try {
        $obj = $res.StdOut | ConvertFrom-Json -ErrorAction Stop
        return [pscustomobject]@{ Ok = $true; Data = $obj; Detail = "elapsedMs=$($res.ElapsedMs)" }
    } catch {
        return [pscustomobject]@{ Ok = $false; Data = $null; Detail = "JSON parse error: $($_.Exception.Message)" }
    }
}

$whorlExe = ''
$probeExe = ''
$kernelExe = ''
$kernelVersion = ''
$kernelFlavor = ''
$outDirFull = ''
$jsonPath = ''
$logPath = ''
$samples = [ordered]@{}

try {
    $whorlExe = Resolve-Binary $Whorl @('app\core-rs\target\release\whorl.exe', 'app\core-rs\target\debug\whorl.exe') 'whorl.exe'
    $probeExe = Resolve-Binary $Detectprobe @('app\core-rs\target\release\whorl-detectprobe.exe', 'app\core-rs\target\debug\whorl-detectprobe.exe') 'whorl-detectprobe.exe'
    $kernelExe = Resolve-KernelPath $Kernel
    if (-not (Test-Path -LiteralPath $script:Helper -PathType Leaf)) {
        throw "缺少辅助脚本: $($script:Helper)"
    }
    $kernelVersion = Get-ExeVersion $kernelExe
    $kernelFlavor = Get-KernelFlavor $kernelExe $kernelVersion

    $outDirFull = if ([string]::IsNullOrWhiteSpace($OutDir)) {
        Join-Path $script:Repo 'app\evidence\fingerprint-e2e'
    } else {
        [IO.Path]::GetFullPath($OutDir)
    }
    New-Item -ItemType Directory -Force -Path $outDirFull | Out-Null
    $stamp = [DateTime]::UtcNow.ToString("yyyyMMdd'T'HHmmss'Z'", [Globalization.CultureInfo]::InvariantCulture)
    $jsonPath = Join-Path $outDirFull "l1-$Mode-$stamp.json"
    $logPath = Join-Path $outDirFull "l1-$Mode-$stamp.log"

    $script:RunHome = Join-Path ([IO.Path]::GetTempPath()) ('whorl-l1-e2e-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Force -Path $script:RunHome | Out-Null

    $env:WHORL_HOME = $script:RunHome
    $env:WHORL_KERNEL = $kernelExe
    Remove-Item Env:WHORL_KERNEL_DIR -ErrorAction SilentlyContinue
    # 强制 L1 离线，不触发公网出口探测与分流抖动，保留种子确定性时区与语言
    $env:WHORL_IPCHECK_URL = 'http://127.0.0.1:1/offline'

    Emit '== Whorl L1 Offline Real-Kernel Fingerprint E2E =='
    Emit "mode=$Mode  kernelFlavor=$kernelFlavor  kernelVersion=$kernelVersion"
    Emit "whorl=$whorlExe"
    Emit "detectprobe=$probeExe"
    Emit "kernel=$kernelExe"
    Emit "isolatedHome=$($script:RunHome)"

    # Create window A (explicit seed for deterministic cross-restart verification)
    $createA = Invoke-Proc -FilePath $whorlExe -ProcArgs @('create', '--name', 'l1-win-a', '--os', 'windows', '--seed', '104201', '--json') -TimeoutMs 20000
    $winA = $null
    if ($createA.ExitCode -eq 0 -and -not $createA.TimedOut) {
        try { $arrA = @($createA.StdOut | ConvertFrom-Json); if ($arrA.Count -gt 0) { $winA = [string]$arrA[0].id } } catch {}
    }
    if (-not (Add-Check 'setup.create-window-a' ([bool]$winA) "id=$winA exit=$($createA.ExitCode)")) {
        throw "创建窗口 A 失败: $($createA.StdErr)"
    }

    # L1.1: whorl verify <idA> --json
    $verifyRes = Invoke-Proc -FilePath $whorlExe -ProcArgs @('verify', $winA, '--json') -TimeoutMs 90000
    $verifyJson = $null
    $hardFail = -1
    if ($verifyRes.ExitCode -eq 0 -or $verifyRes.ExitCode -eq 1) {
        try {
            $verifyJson = $verifyRes.StdOut | ConvertFrom-Json -ErrorAction Stop
            if ($null -ne $verifyJson.PSObject.Properties['hardFail']) {
                $hardFail = [int]$verifyJson.hardFail
            } elseif ($null -ne $verifyJson.PSObject.Properties['fail']) {
                $hardFail = [int]$verifyJson.fail
            }
        } catch {}
    }
    $samples.verifyA = $verifyJson
    [void](Add-Check 'l1.1.whorl-verify-hard-green' ($verifyRes.ExitCode -eq 0 -and $hardFail -eq 0) "exit=$($verifyRes.ExitCode) hardFail=$hardFail elapsedMs=$($verifyRes.ElapsedMs)")

    # Reserve one loopback HTTP port so A-run1, A-run2, and B share the exact same origin
    # http://127.0.0.1:<sharedHttpPort> to prove localStorage persistence & cross-window isolation.
    $sharedHttpPort = Get-FreeTcpPort

    # Open window A (debug-CDP) for L1.2 + L1.3
    $openA1 = Open-DebugWindow $whorlExe $script:RunHome $winA
    [void](Add-Check 'l1.2.open-debug-cdp-a1' $openA1.Ok $openA1.Detail)

    $probeA1 = $null
    if ($openA1.Ok) {
        # L1.2: whorl-detectprobe offline probe
        $dpRes = Invoke-Proc -FilePath $probeExe -ProcArgs @('--port', "$($openA1.Port)", '--json', '--timeout', '30') -TimeoutMs 45000
        $dpJson = $null
        $dpRed = -1
        $dpTotal = 0
        try {
            $dpJson = $dpRes.StdOut | ConvertFrom-Json -ErrorAction Stop
            $dpRed = [int]$dpJson.summary.red
            $dpTotal = [int]$dpJson.summary.total
        } catch {}
        $samples.detectprobeA1 = $dpJson
        [void](Add-Check 'l1.2.detectprobe-offline-green' ($dpRes.ExitCode -eq 0 -and $dpRed -eq 0 -and $dpTotal -gt 0) "exit=$($dpRes.ExitCode) total=$dpTotal red=$dpRed")

        $tlsItem = $null
        if ($null -ne $dpJson -and $null -ne $dpJson.PSObject.Properties['items']) {
            $tlsItem = @($dpJson.items | Where-Object { $_.id -eq 'tls.clienthello' }) | Select-Object -First 1
        }
        $tlsOk = ($null -ne $tlsItem -and $tlsItem.ok -eq $true)
        $tlsDetail = if ($null -ne $tlsItem -and $null -ne $tlsItem.PSObject.Properties['detail']) { [string]$tlsItem.detail } else { 'tls.clienthello item missing' }
        [void](Add-Check 'l1.2.detectprobe-tls-clienthello-green' $tlsOk $tlsDetail)

        # L1.3: Deep offline probe on A (run 1)
        $deepA1 = Invoke-DeepProbe -CdpPort $openA1.Port -HttpPort $sharedHttpPort -SetMarker $winA
        [void](Add-Check 'l1.3.deep-probe-a1-ran' $deepA1.Ok $deepA1.Detail)
        if ($deepA1.Ok) {
            $probeA1 = $deepA1.Data
            $samples.probeA1 = $probeA1

            $wdOk = ($null -eq $probeA1.basic.webdriver -or $probeA1.basic.webdriver -eq $false)
            [void](Add-Check 'l1.3.navigator-webdriver-absent' $wdOk "webdriver=$($probeA1.basic.webdriver)")

            $uaMatch = ($null -ne $probeA1.httpHeaders -and [string]$probeA1.httpHeaders.userAgent -eq [string]$probeA1.basic.userAgent)
            $navLangPrimary = (([string]$probeA1.basic.language) -split '[-_]')[0].ToLowerInvariant()
            $hdrLangPrimary = (([string]$probeA1.httpHeaders.acceptLanguage) -split '[,;-]')[0].Trim().ToLowerInvariant()
            $langMatch = ($navLangPrimary -ne '' -and $navLangPrimary -eq $hdrLangPrimary)
            [void](Add-Check 'l1.3.http-headers-match-js' ($uaMatch -and $langMatch) "uaMatch=$uaMatch navLang=$($probeA1.basic.language) hdrAcceptLang=$($probeA1.httpHeaders.acceptLanguage)")

            $w = $probeA1.worker
            $workerOk = (
                $null -ne $w -and
                $null -eq $w.PSObject.Properties['error'] -and
                [string]$w.userAgent -eq [string]$probeA1.basic.userAgent -and
                [string]$w.platform -eq [string]$probeA1.basic.platform -and
                [int]$w.hardwareConcurrency -eq [int]$probeA1.basic.hardwareConcurrency -and
                (([string](@($w.languages) -join ',')) -eq ([string](@($probeA1.basic.languages) -join ',')))
            )
            [void](Add-Check 'l1.3.worker-matches-main-thread' $workerOk "workerUA=$($w.userAgent) workerHC=$($w.hardwareConcurrency) mainHC=$($probeA1.basic.hardwareConcurrency)")

            $css = $probeA1.cssMedia
            $cssOk = ($null -ne $css -and $null -eq $css.PSObject.Properties['error'] -and [bool]$css.cssDeviceWidthMatches -and [bool]$css.cssDeviceHeightMatches -and [bool]$css.jsDeviceWidthMatches -and [bool]$css.jsDeviceHeightMatches)
            [void](Add-Check 'l1.3.pure-css-media-matches-screen' $cssOk "screen=$($probeA1.basic.screen.width)x$($probeA1.basic.screen.height) cssW=$($css.cssDeviceWidthMatches) cssH=$($css.cssDeviceHeightMatches)")

            $canvasMs = [double]$probeA1.canvas.durationMs
            $webglMs = [double]$probeA1.webgl.durationMs
            $perfOk = ($null -eq $probeA1.canvas.PSObject.Properties['error'] -and $null -eq $probeA1.webgl.PSObject.Properties['error'] -and $canvasMs -lt 1500 -and $webglMs -lt 1500)
            [void](Add-Check 'l1.3.canvas-webgl-latency-under-1500ms' $perfOk "canvasMs=$canvasMs webglMs=$webglMs canvasHash=$($probeA1.canvas.dataUrlHash) webglHash=$($probeA1.webgl.readPixelsHash)")

            $audioOk = ($null -eq $probeA1.audio.PSObject.Properties['error'] -and -not [string]::IsNullOrWhiteSpace([string]$probeA1.audio.hash))
            [void](Add-Check 'l1.3.audio-fingerprint-computed' $audioOk "audioHash=$($probeA1.audio.hash) durationMs=$($probeA1.audio.durationMs)")

            $nonLoopIps = @($probeA1.webrtc.nonLoopbackIps)
            $rtcOk = ($nonLoopIps.Count -eq 0)
            [void](Add-Check 'l1.3.webrtc-no-local-ip-leak' $rtcOk "candidateCount=$($probeA1.webrtc.candidateCount) nonLoopbackIps=[$($nonLoopIps -join ',')]")

            $markerWritten = ([string]$probeA1.storage.markerAfter -eq $winA)
            [void](Add-Check 'l1.3.localstorage-marker-written' $markerWritten "before=$($probeA1.storage.markerBefore) after=$($probeA1.storage.markerAfter)")
        }

        $closeA1 = Close-WindowClean $whorlExe $script:RunHome $winA
        [void](Add-Check 'l1.3.close-a1-clean' $closeA1.Ok $closeA1.Detail)
    }

    if ($Mode -eq 'full' -and $null -ne $probeA1) {
        # L1.4: Cross-restart determinism for Window A (same seed)
        $openA2 = Open-DebugWindow $whorlExe $script:RunHome $winA
        [void](Add-Check 'l1.4.reopen-a2-debug-cdp' $openA2.Ok $openA2.Detail)
        if ($openA2.Ok) {
            $deepA2 = Invoke-DeepProbe -CdpPort $openA2.Port -HttpPort $sharedHttpPort -SetMarker ''
            [void](Add-Check 'l1.4.deep-probe-a2-ran' $deepA2.Ok $deepA2.Detail)
            if ($deepA2.Ok) {
                $p2 = $deepA2.Data
                $samples.probeA2 = $p2
                $stableCanvas = ([string]$p2.canvas.dataUrlHash -eq [string]$probeA1.canvas.dataUrlHash -and [string]$p2.canvas.pixelHash -eq [string]$probeA1.canvas.pixelHash)
                $stableWebgl = ([string]$p2.webgl.readPixelsHash -eq [string]$probeA1.webgl.readPixelsHash -and [string]$p2.webgl.renderer -eq [string]$probeA1.webgl.renderer)
                $stableAudio = ([string]$p2.audio.hash -eq [string]$probeA1.audio.hash)
                $stableMeta = (
                    [string]$p2.basic.userAgent -eq [string]$probeA1.basic.userAgent -and
                    [int]$p2.basic.screen.width -eq [int]$probeA1.basic.screen.width -and
                    [int]$p2.basic.screen.height -eq [int]$probeA1.basic.screen.height -and
                    [string]$p2.basic.timezone -eq [string]$probeA1.basic.timezone -and
                    ([string](@($p2.basic.languages) -join ',')) -eq ([string](@($probeA1.basic.languages) -join ','))
                )
                [void](Add-Check 'l1.4.same-seed-canvas-stable' $stableCanvas "run1=$($probeA1.canvas.dataUrlHash)/$($probeA1.canvas.pixelHash) run2=$($p2.canvas.dataUrlHash)/$($p2.canvas.pixelHash)")
                [void](Add-Check 'l1.4.same-seed-webgl-stable' $stableWebgl "run1=$($probeA1.webgl.readPixelsHash) run2=$($p2.webgl.readPixelsHash)")
                [void](Add-Check 'l1.4.same-seed-audio-stable' $stableAudio "run1=$($probeA1.audio.hash) run2=$($p2.audio.hash)")
                [void](Add-Check 'l1.4.same-seed-ua-screen-tz-lang-stable' $stableMeta "tz=$($p2.basic.timezone) screen=$($p2.basic.screen.width)x$($p2.basic.screen.height)")
                [void](Add-Check 'l1.4.localstorage-persisted-across-restart' ([string]$p2.storage.markerBefore -eq $winA) "markerBefore=$($p2.storage.markerBefore) expected=$winA")
            }
            $closeA2 = Close-WindowClean $whorlExe $script:RunHome $winA
            [void](Add-Check 'l1.4.close-a2-clean' $closeA2.Ok $closeA2.Detail)
        }

        # L1.5: Cross-window isolation (Window B with different seed)
        $createB = Invoke-Proc -FilePath $whorlExe -ProcArgs @('create', '--name', 'l1-win-b', '--os', 'windows', '--seed', '908877', '--json') -TimeoutMs 20000
        $winB = $null
        if ($createB.ExitCode -eq 0 -and -not $createB.TimedOut) {
            try { $arrB = @($createB.StdOut | ConvertFrom-Json); if ($arrB.Count -gt 0) { $winB = [string]$arrB[0].id } } catch {}
        }
        [void](Add-Check 'l1.5.create-window-b' ([bool]$winB) "id=$winB exit=$($createB.ExitCode)")
        if ($winB) {
            $openB = Open-DebugWindow $whorlExe $script:RunHome $winB
            [void](Add-Check 'l1.5.open-b-debug-cdp' $openB.Ok $openB.Detail)
            if ($openB.Ok) {
                $deepB = Invoke-DeepProbe -CdpPort $openB.Port -HttpPort $sharedHttpPort -SetMarker $winB
                [void](Add-Check 'l1.5.deep-probe-b-ran' $deepB.Ok $deepB.Detail)
                if ($deepB.Ok) {
                    $pB = $deepB.Data
                    $samples.probeB = $pB
                    $isolatedStorage = ($null -eq $pB.storage.markerBefore -or [string]$pB.storage.markerBefore -eq '')
                    [void](Add-Check 'l1.5.cross-window-localstorage-isolated' $isolatedStorage "winB.markerBefore=$($pB.storage.markerBefore) (must be null/empty)")

                    $diffs = [System.Collections.Generic.List[string]]::new()
                    if ([string]$pB.canvas.dataUrlHash -ne [string]$probeA1.canvas.dataUrlHash) { $diffs.Add('canvas') }
                    if ([string]$pB.webgl.readPixelsHash -ne [string]$probeA1.webgl.readPixelsHash) { $diffs.Add('webgl-pixels') }
                    if ([string]$pB.webgl.renderer -ne [string]$probeA1.webgl.renderer) { $diffs.Add('webgl-renderer') }
                    if ([string]$pB.audio.hash -ne [string]$probeA1.audio.hash) { $diffs.Add('audio') }
                    if ([string]$pB.basic.userAgent -ne [string]$probeA1.basic.userAgent) { $diffs.Add('ua') }
                    if ("$($pB.basic.screen.width)x$($pB.basic.screen.height)" -ne "$($probeA1.basic.screen.width)x$($probeA1.basic.screen.height)") { $diffs.Add('screen') }
                    if ([int]$pB.basic.hardwareConcurrency -ne [int]$probeA1.basic.hardwareConcurrency) { $diffs.Add('hardwareConcurrency') }
                    [void](Add-Check 'l1.5.different-seeds-distinguishable' ($diffs.Count -ge 1) "differingAxes=[$($diffs -join ',')] A.canvas=$($probeA1.canvas.dataUrlHash) B.canvas=$($pB.canvas.dataUrlHash)")
                }
                $closeB = Close-WindowClean $whorlExe $script:RunHome $winB
                [void](Add-Check 'l1.5.close-b-clean' $closeB.Ok $closeB.Detail)
            }
        }
    }

    # L1.6: Production zero-CDP launch checks
    $openZero = Invoke-Proc -FilePath $whorlExe -ProcArgs @('open', $winA, '--detach') -TimeoutMs ($OpenTimeoutSec * 1000)
    $zeroRec = $null
    $zeroChromes = @()
    if (-not $openZero.TimedOut -and $openZero.ExitCode -eq 0) {
        $sw = [Diagnostics.Stopwatch]::StartNew()
        while ($sw.ElapsedMilliseconds -lt ($OpenTimeoutSec * 1000)) {
            $zeroRec = Read-RuntimeSession $script:RunHome $winA
            $zeroChromes = @(Get-HomeChromes $script:RunHome | Where-Object { $_.CommandLine -notmatch '--type=' })
            if ($null -ne $zeroRec -and $zeroChromes.Count -ge 1) { break }
            Start-Sleep -Milliseconds 200
        }
    }
    $zeroCmd = if ($zeroChromes.Count -gt 0) { [string]$zeroChromes[0].CommandLine } else { '' }
    $zeroPortOk = ($null -ne $zeroRec -and [int]$zeroRec.port -eq 0)
    $zeroFlagsClean = (
        $zeroCmd -ne '' -and
        $zeroCmd -notmatch '--remote-debugging-port' -and
        $zeroCmd -notmatch '--remote-debugging-pipe' -and
        $zeroCmd -notmatch '--enable-automation' -and
        $zeroCmd -notmatch '--remote-allow-origins'
    )
    [void](Add-Check 'l1.6.zero-cdp-open-and-port-zero' (-not $openZero.TimedOut -and $openZero.ExitCode -eq 0 -and $zeroPortOk) "exit=$($openZero.ExitCode) elapsedMs=$($openZero.ElapsedMs) port=$(if ($zeroRec) { $zeroRec.port } else { 'none' })")
    [void](Add-Check 'l1.6.zero-cdp-cmdline-clean' $zeroFlagsClean "hasBrowserProc=$($zeroChromes.Count -gt 0)")
    $closeZero = Close-WindowClean $whorlExe $script:RunHome $winA
    [void](Add-Check 'l1.6.zero-cdp-close-clean' $closeZero.Ok $closeZero.Detail)

    $fpDump = Invoke-Proc -FilePath $whorlExe -ProcArgs @('fingerprint', $winA) -TimeoutMs 15000
    [void](Add-Check 'l1.6.fingerprint-dump-has-native-flags' ($fpDump.ExitCode -eq 0 -and $fpDump.StdOut -match '--fingerprint') "exit=$($fpDump.ExitCode)")
} catch {
    [void](Add-Check 'harness.unexpected-error' $false "$($_.Exception.Message)")
} finally {
    try {
        if (-not [string]::IsNullOrWhiteSpace($script:RunHome)) {
            $alive = @(Get-HomeChromes $script:RunHome | Where-Object { $_.CommandLine -notmatch '--type=' })
            foreach ($proc in $alive) {
                try { & taskkill.exe /PID $proc.ProcessId /F /T 2>$null | Out-Null } catch {}
            }
            Start-Sleep -Milliseconds 250
            $rem = @(Get-HomeChromes $script:RunHome)
            foreach ($proc in $rem) {
                try { Stop-Process -Id $proc.ProcessId -Force -ErrorAction SilentlyContinue } catch {}
            }
            if (-not $KeepHome -and (Test-Path -LiteralPath $script:RunHome)) {
                Remove-Item -LiteralPath $script:RunHome -Recurse -Force -ErrorAction SilentlyContinue
            }
        }
        if ($null -ne $script:OriginalEnvHome) { $env:WHORL_HOME = $script:OriginalEnvHome } else { Remove-Item Env:WHORL_HOME -ErrorAction SilentlyContinue }
        if ($null -ne $script:OriginalEnvKernel) { $env:WHORL_KERNEL = $script:OriginalEnvKernel } else { Remove-Item Env:WHORL_KERNEL -ErrorAction SilentlyContinue }
        if ($null -ne $script:OriginalEnvKernelDir) { $env:WHORL_KERNEL_DIR = $script:OriginalEnvKernelDir } else { Remove-Item Env:WHORL_KERNEL_DIR -ErrorAction SilentlyContinue }
        if ($null -ne $script:OriginalEnvIpCheckUrl) { $env:WHORL_IPCHECK_URL = $script:OriginalEnvIpCheckUrl } else { Remove-Item Env:WHORL_IPCHECK_URL -ErrorAction SilentlyContinue }
    } catch {
        Write-Warning "cleanup warning: $($_.Exception.Message)"
    }

    $passed = @($script:Checks | Where-Object { $_.status -eq 'PASS' }).Count
    $failed = @($script:Checks | Where-Object { $_.status -eq 'FAIL' }).Count
    Emit ''
    Emit "SUMMARY: passed=$passed failed=$failed total=$($script:Checks.Count) mode=$Mode kernelFlavor=$kernelFlavor kernelVersion=$kernelVersion"
    if ($failed -gt 0) {
        foreach ($c in @($script:Checks | Where-Object { $_.status -eq 'FAIL' })) {
            Emit "FAILED: $($c.name) -> $($c.detail)"
        }
    }

    if (-not [string]::IsNullOrWhiteSpace($jsonPath)) {
        $report = [ordered]@{
            timestamp     = [DateTime]::UtcNow.ToString('o')
            mode          = $Mode
            kernel        = [ordered]@{ path = $kernelExe; version = $kernelVersion; flavor = $kernelFlavor }
            whorl         = $whorlExe
            detectprobe   = $probeExe
            isolatedHome  = $script:RunHome
            keptHome      = [bool]$KeepHome
            checks        = $script:Checks
            samples       = $samples
            summary       = [ordered]@{ passed = $passed; failed = $failed; total = $script:Checks.Count; exitCode = if ($failed -eq 0) { 0 } else { 1 } }
        }
        $tmpJson = "$jsonPath.$([guid]::NewGuid().ToString('N')).tmp"
        [IO.File]::WriteAllText($tmpJson, ($report | ConvertTo-Json -Depth 16), [Text.UTF8Encoding]::new($false))
        [IO.File]::Move($tmpJson, $jsonPath, $true)
        [IO.File]::WriteAllLines($logPath, $script:LogLines, [Text.UTF8Encoding]::new($false))
        Emit "evidenceJson=$jsonPath"
        Emit "evidenceLog=$logPath"
    }

    if ($failed -gt 0) { exit 1 } else { exit 0 }
}
