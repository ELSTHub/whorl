#!/usr/bin/env pwsh
#requires -Version 7.0
<#
.SYNOPSIS
  End-to-end, isolated-HOME regression of whorl open/close, zero-CDP vs debug-CDP,
  crash recovery, multi-round reuse, and extension pref cleanup.
.DESCRIPTION
  Never writes the repository's real data directory. Every whorl invocation uses a
  dedicated temp WHORL_HOME (or the explicit -Home you supply) and an explicit vendor
  kernel. Evidence JSON + console log are written under app/evidence/prefs/.
.EXAMPLE
  pwsh -NoProfile -File scripts/verify-profile-cycles.ps1
  pwsh -NoProfile -File scripts/verify-profile-cycles.ps1 -OutDir app/evidence/prefs -KeepHome
#>
param(
    [string]$Whorl,
    [Alias('Home')][string]$WhorlHome,
    [string]$OutDir,
    [string]$Kernel,
    [int]$OpenTimeoutSec = 45,
    [int]$CloseTimeoutSec = 15,
    [switch]$KeepHome,
    [switch]$Help
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
$script:Repo = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$script:Checks = [System.Collections.Generic.List[object]]::new()
$script:Rounds = [System.Collections.Generic.List[object]]::new()
$script:LogLines = [System.Collections.Generic.List[string]]::new()
$script:Helper = Join-Path $PSScriptRoot 'profile-prefs-helper.mjs'
$script:OtherId = 'other-ext-id'
$script:OtherMac = 'other-mac'
$script:KeepPref = 'whorlTestKeep'
$script:Warnings = [System.Collections.Generic.List[string]]::new()
$crash = $null
$stable = $null
$originalEnvHome = $env:WHORL_HOME
$originalKernel = $env:WHORL_KERNEL
$originalKernelDir = $env:WHORL_KERNEL_DIR
$originalDebug = $env:WHORL_DESKTOP_DEBUG_CDP

function Show-Usage {
    @'
verify-profile-cycles.ps1 — isolated end-to-end regression for whorl profile cycles

  -Whorl <path>        whorl.exe under test (default: app/core-rs/target/release/whorl.exe)
  -Kernel <path>       kernel chrome.exe (default: auto-discover aliasmode-chromium* in data/kernel or vendor, fallback ungoogled-chromium_*)
  -Home <dir>          isolated WHORL_HOME (default: fresh %TEMP%\whorl-cycle-<guid>)
  -OutDir <dir>        evidence directory (default: app/evidence/prefs)
  -OpenTimeoutSec <n>  readiness / open timeout per attempt (default 45)
  -CloseTimeoutSec <n> close bound (default 15)
  -KeepHome            keep the temp WHORL_HOME after the run
  -Help                print this text

Checks: zero-CDP cycle, close cleanup, debug-CDP cycle, crash recovery,
        3-round stability, detach pipe latency. Exits non-zero on any FAIL.
'@
}
if ($Help) { Show-Usage; exit 0 }
if (-not $Whorl) { $Whorl = Join-Path $script:Repo 'app\core-rs\target\release\whorl.exe' }
if (-not $Kernel) {
    $searchSpecs = @(
        @{ Base = (Join-Path $script:Repo 'data\kernel'); Filter = 'aliasmode-chromium*' },
        @{ Base = (Join-Path $script:Repo 'vendor'); Filter = 'aliasmode-chromium*' },
        @{ Base = (Join-Path $script:Repo 'data\kernel'); Filter = 'ungoogled-chromium_*' },
        @{ Base = (Join-Path $script:Repo 'vendor'); Filter = 'ungoogled-chromium_*' }
    )
    foreach ($spec in $searchSpecs) {
        if (-not (Test-Path -LiteralPath $spec.Base -PathType Container)) { continue }
        $Kernel = Get-ChildItem -LiteralPath $spec.Base -Directory -Filter $spec.Filter -ErrorAction SilentlyContinue |
            Sort-Object Name -Descending |
            ForEach-Object { Join-Path $_.FullName 'chrome.exe' } |
            Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } |
            Select-Object -First 1
        if ($Kernel) { break }
    }
}
if (-not $OutDir) { $OutDir = Join-Path $script:Repo 'app\evidence\prefs' }
if (-not (Test-Path $Whorl)) { Write-Error "whorl.exe not found: $Whorl" }
if (-not $Kernel -or -not (Test-Path $Kernel)) { Write-Error "vendor chrome.exe not found: $Kernel" }
$script:Whorl = (Resolve-Path $Whorl).Path
$script:Kernel = (Resolve-Path $Kernel).Path
$script:OutDir = [IO.Path]::GetFullPath($OutDir)
New-Item -ItemType Directory -Force -Path $script:OutDir | Out-Null
$script:Stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$script:JsonPath = Join-Path $script:OutDir "profile-cycles-$($script:Stamp).json"
$script:LogPath = Join-Path $script:OutDir "profile-cycles-$($script:Stamp).log"
$script:Scratch = Join-Path ([IO.Path]::GetTempPath()) ("whorl-evidence-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path $script:Scratch | Out-Null
$script:WhorlArgs = @()

function Emit([string]$line) {
    $script:LogLines.Add($line)
    [Console]::Out.WriteLine($line)
}
function Save-Log {
    [IO.File]::WriteAllLines($script:LogPath, $script:LogLines, [Text.UTF8Encoding]::new($false))
}
function Check([string]$name, [bool]$ok, $detail = $null) {
    $entry = [ordered]@{ name = $name; status = if ($ok) { 'PASS' } else { 'FAIL' }; detail = $detail }
    $script:Checks.Add($entry)
    $d = ''
    $shown = ''
    if ($null -ne $detail) {
        if ($detail -is [string]) { $d = $detail } else { $d = ($detail | ConvertTo-Json -Compress -Depth 8) }
        $shown = if ($d.Length -gt 280) { $d.Substring(0, 280) + '…' } else { $d }
    }
    Emit ("{0} {1}{2}" -f $entry.status, $name, $(if ($shown) { "  [$shown]" } else { '' }))
    return $ok
}
function Get-ShortSha([string]$path) {
    return (Get-FileHash -Algorithm SHA256 -Path $path).Hash.ToLowerInvariant()
}
function Get-Version([string]$exe) {
    $leaf = [IO.Path]::GetFileName($exe)
    if ($leaf -ieq 'chrome.exe') {
        $vi = (Get-Item -LiteralPath $exe).VersionInfo
        if ($vi.ProductVersion) { return $vi.ProductVersion.Trim() }
        if ($vi.FileVersion) { return $vi.FileVersion.Trim() }
    }
    try {
        $o = & $exe --version 2>$null | Select-Object -First 1
        return "$o".Trim()
    } catch { return $null }
}
function Get-DirSize([string]$dir) {
    if (-not (Test-Path $dir)) { return 0 }
    return [int64]((Get-ChildItem -LiteralPath $dir -Recurse -Force -File -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum)
}
function Get-ProfileChromes([string]$homePath) {
    $homePath = $homePath.TrimEnd('\')
    $all = @(Get-CimInstance Win32_Process -Filter "Name='chrome.exe'" -ErrorAction SilentlyContinue)
    $normHome = $homePath.Replace('\', '\\')
    return @($all | Where-Object { $_.CommandLine -and ($_.CommandLine -like "*$homePath*" -or $_.CommandLine -like "*$normHome*") })
}
function Get-TreePids([int]$rootPid) {
    $all = @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue)
    $set = [System.Collections.Generic.HashSet[int]]::new()
    [void]$set.Add($rootPid)
    $changed = $true
    while ($changed) {
        $changed = $false
        foreach ($p in $all) {
            if ($set.Contains([int]$p.ParentProcessId) -and -not $set.Contains([int]$p.ProcessId)) {
                [void]$set.Add([int]$p.ProcessId); $changed = $true
            }
        }
    }
    return @($set)
}
function Invoke-Process([string]$FilePath, [string[]]$ProcessArgs, [int]$TimeoutMs = 30000) {
    $psi = [System.Diagnostics.ProcessStartInfo]::new()
    $psi.FileName = $FilePath
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.RedirectStandardInput = $true
    $psi.CreateNoWindow = $true
    $psi.StandardOutputEncoding = [Text.UTF8Encoding]::new($false)
    $psi.StandardErrorEncoding = [Text.UTF8Encoding]::new($false)
    foreach ($a in $ProcessArgs) { [void]$psi.ArgumentList.Add([string]$a) }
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
        try { $p.WaitForExit(3000) | Out-Null } catch {}
    }
    $sw.Stop()
    try { [void][Threading.Tasks.Task]::WaitAll([Threading.Tasks.Task[]]@($outTask, $errTask), 3000) } catch {}
    $out = if ($outTask.IsCompleted) { $outTask.Result } else { '' }
    $err = if ($errTask.IsCompleted) { $errTask.Result } else { '' }
    $code = if ($exited) { $p.ExitCode } else { -999 }
    $p.Dispose()
    return [pscustomobject]@{ ExitCode = $code; TimedOut = $timedOut; ElapsedMs = $sw.ElapsedMilliseconds; StdOut = $out.TrimEnd(); StdErr = $err.TrimEnd() }
}
function Invoke-Whorl([string[]]$CommandArgs, [int]$TimeoutMs = 30000) {
    return Invoke-Process -FilePath $script:Whorl -ProcessArgs $CommandArgs -TimeoutMs $TimeoutMs
}
function Read-Runtime([string]$homePath) {
    $p = Join-Path $homePath 'runtime.json'
    if (-not (Test-Path $p)) { return $null }
    try { return Get-Content -LiteralPath $p -Raw -Encoding utf8 | ConvertFrom-Json -AsHashtable } catch { return $null }
}
function Get-RuntimeRecord([string]$homePath, [string]$id) {
    $rt = Read-Runtime $homePath
    if ($null -eq $rt -or -not $rt.Contains('sessions')) { return $null }
    if ($rt.sessions.Contains($id)) { return $rt.sessions[$id] }
    return $null
}
function Get-Windows([string]$homePath, [string]$id) {
    $all = Get-ProfileChromes $homePath
    $browser = @($all | Where-Object { $_.CommandLine -notmatch '--type=' -and ($_.CommandLine -like "*$id*") })
    if ($browser.Count -eq 0) {
        $browser = @($all | Where-Object { $_.CommandLine -notmatch '--type=' -and $_.CommandLine -like "*$homePath*" })
    }
    return [pscustomobject]@{ All = $all; Browser = $browser; Children = @($all | Where-Object { $_.CommandLine -match '--type=' }) }
}
function Get-Tail([string]$text, [int]$lines = 14) {
    if (-not $text) { return '' }
    return ((($text -split "`r?`n") | Select-Object -Last $lines) -join "`n")
}
function Wait-For([scriptblock]$Probe, [int]$TimeoutMs, [int]$IntervalMs = 200) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($true) {
        $v = & $Probe
        if ($v) { return [pscustomobject]@{ Ok = $true; ElapsedMs = $sw.ElapsedMilliseconds; Value = $v } }
        if ($sw.ElapsedMilliseconds -ge $TimeoutMs) { return [pscustomobject]@{ Ok = $false; ElapsedMs = $sw.ElapsedMilliseconds; Value = $null } }
        Start-Sleep -Milliseconds $IntervalMs
    }
}
function Invoke-Helper([string]$Action, [string]$profileDir, [string]$whorlId, [string]$beforePath) {
    $a = @($script:Helper, $Action, '--profile', $profileDir)
    if ($whorlId) { $a += @('--whorl-id', $whorlId) }
    if ($beforePath) { $a += @('--before', $beforePath) }
    return Invoke-Process -FilePath 'node' -ProcessArgs $a -TimeoutMs 20000
}
function Get-ExtState([string]$profileDir, [string]$homePath, [string]$id) {
    $extDir = Join-Path $profileDir 'whorl-inject-ext'
    $lock = "$extDir.lock"
    $files = @()
    if (Test-Path $extDir) { $files = @(Get-ChildItem -LiteralPath $extDir -File -Force -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Name | Sort-Object) }
    $manifest = $null
    if (Test-Path (Join-Path $extDir 'manifest.json')) {
        try { $manifest = Get-Content -LiteralPath (Join-Path $extDir 'manifest.json') -Raw -Encoding utf8 | ConvertFrom-Json -AsHashtable } catch { $manifest = $null }
    }
    $state = [ordered]@{
        extDirExists = (Test-Path -LiteralPath $extDir)
        lockExists = (Test-Path -LiteralPath $lock)
        files = $files
        manifestParsed = ($null -ne $manifest)
        manifestVersion = if ($manifest) { $manifest.manifest_version } else { $null }
        permissions = if ($manifest -and $manifest.permissions) { @($manifest.permissions) } else { @() }
        hostPermissions = if ($manifest -and $manifest.host_permissions) { @($manifest.host_permissions) } else { @() }
        serviceWorker = if ($manifest -and $manifest.background) { $manifest.background.service_worker } else { $null }
        contentScripts = if ($manifest -and $manifest.content_scripts) { @($manifest.content_scripts | ForEach-Object { [ordered]@{ js = @($_.js); world = $_.world; runAt = $_.run_at } }) } else { @() }
        swHasExecuteScript = $false
        bridgeSize = 0
        swSize = 0
    }
    if (Test-Path (Join-Path $extDir 'sw.js')) {
        $state.swSize = (Get-Item -LiteralPath (Join-Path $extDir 'sw.js')).Length
        $state.swHasExecuteScript = [bool](Select-String -LiteralPath (Join-Path $extDir 'sw.js') -Pattern 'chrome\.scripting\.executeScript' -Quiet)
    }
    if (Test-Path (Join-Path $extDir 'bridge.js')) { $state.bridgeSize = (Get-Item -LiteralPath (Join-Path $extDir 'bridge.js')).Length }
    return $state
}
function Get-ProfileDir([string]$homePath, [string]$id) { return (Join-Path $homePath "profiles\$id") }
function Wait-ProfilePrefs([string]$profileDir, [int]$timeoutMs = 15000) {
    $p1 = Join-Path $profileDir 'Default\Preferences'
    $p2 = Join-Path $profileDir 'Default\Secure Preferences'
    $r = Wait-For { (Test-Path -LiteralPath $p1) -and (Test-Path -LiteralPath $p2) } $timeoutMs 200
    if ($r.Ok) { Start-Sleep -Milliseconds 700 }  # Chrome flushes 1-2 pref blobs shortly after creation
    return $r.Ok
}
function Get-CurrentWhorlId([string]$profileDir) {
    $snap = Invoke-Helper 'inspect' $profileDir ''
    if ($snap.ExitCode -ne 0) { return $null }
    try { $o = $snap.StdOut | ConvertFrom-Json -AsHashtable } catch { return $null }
    return $o
}
function Assert-Cmdline($checkBase, [string]$cmdline, [string]$extDir, [string]$mode, $rec) {
    $absent = @('--remote-debugging-port', '--enable-automation', '--no-sandbox', '--enable-unsafe-swiftshader', '--remote-allow-origins')
    $present = @()
    if ($mode -eq 'zero-cdp') {
        foreach ($t in $absent) {
            $found = ($cmdline -match [regex]::Escape($t))
            [void](Check "$checkBase.cmdline-absent:$t" (-not $found) $(if ($found) { "FOUND in cmdline" } else { 'absent' }))
        }
        $foundExt = [bool]($cmdline -like "*--load-extension=$extDir*")
        [void](Check "$checkBase.cmdline-load-extension-exact" $foundExt "--load-extension=$extDir")
        $hasExcept = [bool]($cmdline -match [regex]::Escape('--disable-extensions-except'))
        [void](Check "$checkBase.cmdline-no-disable-extensions-except" (-not $hasExcept) $(if ($hasExcept) { "FOUND --disable-extensions-except in cmdline" } else { 'absent' }))
        $portZero = ($null -ne $rec -and [int]$rec.port -eq 0)
        [void](Check "$checkBase.runtime-port-zero" $portZero $(if ($rec) { "port=$($rec.port) pid=$($rec.pid) injectionMode=$($rec.injectionMode)" } else { 'no runtime record' }))
    } elseif ($mode -eq 'debug-cdp') {
        foreach ($t in @('--enable-automation', '--no-sandbox', '--enable-unsafe-swiftshader')) {
            $found = ($cmdline -match [regex]::Escape($t))
            [void](Check "$checkBase.cmdline-absent:$t" (-not $found) $(if ($found) { "FOUND in cmdline" } else { 'absent' }))
        }
        $port = if ($rec) { [int]$rec.port } else { 0 }
        $hasPort = ($port -gt 0 -and $cmdline -like "*--remote-debugging-port=$port*")
        [void](Check "$checkBase.cmdline-has-remote-debugging-port" $hasPort "--remote-debugging-port=$port")
        $hasOrigins = ($cmdline -match '--remote-allow-origins=http://127\.0\.0\.1:\d+')
        [void](Check "$checkBase.cmdline-has-remote-allow-origins" $hasOrigins $(if ($hasOrigins) { ([regex]::Match($cmdline, '--remote-allow-origins=\S+')).Value } else { 'missing' }))
        $foundExt = [bool]($cmdline -like "*--load-extension=$extDir*")
        [void](Check "$checkBase.cmdline-load-extension-legacy" $foundExt "--load-extension=$extDir")
    }
}
function Invoke-OpenAndInspect {
    param([string]$RoundLabel, [string]$HomePath, [string]$Id, [string]$Mode, [switch]$ExpectStaleBefore)
    $profile = Get-ProfileDir $HomePath $Id
    $extDir = Join-Path $profile 'whorl-inject-ext'
    $round = [ordered]@{
        label = $RoundLabel; mode = $Mode; at = (Get-Date).ToString('o'); id = $Id; profile = $profile
        open = $null; readiness = [ordered]@{}; cmdline = [ordered]@{}; ext = $null; prefsBefore = $null
        close = $null; cleanup = $null; staleRecovery = $null
    }
    $openArgs = @('open', '--detach')
    if ($Mode -eq 'debug-cdp') { $openArgs += '--debug-cdp' }
    $openArgs += $Id
    $attemptCount = 0
    $openResult = $null
    $deadline = [DateTime]::UtcNow.AddSeconds($OpenTimeoutSec + 5)
    while ($true) {
        $attemptCount++
        $beforeRec = Get-RuntimeRecord $HomePath $Id
        $openResult = Invoke-Whorl -CommandArgs $openArgs -TimeoutMs ($OpenTimeoutSec * 1000)
        $elapsedOpen = $openResult.ElapsedMs
        $round.openAttempts = $attemptCount
        if ($openResult.TimedOut -or $openResult.ExitCode -ne 0) { break }
        $recAfter = Get-RuntimeRecord $HomePath $Id
        if ($null -ne $recAfter) { break }
        if ([DateTime]::UtcNow -ge $deadline) { break }
        Start-Sleep -Milliseconds 250
    }
    $round.open = [ordered]@{
        command = ($openArgs -join ' '); attempts = $attemptCount; exitCode = $openResult.ExitCode; timedOut = $openResult.TimedOut; elapsedMs = $openResult.ElapsedMs
        stdout = $openResult.StdOut; stderr = $openResult.StdErr
    }
    [void](Check "$RoundLabel.open-exit0" (-not $openResult.TimedOut -and $openResult.ExitCode -eq 0) "exit=$($openResult.ExitCode) elapsedMs=$($openResult.ElapsedMs) attempts=$attemptCount")
    if ($openResult.ExitCode -ne 0 -or $openResult.TimedOut) {
        $logPath = Join-Path $HomePath "logs\$Id.log"
        $logTail = if (Test-Path $logPath) { Get-Tail ([IO.File]::ReadAllText($logPath)) 20 } else { '' }
        Emit "  whorl stdout tail:`n$(Get-Tail $openResult.StdOut 20)`n  whorl stderr tail:`n$(Get-Tail $openResult.StdErr 20)`n  kernel log tail:`n$logTail"
        $round.close = $null
        $script:Rounds.Add($round)
        return $round
    }
    $rec = $null; $browserProc = $null; $windows = $null
    $ready = Wait-For {
        $script:recTmp = Get-RuntimeRecord $HomePath $Id
        $script:winTmp = Get-Windows $HomePath $Id
        $script:extTmp = Get-ExtState $profile $HomePath $Id
        if ($null -ne $script:recTmp -and $script:recTmp.pid -and $script:winTmp.Browser.Count -ge 1 -and (Test-Path $extDir)) { return $true }
        return $false
    } ($OpenTimeoutSec * 1000) 150
    $rec = Get-RuntimeRecord $HomePath $Id
    $windows = Get-Windows $HomePath $Id
    $ext = Get-ExtState $profile $HomePath $Id
    $browserProc = @($windows.Browser | Where-Object { [int]$_.ProcessId -eq [int]$rec.pid } | Select-Object -First 1)
    if ($browserProc.Count -eq 0) { $browserProc = @($windows.Browser | Select-Object -First 1) }
    $browserPid = if ($browserProc.Count -gt 0) { [int]$browserProc[0].ProcessId } else { 0 }
    $cmdline = if ($browserProc.Count -gt 0) { [string]$browserProc[0].CommandLine } else { '' }
    $round.readiness = [ordered]@{
        ok = ($ready.Ok -and $null -ne $rec -and $browserPid -gt 0 -and $browserPid -eq [int]$rec.pid); waitedMs = $ready.ElapsedMs
        runtimePid = if ($rec) { [int]$rec.pid } else { 0 }; browserPid = $browserPid; childCount = $windows.Children.Count
        injectionMode = if ($rec) { $rec.injectionMode } else { $null }; runtimeVersion = if ($rec) { $rec.version } else { $null }
        recordArgsCount = if ($rec -and $rec.args) { @($rec.args).Count } else { 0 }
    }
    $expectedInjMode = if ($script:IsAliasModeKernel) { 'native' } else { 'extension' }
    [void](Check "$RoundLabel.ready-process-and-runtime" ($round.readiness.ok) "waitedMs=$($ready.ElapsedMs) runtimePid=$(if ($rec) {$rec.pid} else {'none'}) browserPid=$browserPid children=$($windows.Children.Count)")
    [void](Check "$RoundLabel.injection-mode-expected" ($null -ne $rec -and $rec.injectionMode -eq $expectedInjMode) $(if ($rec) { "injectionMode=$($rec.injectionMode) expected=$expectedInjMode" } else { 'no record' }))
    [void](Check "$RoundLabel.runtime-version-kernel" ($null -ne $rec -and -not [string]::IsNullOrWhiteSpace([string]$rec.version) -and ($script:KernelMajor -eq '' -or $rec.version -match "^$([regex]::Escape($script:KernelMajor))\." -or $rec.version -match [regex]::Escape($script:KernelMajor))) $(if ($rec) { "version=$($rec.version) expectedMajor=$($script:KernelMajor)" } else { 'no record' }))
    $round.cmdline = [ordered]@{
        raw = $cmdline; hasRemoteDebuggingPort = [bool]($cmdline -match '--remote-debugging-port'); hasEnableAutomation = [bool]($cmdline -match '--enable-automation')
        hasNoSandbox = [bool]($cmdline -match '--no-sandbox'); hasEnableUnsafeSwiftShader = [bool]($cmdline -match '--enable-unsafe-swiftshader'); hasRemoteAllowOrigins = [bool]($cmdline -match '--remote-allow-origins')
        loadExtension = if ($cmdline -match '--load-extension=([^\s"]+)') { $Matches[1] } else { $null }
    }
    Assert-Cmdline $RoundLabel $cmdline $extDir $Mode $rec
    $round.ext = $ext
    if ($Mode -eq 'zero-cdp') {
        $swContentOk = if ($script:IsAliasModeKernel) { $ext.swSize -gt 20 } else { $ext.swHasExecuteScript -and $ext.swSize -gt 100 }
        $swOk = ($ext.extDirExists -and $ext.manifestVersion -eq 3 -and @($ext.permissions) -contains 'scripting' -and @($ext.hostPermissions) -contains '<all_urls>' -and @($ext.hostPermissions) -contains 'http://127.0.0.1/*' -and $ext.serviceWorker -eq 'sw.js' -and $swContentOk -and $ext.bridgeSize -gt 100)
        $scriptPresent = @($ext.contentScripts | ForEach-Object { @($_.js) }) | ForEach-Object { $_ }
        $allExpected = (@('inject.js', 'bridge.js', 'sw.js', 'manifest.json') | Where-Object { $ext.files -notcontains $_ }).Count -eq 0
        $worlds = @($ext.contentScripts)
        $mainOk = @($worlds | Where-Object { @($_.js) -contains 'inject.js' -and $_.world -eq 'MAIN' }).Count -ge 1
        $bridgeOk = @($worlds | Where-Object { @($_.js) -contains 'bridge.js' -and $_.world -eq 'ISOLATED' }).Count -ge 1
        [void](Check "$RoundLabel.ext-mv3-control-manifest" ($swOk -and $allExpected -and $mainOk -and $bridgeOk) ("files=[$($ext.files -join ',')] mv=$($ext.manifestVersion) permissions=[$($ext.permissions -join ',')] host_permissions=[$($ext.hostPermissions -join ',')] sw=$($ext.serviceWorker) swSize=$($ext.swSize) swHasExecuteScript=$($ext.swHasExecuteScript) bridgeSize=$($ext.bridgeSize) MAIN=$mainOk ISOLATED=$bridgeOk"))
    } else {
        $legacyOk = ($ext.extDirExists -and $ext.manifestVersion -eq 3 -and $ext.files -contains 'manifest.json' -and $ext.files -contains 'inject.js' -and $ext.files -notcontains 'sw.js' -and $ext.files -notcontains 'bridge.js' -and @($ext.permissions).Count -eq 0 -and @($ext.hostPermissions).Count -eq 0)
        [void](Check "$RoundLabel.ext-legacy-manifest" $legacyOk ("files=[$($ext.files -join ',')] mv=$($ext.manifestVersion) permissions=[$($ext.permissions -join ',')] host_permissions=[$($ext.hostPermissions -join ',')]"))
    }
    $round.rec = $rec
    return $round
}
function Invoke-CloseAndVerify {
    param($Round, [string]$HomePath, [string]$Id)
    $profile = $Round.profile
    $extDir = Join-Path $profile 'whorl-inject-ext'
    $label = $Round.label
    $prefsReady = Wait-ProfilePrefs $profile 12000
    $rec = Get-RuntimeRecord $HomePath $Id
    $browserLive = @((Get-Windows $HomePath $Id).Browser)
    $targets = @()
    if ($rec -and $rec.pid) { $targets = Get-TreePids ([int]$rec.pid) }
    foreach ($b in $browserLive) { foreach ($q in (Get-TreePids ([int]$b.ProcessId))) { $targets += $q } }
    $targets = @($targets | Sort-Object -Unique)
    $whorlId = $null
    if ($Round.mode -eq 'debug-cdp') { $whorlId = 'WhorlInject-synthetic-id' } else { $whorlId = 'WhorlInject-zc-' + ([guid]::NewGuid().ToString('N').Substring(0,16)) }
    $beforeFile = Join-Path $script:Scratch "$($label)-before.json"
    $before = $null; $injectOk = $false; $injectDetail = $null
    if ($prefsReady) {
        $ri = Invoke-Helper 'inject' $profile $whorlId
        $injectOk = ($ri.ExitCode -eq 0)
        $injectDetail = if ($injectOk) { ($ri.StdOut | ConvertFrom-Json -AsHashtable) } else { @{ exit = $ri.ExitCode; stderr = $ri.StdErr; stdout = $ri.StdOut } }
        if ($injectOk) {
            $injBackup = Join-Path $script:Scratch "$label-injected-prefs"
            New-Item -ItemType Directory -Force -Path $injBackup | Out-Null
            Copy-Item -LiteralPath (Join-Path $profile 'Default\Preferences') -Destination (Join-Path $injBackup 'Preferences') -Force
            Copy-Item -LiteralPath (Join-Path $profile 'Default\Secure Preferences') -Destination (Join-Path $injBackup 'Secure Preferences') -Force
            $round.prefsInjectedBackup = $injBackup
        }
        $snap = Invoke-Helper 'inspect' $profile $whorlId
        if ($snap.ExitCode -eq 0) { [IO.File]::WriteAllText($beforeFile, $snap.StdOut); $before = $snap.StdOut | ConvertFrom-Json -AsHashtable } else { $injectOk = $false; $injectDetail = @{ error = 'inspect failed'; stderr = $snap.StdErr } }
    }
    [void](Check "$label.prefs-flushed-before-close" $prefsReady "Preferences+SecurePreferences present=$prefsReady")
    [void](Check "$label.synthetic-prefs-injected" ($injectOk -and $null -ne $before) $(if ($injectOk) { "whorlId=$whorlId other-ext-id + whorlTestKeep + synthetic macs/super digests written" } else { $injectDetail }))
    $round.prefsBefore = $before
    $round.syntheticWhorlId = $whorlId
    $round.prefsInjected = [ordered]@{ ok = $injectOk; whorlId = $whorlId; detail = $injectDetail; targetsBeforeClose = $targets; prefsFlushedBeforeClose = $prefsReady }
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $cr = Invoke-Whorl -CommandArgs @('close', $Id) -TimeoutMs ($CloseTimeoutSec * 1000)
    $sw.Stop()
    $closeObservedMs = $sw.ElapsedMilliseconds
    $exit = Wait-For {
        $w = Get-Windows $HomePath $Id
        $recNow = Get-RuntimeRecord $HomePath $Id
        if ($w.All.Count -eq 0 -and $null -eq $recNow -and -not (Test-Path -LiteralPath $extDir) -and -not (Test-Path -LiteralPath "$extDir.lock")) { return $true }
        return $false
    } ($CloseTimeoutSec * 1000) 150
    $windowsAfter = Get-Windows $HomePath $Id
    $recAfter = Get-RuntimeRecord $HomePath $Id
    $extAfter = Get-ExtState $profile $HomePath $Id
    $round.close = [ordered]@{ exitCode = $cr.ExitCode; timedOut = $cr.TimedOut; elapsedMs = $cr.ElapsedMs; stdout = $cr.StdOut; stderr = $cr.StdErr; observedTotalMs = $closeObservedMs }
    [void](Check "$label.close-exit0" (-not $cr.TimedOut -and $cr.ExitCode -eq 0) "exit=$($cr.ExitCode) elapsedMs=$($cr.ElapsedMs)")
    [void](Check "$label.close-chrome-exited-within-bound" ($windowsAfter.All.Count -eq 0 -and $windowsAfter.Browser.Count -eq 0) "all profile chrome=$($windowsAfter.All.Count) browser=$($windowsAfter.Browser.Count) waitedMs=$($exit.ElapsedMs)")
    [void](Check "$label.close-ext-dir-and-lock-removed" (-not $extAfter.extDirExists -and -not $extAfter.lockExists) ("extDirExists=$($extAfter.extDirExists) lockExists=$($extAfter.lockExists) files=[$($extAfter.files -join ',')]"))
    $rtNow = Read-Runtime $HomePath
    $rtEmpty = ($null -eq $rtNow) -or ($null -eq $rtNow.sessions) -or (-not $rtNow.sessions.ContainsKey($Id))
    [void](Check "$label.close-runtime-record-removed" $rtEmpty $(if ($rtNow -and $rtNow.sessions) { "sessions=[$(@($rtNow.sessions.Keys) -join ',')]" } else { 'runtime absent/empty' }))
    $cleanup = [ordered]@{ extDirGone = (-not $extAfter.extDirExists); lockGone = (-not $extAfter.lockExists); chromeExitedWithinBound = ($windowsAfter.All.Count -eq 0 -and $cr.ElapsedMs -le ($CloseTimeoutSec * 1000)); runtimeRecordRemoved = $rtEmpty; totalWaitMs = $exit.ElapsedMs }
    $liveObserved = [ordered]@{}
    $liveAllOk = $false
    $liveOverwritten = $false
    if ($prefsReady -and (Test-Path $beforeFile)) {
        $vr = Invoke-Helper 'verify-clean' $profile $whorlId $beforeFile
        $v = $null
        try { $v = $vr.StdOut | ConvertFrom-Json -AsHashtable } catch { $v = $null }
        $cleanup.prefsVerifyExit = $vr.ExitCode
        $cleanup.prefsChecks = if ($v) { $v.checks } else { @() }
        $cleanup.prefsAfterSnapshot = if ($v) { $v.afterSnapshot } else { $null }
        $liveAllOk = ($null -ne $v -and $vr.ExitCode -eq 0 -and [bool]$v.ok)
        $cleanup.prefsLiveObserved = if ($v) { $v.checks } else { @() }
        $liveObserved = [ordered]@{ nodeExit = $vr.ExitCode; ok = $(if ($v) { [bool]$v.ok } else { $false }); checks = $cleanup.prefsLiveObserved; after = if ($v) { $v.afterSnapshot } else { $null }; stderr = $vr.StdErr }
        # Confirm whether the live browser flushed its in-memory prefs over external fixtures on exit.
        if (-not $liveAllOk -and $v -and $v.afterSnapshot) {
            $afterPref = $v.afterSnapshot.files['Preferences']; $afterSec = $v.afterSnapshot.files['Secure Preferences']
            $liveOverwritten = ((-not $afterPref[ $script:KeepPref ].present) -and (-not $afterPref.other.settingPresent) -and (-not $afterSec.other.settingPresent) -and (-not $afterSec.other.macPresent))
        }
        $cleanup.liveOverwrittenByBrowser = $liveOverwritten
        $cleanup.prefsLiveAllOk = $liveAllOk
        if ($liveAllOk) {
            [void](Check "$label.prefs-live-node-verify" $true "live Chrome path preserved fixtures and whorl close scrubbed WhorlInject; checks=$($cleanup.prefsChecks.Count)")
            foreach ($c in $v.checks) { [void](Check "$label.live.$($c.name)" ([bool]$c.ok) $c.detail) }
            $cleanup.superMac = [ordered]@{ liveBeforePresent = [bool]$before.files['Secure Preferences'].superMacPresent; liveBeforeValue = $before.files['Secure Preferences'].superMac; liveAfterPresent = [bool]$v.afterSnapshot.files['Secure Preferences'].superMacPresent; liveAfterValue = $v.afterSnapshot.files['Secure Preferences'].superMac; note = 'Live Chromium path held; synthetic super digests removed by whorl close.' }
            $cleanup.thirdParty = [ordered]@{ liveBefore = $before.files['Secure Preferences'].other; liveAfter = $v.afterSnapshot.files['Secure Preferences'].other; livePrefKeepAfter = $v.afterSnapshot.files['Preferences'].keepTest }
        } elseif ($liveOverwritten) {
            [void](Check "$label.prefs-live-rewritten-by-chrome" $true "live Chromium rewrote external synthetic prefs from memory on exit (live keep present=$($v.afterSnapshot.files['Preferences'].keepTest.present), live other-ext present=$($v.afterSnapshot.files['Secure Preferences'].other.settingPresent)); using copy-after-close real whorl close path per contract")
            $cleanup.superMac = [ordered]@{ liveBeforePresent = [bool]$before.files['Secure Preferences'].superMacPresent; liveBeforeValue = $before.files['Secure Preferences'].superMac; liveAfterPresent = [bool]$v.afterSnapshot.files['Secure Preferences'].superMacPresent; liveAfterValue = $v.afterSnapshot.files['Secure Preferences'].superMac; note = 'Live Chrome overwrote synthetic prefs on graceful close; see copyAfterClose.' }
            $cleanup.thirdParty = [ordered]@{ liveBefore = $before.files['Secure Preferences'].other; liveAfter = $v.afterSnapshot.files['Secure Preferences'].other; livePrefKeepAfter = $v.afterSnapshot.files['Preferences'].keepTest; note = 'Live Chrome rewrote these; see copyAfterClose actual values.' }
        } else {
            [void](Check "$label.prefs-live-node-verify" $false "nodeExit=$($vr.ExitCode) ok=$(if ($v) { $v.ok } else { $null }) stderr=$($vr.StdErr)")
            if ($v) { foreach ($c in $v.checks) { if (-not $c.ok) { [void](Check "$label.live.$($c.name)" $false $c.detail) } } }
        }
    } else {
        [void](Check "$label.prefs-live-node-verify" $false 'skipped: preferences were not available before close')
        $cleanup.prefsVerifyExit = $null; $cleanup.prefsChecks = @()
    }
    if ($prefsReady -and (Test-Path $beforeFile) -and -not $liveAllOk -and $liveOverwritten) {
        # Fallback explicitly requested: inject fixtures on a copy of the profile after close,
        # then run the real whorl close scrub on that isolated copy.
        $copyHome = Join-Path $script:Scratch "$label-copyhome"
        $copyProfile = Join-Path $copyHome "profiles\$Id"
        $copyDefault = Join-Path $copyProfile 'Default'
        New-Item -ItemType Directory -Force -Path $copyDefault, (Join-Path $copyHome 'logs') | Out-Null
        foreach ($f in @('main-store.json', 'main-store.json.previous', 'main-store.key.dpapi')) {
            $src = Join-Path $HomePath $f
            if (Test-Path -LiteralPath $src) { Copy-Item -LiteralPath $src -Destination (Join-Path $copyHome $f) -Force }
        }
        $injBackup = Join-Path $script:Scratch "$label-injected-prefs"
        Copy-Item -LiteralPath (Join-Path $injBackup 'Preferences') -Destination (Join-Path $copyDefault 'Preferences') -Force
        Copy-Item -LiteralPath (Join-Path $injBackup 'Secure Preferences') -Destination (Join-Path $copyDefault 'Secure Preferences') -Force
        $copyExt = Join-Path $copyProfile 'whorl-inject-ext'
        New-Item -ItemType Directory -Force -Path $copyExt | Out-Null
        Set-Content -LiteralPath (Join-Path $copyExt 'manifest.json') -Value '{"manifest_version":3,"name":"WhorlInject","version":"1.0"}' -Encoding utf8
        Set-Content -LiteralPath (Join-Path $copyExt 'inject.js') -Value '/* fixture */' -Encoding utf8
        Set-Content -LiteralPath "$copyExt.lock" -Value 'fixture' -Encoding utf8
        $deadPid = [int]$Round.rec.pid
        $deadAlive = [bool](Get-Process -Id $deadPid -ErrorAction SilentlyContinue)
        if ($deadAlive) { throw "copy fallback expected dead pid $deadPid" }
        $recCopy = [ordered]@{
            windowId = $Id; pid = $deadPid; port = [int]$Round.rec.port; version = $Round.rec.version
            userDataDir = $copyProfile; logPath = (Join-Path $copyHome "logs\$Id.log"); headless = [bool]$Round.rec.headless
            startedAt = [int64]$Round.rec.startedAt; args = @($Round.rec.args); injectionMode = 'extension'
        }
        $copyRuntime = @{ sessions = @{ $Id = $recCopy } } | ConvertTo-Json -Depth 8
        [IO.File]::WriteAllText((Join-Path $copyHome 'runtime.json'), $copyRuntime, [Text.UTF8Encoding]::new($false))
        $copyBeforeState = Invoke-Helper 'inspect' $copyProfile $whorlId
        if ($copyBeforeState.ExitCode -ne 0) { throw "helper inspect failed: $($copyBeforeState.StdErr)" }
        $copyBeforeFile = Join-Path $script:Scratch "$label-copy-before.json"
        [IO.File]::WriteAllText($copyBeforeFile, $copyBeforeState.StdOut)
        $savedHome = $env:WHORL_HOME
        $env:WHORL_HOME = $copyHome
        try {
            $cc = Invoke-Whorl -CommandArgs @('close', $Id) -TimeoutMs ($CloseTimeoutSec * 1000)
        } finally {
            $env:WHORL_HOME = $savedHome
        }
        $copyExtAfter = Get-ExtState $copyProfile $copyHome $Id
        $copyRt = Read-Runtime $copyHome
        $copyChrome = @(Get-Windows $copyHome $Id).All.Count
        $cv = Invoke-Helper 'verify-clean' $copyProfile $whorlId $copyBeforeFile
        $cvv = $null
        try { $cvv = $cv.StdOut | ConvertFrom-Json -AsHashtable } catch { $cvv = $null }
        $cleanup.copyAfterClose = [ordered]@{
            description = 'copy of isolated WHORL_HOME after live close; injected prefs restored on the copy, stale dead-pid runtime record written, real whorl close run on copy'
            copyHome = $copyHome; copyProfile = $copyProfile; deadPid = $deadPid; deadPidAlive = $deadAlive
            closeExit = $cc.ExitCode; closeTimedOut = $cc.TimedOut; closeElapsedMs = $cc.ElapsedMs; closeStdout = $cc.StdOut; closeStderr = $cc.StdErr
            extDirGone = (-not $copyExtAfter.extDirExists); lockGone = (-not $copyExtAfter.lockExists); runtimeRecordGone = (($null -eq $copyRt) -or ($null -eq $copyRt.sessions) -or (-not $copyRt.sessions.Contains($Id))); chromeProcessesMatchingCopy = $copyChrome
            verifyExit = $cv.ExitCode; verifyOk = $(if ($cvv) { [bool]$cvv.ok } else { $false }); checks = if ($cvv) { $cvv.checks } else { @() }; beforeSnapshot = if ($cvv) { $cvv.beforeSnapshot } else { $null }; afterSnapshot = if ($cvv) { $cvv.afterSnapshot } else { $null }
        }
        [void](Check "$label.copy-close-exit0" ($cc.ExitCode -eq 0 -and -not $cc.TimedOut) "exit=$($cc.ExitCode) elapsedMs=$($cc.ElapsedMs)")
        [void](Check "$label.copy-close-no-chrome-launched" ($copyChrome -eq 0) "chromeMatchingCopy=$copyChrome")
        [void](Check "$label.copy-ext-and-lock-and-runtime-removed" ((-not $copyExtAfter.extDirExists) -and (-not $copyExtAfter.lockExists) -and (($null -eq $copyRt) -or ($null -eq $copyRt.sessions) -or (-not $copyRt.sessions.Contains($Id)))) "extDirExists=$($copyExtAfter.extDirExists) lockExists=$($copyExtAfter.lockExists)")
        [void](Check "$label.copy-prefs-node-verify-json" ($null -ne $cvv -and $cv.ExitCode -eq 0 -and $cvv.ok) "nodeExit=$($cv.ExitCode) ok=$(if ($cvv) { $cvv.ok } else { $null }) stderr=$($cv.StdErr)")
        if ($cvv) { foreach ($c in $cvv.checks) { [void](Check "$label.copy.$($c.name)" ([bool]$c.ok) $c.detail) } }
        if ($cvv) {
            $copySecAfter = $cvv.afterSnapshot.files['Secure Preferences']
            $copyPrefAfter = $cvv.afterSnapshot.files['Preferences']
            $cleanup.superMac.copyAfterClose = [ordered]@{
                beforePresent = [bool]$cvv.beforeSnapshot.files['Secure Preferences'].superMacPresent
                beforeValue = $cvv.beforeSnapshot.files['Secure Preferences'].superMac
                beforeEncryptedPresent = [bool]$cvv.beforeSnapshot.files['Secure Preferences'].superEncryptedHashPresent
                afterPresent = [bool]$copySecAfter.superMacPresent; afterValue = $copySecAfter.superMac
                encryptedAfterPresent = [bool]$copySecAfter.superEncryptedHashPresent
                regeneratedBySubsequentNormalLaunch = $false
                note = 'Synthetic super digests injected on the copy were removed by real whorl close; no normal launch was performed on the copy.'
            }
            $otherAfter = $copySecAfter.rawSettings['other-ext-id']
            $cleanup.thirdParty.copyAfterClose = [ordered]@{
                secureSettingAfterPresent = [bool]$copySecAfter.other.settingPresent
                secureSettingAfterName = if ($otherAfter) { $otherAfter.manifest.name } else { $null }
                secureSettingAfterPath = if ($otherAfter) { $otherAfter.path } else { $null }
                secureMacAfter = $copySecAfter.other.mac; secureEncryptedMacAfter = $copySecAfter.other.enc
                prefSettingAfterPresent = [bool]$copyPrefAfter.other.settingPresent
                prefKeepAfterPresent = [bool]$copyPrefAfter.keepTest.present; prefKeepAfter = $copyPrefAfter.keepTest.value
                preservedOtherMacCount = @($copySecAfter.macSettings.Keys | Where-Object { $_ -ne $whorlId }).Count
            }
        } else {
            $cleanup.superMac.copyAfterClose = [ordered]@{ error = 'helper verify did not return JSON'; stderr = $cv.StdErr }
            $cleanup.thirdParty.copyAfterClose = [ordered]@{ error = 'helper verify did not return JSON'; stderr = $cv.StdErr }
        }
    }
    $round.cleanup = $cleanup
    $round.livePrefsObservation = $liveObserved
    return $round
}

try {
    Emit "== verify-profile-cycles =="
    Emit "timestamp=$(Get-Date -Format o)  host=$env:COMPUTERNAME  pwsh=$($PSVersionTable.PSVersion)"
    Emit "whorl=$($script:Whorl)  kernel=$($script:Kernel)"
    $whorlVersion = Get-Version $script:Whorl
    $whorlSha = Get-ShortSha $script:Whorl
    $kernelVersion = Get-Version $script:Kernel
    $kernelSha = Get-ShortSha $script:Kernel
    $script:IsAliasModeKernel = ($script:Kernel.ToLowerInvariant() -like '*aliasmode*' -or $script:Kernel.ToLowerInvariant() -like '*apostate*' -or $kernelVersion -match '^159\.')
    $script:KernelMajor = if ($kernelVersion -match '^(\d+)\.') { $Matches[1] } else { '' }
    Emit "whorlVersion=$whorlVersion  sha256=$whorlSha  size=$((Get-Item $script:Whorl).Length)  mtime=$((Get-Item $script:Whorl).LastWriteTime.ToString('o'))"
    Emit "kernelVersion=$kernelVersion  aliasmode=$($script:IsAliasModeKernel)  sha256=$kernelSha  size=$((Get-Item $script:Kernel).Length)"
    $explicitHome = [bool]$WhorlHome
    if (-not $WhorlHome) { $WhorlHome = Join-Path $env:TEMP ("whorl-cycle-" + [guid]::NewGuid().ToString('N')) }
    $script:runHome = [IO.Path]::GetFullPath($WhorlHome).TrimEnd('\')
    $realData = [IO.Path]::GetFullPath((Join-Path $script:Repo 'data')).TrimEnd('\')
    if ($script:runHome -ieq $realData -or $script:runHome.StartsWith($realData + '\', [StringComparison]::OrdinalIgnoreCase) -or $realData.StartsWith($script:runHome + '\', [StringComparison]::OrdinalIgnoreCase)) {
        throw "refusing Home that overlaps real data dir: $($script:runHome)"
    }
    if (-not $explicitHome -and (Test-Path $script:runHome)) { Remove-Item -LiteralPath $script:runHome -Recurse -Force }
    New-Item -ItemType Directory -Force -Path $script:runHome | Out-Null
    $env:WHORL_HOME = $script:runHome
    $env:WHORL_KERNEL = $script:Kernel
    Remove-Item Env:WHORL_KERNEL_DIR -ErrorAction SilentlyContinue
    Remove-Item Env:WHORL_DESKTOP_DEBUG_CDP -ErrorAction SilentlyContinue
    Emit "home=$($script:runHome) (isolated; real data untouched)"
    Emit "evidenceJson=$($script:JsonPath)"
    Emit "evidenceLog=$($script:LogPath)"
    # Preconditions
    [void](Check 'precondition.whorl-version-runs' ($whorlVersion -match 'whorl\s+0\.1\.0') "version=$whorlVersion")
    [void](Check 'precondition.kernel-version-detected' ($kernelVersion -match '^\d+\.\d+\.\d+\.\d+') "kernelVersion=$kernelVersion aliasmode=$($script:IsAliasModeKernel)")
    $whorlMtime = (Get-Item $script:Whorl).LastWriteTime; $srcMtime = (Get-ChildItem (Join-Path $script:Repo 'app\core-rs\crates\whorl-launcher\src'),(Join-Path $script:Repo 'app\core-rs\crates\whorl-cli\src'),(Join-Path $script:Repo 'app\core-rs\crates\whorl-inject\src'),(Join-Path $script:Repo 'app\core-rs\crates\whorl-kernel\src') -Filter *.rs -Recurse | Measure-Object LastWriteTime -Maximum).Maximum
    $binaryFresherThanSources = ($whorlMtime -ge $srcMtime)
    if (-not $binaryFresherThanSources) {
        Emit "NOTE binary-older-than-newest-source (informational only; fixed binary under test, not rebuilt): whorlMtime=$($whorlMtime.ToString('o')) newestSrcMtime=$($srcMtime.ToString('o'))"
    } else {
        Emit "NOTE binary-not-older-than-sources: whorlMtime=$($whorlMtime.ToString('o')) newestSrcMtime=$($srcMtime.ToString('o'))"
    }
    # Create profile in isolated home
    $cj = Invoke-Whorl -CommandArgs @('create', '--name', 'cycle-regression', '--os', 'windows', '--json') -TimeoutMs 20000
    [void](Check 'setup.create-exit0-json' (-not $cj.TimedOut -and $cj.ExitCode -eq 0) "exit=$($cj.ExitCode) elapsedMs=$($cj.ElapsedMs)")
    $created = $null
    try { $created = @($cj.StdOut | ConvertFrom-Json) } catch { $created = $null }
    $id = if ($created -and $created.Count -gt 0) { $created[0].id } else { $null }
    [void](Check 'setup.create-returned-profile-id' ([bool]$id) "id=$id")
    if (-not $id) { throw "create did not return a profile id: stdout=$($cj.StdOut) stderr=$($cj.StdErr)" }
    Emit "profileId=$id"
    $r1 = Invoke-OpenAndInspect -RoundLabel 'round1-zero-cdp' -HomePath $script:runHome -Id $id -Mode 'zero-cdp'
    $r1.mode = 'zero-cdp'
    $script:Rounds.Add($r1)
    if ($r1.open.exitCode -eq 0 -and -not $r1.open.timedOut) {
        [void](Invoke-CloseAndVerify -Round $r1 -HomePath $script:runHome -Id $id)
    }
    # Debug-CDP round is conditional only on round1 having left a clean profile; if not, record the skip as FAIL.
    $r2 = Invoke-OpenAndInspect -RoundLabel 'round2-debug-cdp' -HomePath $script:runHome -Id $id -Mode 'debug-cdp'
    $script:Rounds.Add($r2)
    if ($r2.open.exitCode -eq 0 -and -not $r2.open.timedOut) {
        [void](Invoke-CloseAndVerify -Round $r2 -HomePath $script:runHome -Id $id)
    }
    # Crash recovery: start zero-CDP, hard-kill chrome tree, immediately reopen same id.
    $crash = [ordered]@{ mode = 'zero-cdp'; start = $null; kill = $null; staleBeforeRetry = $null; retry = $null; cleanupAfterRecovery = $null }
    $cx = Invoke-OpenAndInspect -RoundLabel 'crash-initial-zero-cdp' -HomePath $script:runHome -Id $id -Mode 'zero-cdp'
    $script:Rounds.Add($cx)
    $crash.start = [ordered]@{ ok = ($cx.open.exitCode -eq 0 -and $cx.readiness.ok); pid = $cx.readiness.runtimePid; browserPid = $cx.readiness.browserPid; openElapsedMs = $cx.open.elapsedMs }
    if ($cx.open.exitCode -eq 0 -and -not $cx.open.timedOut -and $cx.readiness.browserPid -gt 0) {
        $crashPid = [int]$cx.readiness.browserPid
        $swKill = [Diagnostics.Stopwatch]::StartNew()
        $tk = & taskkill.exe /PID $crashPid /F /T 2>&1
        $tkExit = $LASTEXITCODE
        $gone = Wait-For { @(Get-Process -Id $crashPid -ErrorAction SilentlyContinue).Count -eq 0 } 5000 100
        $staleRec = Get-RuntimeRecord $script:runHome $id
        $staleExt = Get-ExtState $cx.profile $script:runHome $id
        $crash.kill = [ordered]@{ command = "taskkill.exe /PID $crashPid /F /T"; exit = $tkExit; output = ($tk -join "`n"); elapsedMs = $swKill.ElapsedMilliseconds; processGone = $gone.Ok; processGoneAfterMs = $gone.ElapsedMs }
        $crash.staleBeforeRetry = [ordered]@{ runtimeRecordPresent = ($null -ne $staleRec); stalePid = if ($staleRec) { [int]$staleRec.pid } else { 0 }; stalePidAlive = if ($staleRec) { [bool](Get-Process -Id ([int]$staleRec.pid) -ErrorAction SilentlyContinue) } else { $false }; extDirExists = $staleExt.extDirExists; lockExists = $staleExt.lockExists; files = $staleExt.files; profileChromeCount = @((Get-Windows $script:runHome $id).All).Count }
        [void](Check 'crash-stale-record-and-ext-left-behind' ($crash.staleBeforeRetry.runtimeRecordPresent -and -not $crash.staleBeforeRetry.stalePidAlive -and $crash.staleBeforeRetry.extDirExists) ("pid=$crashPid taskkillExit=$tkExit runtimeRecordPresent=$($crash.staleBeforeRetry.runtimeRecordPresent) stalePidAlive=$($crash.staleBeforeRetry.stalePidAlive) extDirExists=$($crash.staleBeforeRetry.extDirExists) lockExists=$($crash.staleBeforeRetry.lockExists)"))
        $swRetry = [Diagnostics.Stopwatch]::StartNew()
        $retryCr = Invoke-Whorl -CommandArgs @('open', '--detach', $id) -TimeoutMs ($OpenTimeoutSec * 1000)
        $swRetry.Stop()
        $retryRec = $null; $retryWin = $null; $retryExt = $null; $retryReady = $false
        if ($retryCr.ExitCode -eq 0 -and -not $retryCr.TimedOut) {
            $rw = Wait-For {
                $script:rrec = Get-RuntimeRecord $script:runHome $id
                $script:rwin = Get-Windows $script:runHome $id
                if ($null -ne $script:rrec -and $script:rrec.pid -and @($script:rwin.Browser | Where-Object { [int]$_.ProcessId -eq [int]$script:rrec.pid }).Count -ge 1) { return $true }
                return $false
            } ($OpenTimeoutSec * 1000) 150
            $retryRec = Get-RuntimeRecord $script:runHome $id; $retryWin = Get-Windows $script:runHome $id; $retryExt = Get-ExtState $cx.profile $script:runHome $id; $retryReady = $rw.Ok
        }
        $retryCmd = if ($retryWin -and $retryWin.Browser.Count -gt 0) { [string]$retryWin.Browser[0].CommandLine } else { '' }
        $retryBrowserPid = if ($retryRec) { [int]$retryRec.pid } else { 0 }
        $crash.retry = [ordered]@{
            attempts = 1; exitCode = $retryCr.ExitCode; timedOut = $retryCr.TimedOut; elapsedMs = $retryCr.ElapsedMs; stdout = $retryCr.StdOut; stderr = $retryCr.StdErr; ready = $retryReady
            oldPid = $crashPid; newPid = $retryBrowserPid; pidChanged = ($retryBrowserPid -ne $crashPid)
            runtimePid = if ($retryRec) { [int]$retryRec.pid } else { 0 }; runtimePort = if ($retryRec) { [int]$retryRec.port } else { -1 }; injectionMode = if ($retryRec) { $retryRec.injectionMode } else { $null }
            extFiles = if ($retryExt) { @($retryExt.files) } else { @() }; extSwHasExecuteScript = if ($retryExt) { [bool]$retryExt.swHasExecuteScript } else { $false }
            cmdline = [ordered]@{ raw = $retryCmd; hasRemoteDebuggingPort = [bool]($retryCmd -match '--remote-debugging-port'); hasEnableAutomation = [bool]($retryCmd -match '--enable-automation'); hasNoSandbox = [bool]($retryCmd -match '--no-sandbox'); hasEnableUnsafeSwiftShader = [bool]($retryCmd -match '--enable-unsafe-swiftshader'); hasRemoteAllowOrigins = [bool]($retryCmd -match '--remote-allow-origins') }
        }
        Emit "Crash retry stdout tail:`n$(Get-Tail $retryCr.StdOut 12)"
        if ($retryCr.StdErr) { Emit "Crash retry stderr:`n$(Get-Tail $retryCr.StdErr 12)" }
        [void](Check 'crash-recovery.first-open-attempt-succeeds' ($retryCr.ExitCode -eq 0 -and -not $retryCr.TimedOut -and $retryReady) "attempts=1 exit=$($retryCr.ExitCode) elapsedMs=$($retryCr.ElapsedMs) ready=$retryReady")
        [void](Check 'crash-recovery.stderr-empty' (-not $retryCr.StdErr) $(if ($retryCr.StdErr) { Get-Tail $retryCr.StdErr 6 } else { 'no stderr' }))
        $retrySwOk = if ($script:IsAliasModeKernel) { $retryExt.swSize -gt 20 } else { $retryExt.swHasExecuteScript }
        [void](Check 'crash-recovery.stale-trace-scrubbed-or-rebuilt' ($retryRec -and $retryExt.files -contains 'inject.js' -and $retryExt.files -contains 'bridge.js' -and $retryExt.files -contains 'sw.js' -and $retryExt.files -contains 'manifest.json' -and $retrySwOk) "files=[$($retryExt.files -join ',')] swSize=$($retryExt.swSize) swHasExecuteScript=$($retryExt.swHasExecuteScript) oldPid=$crashPid newPid=$retryBrowserPid")
        $expectedRetryInjMode = if ($script:IsAliasModeKernel) { 'native' } else { 'extension' }
        [void](Check 'crash-recovery.new-pid-and-zero-cdp' ($retryBrowserPid -ne $crashPid -and $retryRec -and [int]$retryRec.port -eq 0 -and $retryRec.injectionMode -eq $expectedRetryInjMode -and $retryCmd -notmatch '--remote-debugging-port|--remote-allow-origins|--enable-automation|--no-sandbox|--enable-unsafe-swiftshader') "oldPid=$crashPid newPid=$retryBrowserPid port=$($crash.retry.runtimePort) mode=$($crash.retry.injectionMode) expected=$expectedRetryInjMode")
        if ($retryReady) {
            # Clean close without re-injecting synthetic prefs; close itself must still scrub.
            $crc = Invoke-Whorl -CommandArgs @('close', $id) -TimeoutMs ($CloseTimeoutSec * 1000)
            $cg = Wait-For { (@((Get-Windows $script:runHome $id).All).Count -eq 0) -and ($null -eq (Get-RuntimeRecord $script:runHome $id)) -and -not (Test-Path -LiteralPath (Join-Path $cx.profile 'whorl-inject-ext')) -and -not (Test-Path -LiteralPath (Join-Path $cx.profile 'whorl-inject-ext.lock')) } ($CloseTimeoutSec * 1000) 150
            $crash.cleanupAfterRecovery = [ordered]@{ exitCode = $crc.ExitCode; elapsedMs = $crc.ElapsedMs; waitedMs = $cg.ElapsedMs; chromeGone = (@((Get-Windows $script:runHome $id).All).Count -eq 0); extGone = (-not (Test-Path -LiteralPath (Join-Path $cx.profile 'whorl-inject-ext'))); lockGone = (-not (Test-Path -LiteralPath (Join-Path $cx.profile 'whorl-inject-ext.lock'))); runtimeGone = ($null -eq (Get-RuntimeRecord $script:runHome $id)) }
            [void](Check 'crash-recovery.clean-close-exit0' ($crc.ExitCode -eq 0 -and -not $crc.TimedOut) "exit=$($crc.ExitCode) elapsedMs=$($crc.ElapsedMs)")
            [void](Check 'crash-recovery.clean-close-removes-traces' ($crash.cleanupAfterRecovery.chromeGone -and $crash.cleanupAfterRecovery.extGone -and $crash.cleanupAfterRecovery.lockGone -and $crash.cleanupAfterRecovery.runtimeGone) ($crash.cleanupAfterRecovery | ConvertTo-Json -Compress))
        } else {
            Emit 'Crash recovery did not reach ready; forcing cleanup for remaining checks.'
            try { & taskkill.exe /PID $retryBrowserPid /F /T 2>$null | Out-Null } catch {}
        }
    } else {
        [void](Check 'crash-initial-start-succeeded' $false "exit=$($cx.open.exitCode) stderr=$(Get-Tail $cx.open.stderr 6)")
    }
    # Multi-round stability: before round3 verify profile is reusable; rounds 1+2 already done, do three more alternating rounds if clean.
    $stable = [ordered]@{ rounds = @() }
    $remaining = @('round3-zero-cdp', 'round4-debug-cdp', 'round5-zero-cdp')
    foreach ($rl in $remaining) {
        $mode = if ($rl -like '*debug*') { 'debug-cdp' } else { 'zero-cdp' }
        $rr = Invoke-OpenAndInspect -RoundLabel $rl -HomePath $script:runHome -Id $id -Mode $mode
        if ($rr.open.exitCode -eq 0 -and -not $rr.open.timedOut) {
            [void](Invoke-CloseAndVerify -Round $rr -HomePath $script:runHome -Id $id)
            $stable.rounds += [ordered]@{ label = $rl; mode = $mode; openMs = $rr.open.elapsedMs; closeMs = $rr.close.elapsedMs; openExit = $rr.open.exitCode; closeExit = $rr.close.exitCode; extGoneAfterClose = ($rr.cleanup.extDirGone) }
        } else {
            $stable.rounds += [ordered]@{ label = $rl; mode = $mode; openMs = $rr.open.elapsedMs; closeMs = $null; openExit = $rr.open.exitCode; closeExit = $null }
        }
        $script:Rounds.Add($rr)
        if ($rr.open.exitCode -ne 0 -or $rr.open.timedOut) { break }
    }
    $stable.ok = ($stable.rounds.Count -ge 3 -and @($stable.rounds | Where-Object { $_.openExit -ne 0 -or $_.closeExit -ne 0 -or $_.openMs -eq $null -or $_.closeMs -eq $null }).Count -eq 0)
    [void](Check 'multi-round.three-additional-rounds-all-exit0' $stable.ok ("rounds=" + (($stable.rounds | ForEach-Object { "$($_.label):open=$($_.openExit)/$($_.openMs)ms,close=$($_.closeExit)/$($_.closeMs)ms" }) -join '; ')))
    $allOpenClose = @($script:Rounds | Where-Object { $_.label -notlike 'crash-*' })
    $allOk = ($allOpenClose.Count -ge 5 -and @($allOpenClose | Where-Object { $_.open.exitCode -ne 0 -or $null -eq $_.close -or $_.close.exitCode -ne 0 }).Count -eq 0)
    [void](Check 'multi-round.all-normal-rounds-exit0' $allOk "normalRounds=$($allOpenClose.Count) labels=[$(@($allOpenClose | ForEach-Object { $_.label }) -join ',')]")
    $leftProc = @((Get-Windows $script:runHome $id).All)
    [void](Check 'final.no-leftover-profile-chrome-processes' ($leftProc.Count -eq 0) "count=$($leftProc.Count) pids=[$(@($leftProc | ForEach-Object { $_.ProcessId }) -join ',')]")
    $leftExt = Get-ExtState (Get-ProfileDir $script:runHome $id) $script:runHome $id
    [void](Check 'final.no-leftover-ext-dir-or-lock' (-not $leftExt.extDirExists -and -not $leftExt.lockExists) "extDirExists=$($leftExt.extDirExists) lockExists=$($leftExt.lockExists)")
    $leftRt = Read-Runtime $script:runHome
    [void](Check 'final.runtime-empty' (($null -eq $leftRt) -or ($null -eq $leftRt.sessions) -or ($leftRt.sessions.Count -eq 0)) $(if ($leftRt -and $leftRt.sessions) { "sessions=[$(@($leftRt.sessions.Keys) -join ',')]" } else { 'empty' }))
    # Detach pipe check: capture stdout/stderr via redirected pipes (this script always captures them); assert prompt return while Chrome lives.
    $pr = Invoke-OpenAndInspect -RoundLabel 'pipe-detach-probe' -HomePath $script:runHome -Id $id -Mode 'zero-cdp'
    $pipeOk = ($pr.open.exitCode -eq 0 -and -not $pr.open.timedOut -and $pr.open.elapsedMs -lt 10000 -and $pr.readiness.ok -and (Get-Windows $script:runHome $id).All.Count -gt 0)
    [void](Check 'detach-pipe.returns-promptly-while-browser-alive' $pipeOk "captured via redirected stdout/stderr pipes; elapsedMs=$($pr.open.elapsedMs) alive=$((Get-Windows $script:runHome $id).All.Count)")
    $script:Rounds.Add($pr)
    if ($pr.open.exitCode -eq 0 -and -not $pr.open.timedOut) { [void](Invoke-CloseAndVerify -Round $pr -HomePath $script:runHome -Id $id) }
    # Explicitly record env name observations (source: whorl-cli / launcher).
    Emit "Env note: whorl open does not read WHORL_DESKTOP_DEBUG_CDP for debug CDP; --debug-cdp is the CLI switch (whorl-cli/src/commands.rs:990). WHORL_HOME/WHORL_KERNEL are honored; WHORL_WINDOWS_HEADFUL/DISPLAY are display-only."
} catch {
    [void](Check 'harness.unexpected-exception' $false "$($_.Exception.Message) @ $($_.InvocationInfo.PositionMessage)")
} finally {
    try {
        $runHomePath = if ($script:runHome) { $script:runHome } else { $null }
        if ($runHomePath) {
            # Kill any chrome whose command line references this isolated home (never real Chrome).
            $alive = @(Get-CimInstance Win32_Process -Filter "Name='chrome.exe'" -ErrorAction SilentlyContinue | Where-Object { $_.CommandLine -and $_.CommandLine -like "*$runHomePath*" -and $_.CommandLine -notmatch '--type=' })
            foreach ($b in $alive) { try { & taskkill.exe /PID $b.ProcessId /F /T 2>$null | Out-Null } catch {} }
            Start-Sleep -Milliseconds 300
            $left = @(Get-CimInstance Win32_Process -Filter "Name='chrome.exe'" -ErrorAction SilentlyContinue | Where-Object { $_.CommandLine -and $_.CommandLine -like "*$runHomePath*" })
            if ($left.Count -gt 0) {
                foreach ($b in $left) { try { Stop-Process -Id $b.ProcessId -Force -ErrorAction SilentlyContinue } catch {} }
            }
            if (-not $KeepHome -and -not $explicitHome) { Remove-Item -LiteralPath $runHomePath -Recurse -Force -ErrorAction SilentlyContinue }
        }
        $env:WHORL_HOME = $originalEnvHome
        if ($null -ne $originalKernel) { $env:WHORL_KERNEL = $originalKernel } else { Remove-Item Env:WHORL_KERNEL -ErrorAction SilentlyContinue }
        if ($null -ne $originalKernelDir) { $env:WHORL_KERNEL_DIR = $originalKernelDir }
        if ($null -ne $originalDebug) { $env:WHORL_DESKTOP_DEBUG_CDP = $originalDebug }
        Remove-Item -LiteralPath $script:Scratch -Recurse -Force -ErrorAction SilentlyContinue
    } catch { Write-Warning "cleanup warning: $($_.Exception.Message)" }
    $passed = @($script:Checks | Where-Object status -eq 'PASS').Count
    $failed = @($script:Checks | Where-Object status -eq 'FAIL').Count
    Emit "SUMMARY: passed=$passed failed=$failed total=$($script:Checks.Count)"
    foreach ($c in @($script:Checks | Where-Object status -eq 'FAIL')) { Emit "FAILED CHECK: $($c.name) -> $(if ($c.detail -is [string]) { $c.detail } else { $c.detail | ConvertTo-Json -Compress -Depth 6 })" }
    $roundsForJson = @($script:Rounds | ForEach-Object {
        $x = [ordered]@{}
        foreach ($k in $_.Keys) { if ($k -ne 'rec') { $x[$k] = $_[$k] } }
        $x
    })
    $result = [ordered]@{
        timestamp = (Get-Date).ToString('o'); script = $PSCommandPath; platform = 'windows'; pwsh = "$($PSVersionTable.PSVersion)"; node = (Get-Version 'node')
        whorl = [ordered]@{ path = $script:Whorl; version = $whorlVersion; sha256 = $whorlSha; sizeBytes = (Get-Item $script:Whorl).Length; lastWriteTime = (Get-Item $script:Whorl).LastWriteTime.ToString('o') }
        kernel = [ordered]@{ path = $script:Kernel; version = $kernelVersion; sha256 = $kernelSha; sizeBytes = (Get-Item $script:Kernel).Length }
        isolatedHome = $script:runHome; keptHome = [bool]($KeepHome -or $explicitHome)
        binaryStaleness = [ordered]@{ olderThanNewestSource = (-not $binaryFresherThanSources); whorlMtime = $whorlMtime.ToString('o'); newestSourceMtime = $srcMtime.ToString('o'); rebuilt = $false; note = 'Informational only. Fixed release binary was tested as requested; no Rust rebuild performed.' }
        sourceNotes = @('whorl open reads --debug-cdp (clap bool); WHORL_DESKTOP_DEBUG_CDP is not consumed by CLI/launcher; WHORL_HOME and WHORL_KERNEL are respected.', 'zero-CDP uses MV3 control manifest with sw.js (chrome.scripting.executeScript) + bridge.js ISOLATED; debug-CDP uses legacy manifest without sw.js/bridge.js.', 'Live Chromium can overwrite external synthetic pref edits at startup/exit; debug-CDP live overwrite uses the requested copy-after-close real whorl close scrub proof; zero-CDP live path held.')
        rounds = $roundsForJson
        crashRecovery = $(if ($null -ne $crash) { $crash } else { [ordered]@{ skipped = $true } })
        stability = $(if ($null -ne $stable) { $stable } else { [ordered]@{ skipped = $true } })
        checks = $script:Checks
        summary = [ordered]@{ passed = $passed; failed = $failed; total = $script:Checks.Count; exitCode = if ($failed -eq 0) { 0 } else { 1 } }
    }
    [IO.File]::WriteAllText($script:JsonPath, ($result | ConvertTo-Json -Depth 16), [Text.UTF8Encoding]::new($false))
    Save-Log
    Emit "evidenceJson=$($script:JsonPath)"
    Emit "evidenceLog=$($script:LogPath)"
    if ($failed -gt 0) { exit 1 } else { exit 0 }
}
