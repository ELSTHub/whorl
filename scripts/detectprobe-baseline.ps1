# detectprobe-baseline.ps1 —— 对显式 debug-CDP 的 whorl 窗口采集第三方检测站原始报告，
# 支持 -Auto 隔离自动建窗/关窗清理，以及 -Baseline / -DiffLatest 回归比对。
#
#   pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -Help
#   pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -Auto -DiffLatest
#   pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -Port 9300
#   pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -Window win_d728af_0001
#   pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -Auto -Sites creepjs,sannysoft -Baseline old.json
#
# 仅调用真实的 whorl-detectprobe sites --json；不合成、不补齐、不改写原始 JSON 报告。
# 退出码：
#   未传基线：0 = 全绿且无站点 errors；1 = 有红项/站点 errors 或脚本/IO 失败。
#   传 -Baseline 或 -DiffLatest（命中历史基线）：0 = 无 NEW RED 且无站点 errors；1 = 有 NEW RED/errors 或脚本失败。

[CmdletBinding()]
param(
    [string]$KernelVersion = '159.0.8154.34',
    [string]$Out = '',
    [int]$Port = 0,
    [string]$Window = '',
    [Alias('Home')]
    [string]$DataHome = '',
    [switch]$Auto,
    [string]$Kernel = '',
    [string]$Whorl = '',
    [string]$Sites = '',
    [string]$Baseline = '',
    [switch]$DiffLatest,
    [switch]$KeepHome,
    [switch]$Help
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$script:RepoRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$script:Usage = @'
detectprobe-baseline.ps1 —— 采集第三方检测站原始 JSON（支持 -Auto 隔离建窗与基线回归 Diff）

用法（仓库根目录）:
  pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -Auto [-KernelVersion <版本>]
       [-Kernel <chrome.exe>] [-Whorl <whorl.exe>] [-Sites <csv>] [-Baseline <旧.json> | -DiffLatest] [-Out <文件.json>] [-KeepHome]
  pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 [-Port <CDP端口> | -Window <窗口id> [-Home <目录>]]
       [-KernelVersion <版本>] [-Sites <csv>] [-Baseline <旧.json> | -DiffLatest] [-Out <文件.json>]
  pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -Help

参数:
  -Auto           全自动隔离模式：建临时 WHORL_HOME -> 创建窗口 -> --debug-cdp 打开 -> 采集 -> 自动关闭清理。
                  与 -Port / -Window 互斥。
  -KernelVersion  内核版本标签，用于默认输出目录；默认 159.0.8154.34（-Auto 下若找到 -Kernel 且未显式指定，自动取 chrome.exe 版本）。
  -Kernel         仅 -Auto 使用：chrome.exe 路径（默认优先 data\kernel\aliasmode-* / vendor\aliasmode-*，回退 ungoogled-chromium_*）。
  -Whorl          仅 -Auto 使用：whorl.exe 路径（默认 target\release 后 target\debug）。
  -Sites          可选，透传给 `whorl-detectprobe sites --sites <csv>`（如 creepjs,sannysoft）。
  -Baseline       可选，指定历史基线 JSON；启用回归 Diff 门禁（仅 NEW RED 或 errors 导致 exit 1）。
  -DiffLatest     可选，自动在 app\evidence\detectprobe\<KernelVersion>\ 下取最新一份既有 .json 作为对比基线。
                  与 -Baseline 互斥。
  -Out            原始报告路径；默认 app\evidence\detectprobe\<KernelVersion>\<UTC时间戳>.json（拒绝覆盖已有文件）。
  -Port           运行中窗口的 CDP 端口（1..65535）。与 -Window / -Auto 互斥。
  -Window         whorl 数据目录 runtime.json 里的窗口 id；脚本读取 sessions[窗口].port。
  -Home           可选，whorl 数据目录；默认 WHORL_HOME、仓库 data\。
  -KeepHome       仅 -Auto 使用：结束后保留临时 WHORL_HOME。
  -Help           显示本帮助并退出 0。

输出与退出码:
  原始 JSON 原样原子落盘（UTF-8、无 BOM、不改内容）。Diff 结果仅打印到 stdout。
  无基线对比：0 = 全绿且无 errors；1 = 有红项/errors 或失败。
  有基线对比（命中历史基线）：0 = 无 NEW RED 且无 errors；1 = 有 NEW RED/errors 或失败。
'@

function Write-Usage {
    Write-Output $script:Usage
}

function Get-Prop {
    param($Object, [string]$Name)
    if ($null -eq $Object) { return $null }
    $prop = $Object.PSObject.Properties[$Name]
    if ($null -eq $prop) { return $null }
    return $prop.Value
}

function Read-Count {
    param($Object, [string]$Key, [string]$Context)
    $raw = Get-Prop $Object $Key
    if ($null -eq $raw -or $raw -is [bool] -or $raw -is [string]) {
        throw "$Context.$Key 缺失或不是整数"
    }
    $value = 0L
    try { $value = [int64]$raw } catch { throw "$Context.$Key 不是整数: $raw" }
    if ($value -lt 0) { throw "$Context.$Key 为负数: $value" }
    return $value
}

function Assert-Summary {
    param($Summary, [string]$Context)
    if ($null -eq $Summary) { throw "$Context 缺失" }
    $total = Read-Count $Summary 'total' $Context
    $green = Read-Count $Summary 'green' $Context
    $red = Read-Count $Summary 'red' $Context
    if ($total -ne ($green + $red)) {
        throw "$Context 计数不一致: total=$total green=$green red=$red"
    }
}

function Assert-ValidSitesReport {
    param($Report, [int64]$ExpectedPort, [switch]$SkipPortCheck)
    if ($null -eq $Report) { throw '报告为空' }
    if ((Get-Prop $Report 'tool') -ne 'detectprobe-sites') {
        throw "报告 tool 不是 detectprobe-sites: $(Get-Prop $Report 'tool')"
    }
    $reportPort = Read-Count $Report 'port' 'report'
    if (-not $SkipPortCheck -and $reportPort -ne $ExpectedPort) {
        throw "报告 port=$reportPort 与目标端口 $ExpectedPort 不一致"
    }
    Assert-Summary (Get-Prop $Report 'summary') 'report.summary'
    $sitesProp = $Report.PSObject.Properties['sites']
    if ($null -eq $sitesProp -or $null -eq $sitesProp.Value) { throw '报告缺少 sites 数组' }
    $sites = @($sitesProp.Value)
    foreach ($site in $sites) {
        $name = Get-Prop $site 'site'
        if ($name -isnot [string] -or [string]::IsNullOrWhiteSpace($name)) {
            throw 'sites[] 存在缺少 site 名称的条目'
        }
        if ($null -eq (Get-Prop $site 'url')) { throw "$name 缺少 url" }
        Assert-Summary (Get-Prop $site 'summary') "$name.summary"
        $itemsProp = $site.PSObject.Properties['items']
        if ($null -eq $itemsProp -or $null -eq $itemsProp.Value) {
            throw "$name 缺少 items 数组"
        }
        $items = @($itemsProp.Value)
        $itemSummary = Get-Prop $site 'summary'
        $itemCount = Read-Count $itemSummary 'total' "$name.summary"
        if ($itemCount -ne $items.Count) {
            throw "${name}: summary.total=$itemCount 与 items 数 $($items.Count) 不一致"
        }
        $greenCount = 0L
        $redCount = 0L
        foreach ($item in $items) {
            $id = Get-Prop $item 'id'
            $ok = Get-Prop $item 'ok'
            $detail = Get-Prop $item 'detail'
            if ($id -isnot [string] -or [string]::IsNullOrWhiteSpace($id)) {
                throw "${name}: items[] 存在缺少 id 的条目"
            }
            if ($ok -isnot [bool]) { throw "${name}.${id}: ok 不是布尔值" }
            if ($detail -isnot [string]) { throw "${name}.${id}: detail 不是字符串" }
            if ($ok) { $greenCount++ } else { $redCount++ }
        }
        if ($greenCount -ne (Read-Count $itemSummary 'green' "$name.summary") -or
            $redCount -ne (Read-Count $itemSummary 'red' "$name.summary")) {
            throw "${name}: summary 的 green/red 与 items 不一致"
        }
    }
    $errorsProp = $Report.PSObject.Properties['errors']
    if ($null -ne $errorsProp -and $null -ne $errorsProp.Value) {
        foreach ($err in @($errorsProp.Value)) {
            if ($err -isnot [string]) { throw 'report.errors[] 不是字符串' }
        }
    }
}

function Invoke-ExeCapture {
    param(
        [string]$FilePath,
        [string[]]$ArgumentList,
        [string]$WorkingDirectory,
        [hashtable]$EnvOverrides = @{}
    )
    $psi = [System.Diagnostics.ProcessStartInfo]::new()
    $psi.FileName = $FilePath
    foreach ($arg in $ArgumentList) { $psi.ArgumentList.Add($arg) }
    $psi.WorkingDirectory = $WorkingDirectory
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.RedirectStandardInput = $true
    foreach ($k in $EnvOverrides.Keys) {
        $v = $EnvOverrides[$k]
        if ($null -eq $v) {
            [void]$psi.Environment.Remove($k)
        } else {
            $psi.Environment[$k] = [string]$v
        }
    }
    $utf8 = [System.Text.UTF8Encoding]::new($false)
    $psi.StandardOutputEncoding = $utf8
    $psi.StandardErrorEncoding = $utf8
    $proc = [System.Diagnostics.Process]::new()
    $proc.StartInfo = $psi
    try {
        if (-not $proc.Start()) { throw "无法启动进程: $FilePath" }
        try { $proc.StandardInput.Close() } catch {}
        $outTask = $proc.StandardOutput.ReadToEndAsync()
        $errTask = $proc.StandardError.ReadToEndAsync()
        $proc.WaitForExit()
        $stdout = $outTask.GetAwaiter().GetResult()
        $stderr = $errTask.GetAwaiter().GetResult()
        $exitCode = $proc.ExitCode
    } finally {
        $proc.Dispose()
    }
    return [pscustomobject]@{ ExitCode = $exitCode; StdOut = $stdout; StdErr = $stderr }
}

function Resolve-AutoWhorl([string]$Explicit) {
    if (-not [string]::IsNullOrWhiteSpace($Explicit)) {
        if (-not (Test-Path -LiteralPath $Explicit -PathType Leaf)) { throw "指定的 -Whorl 不存在: $Explicit" }
        return (Resolve-Path -LiteralPath $Explicit).Path
    }
    foreach ($rel in @('app\core-rs\target\release\whorl.exe', 'app\core-rs\target\debug\whorl.exe')) {
        $p = Join-Path $script:RepoRoot $rel
        if (Test-Path -LiteralPath $p -PathType Leaf) { return (Resolve-Path -LiteralPath $p).Path }
    }
    throw '未找到 whorl.exe（target\release 或 target\debug）；请先构建 cargo build --manifest-path app\core-rs\Cargo.toml --release -p whorl-cli'
}

function Resolve-AutoKernel([string]$Explicit) {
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
    throw '未找到可用 Chromium 内核。请先执行 whorl kernel install 159.0.8154.34 或传入 -Kernel <chrome.exe>'
}

function Build-ItemIndex($Report) {
    $map = @{}
    foreach ($site in @($Report.sites)) {
        $sName = [string](Get-Prop $site 'site')
        foreach ($item in @($site.items)) {
            $key = "$sName.$([string]$item.id)"
            $map[$key] = [pscustomobject]@{
                Key    = $key
                Ok     = [bool]$item.ok
                Detail = [string]$item.detail
            }
        }
    }
    return $map
}

function Compare-Reports($Current, $Base) {
    $curMap = Build-ItemIndex $Current
    $baseMap = Build-ItemIndex $Base
    $newRed = [System.Collections.Generic.List[object]]::new()
    $knownRed = [System.Collections.Generic.List[object]]::new()
    $fixed = [System.Collections.Generic.List[object]]::new()
    foreach ($k in ($curMap.Keys | Sort-Object)) {
        $c = $curMap[$k]
        $b = if ($baseMap.ContainsKey($k)) { $baseMap[$k] } else { $null }
        if (-not $c.Ok) {
            if ($null -eq $b -or $b.Ok) {
                $newRed.Add($c)
            } else {
                $knownRed.Add($c)
            }
        } elseif ($null -ne $b -and -not $b.Ok) {
            $fixed.Add($c)
        }
    }
    return [pscustomobject]@{
        NewRed   = $newRed
        KnownRed = $knownRed
        Fixed    = $fixed
    }
}

if ($Help) {
    Write-Usage
    exit 0
}

$autoHome = ''
$autoWhorlExe = ''
$autoWinId = ''
$autoEnv = @{}

try {
    $Window = $Window.Trim()
    $hasPort = ($Port -ne 0 -or $PSBoundParameters.ContainsKey('Port'))
    $hasWin = ($Window -ne '')
    $modeCount = @($Auto.IsPresent, $hasPort, $hasWin) | Where-Object { $_ } | Measure-Object | Select-Object -ExpandProperty Count
    if ($modeCount -eq 0) {
        throw '需要 -Auto、-Port <CDP端口> 或 -Window <窗口id> 三选一；用 -Help 查看用法'
    }
    if ($modeCount -gt 1) {
        throw '-Auto、-Port、-Window 互斥，只能指定一个'
    }
    if (-not [string]::IsNullOrWhiteSpace($Baseline) -and $DiffLatest) {
        throw '-Baseline 与 -DiffLatest 互斥，只能指定一个'
    }

    $resolvedPort = 0
    $sourceLabel = ''
    if ($Auto) {
        $autoWhorlExe = Resolve-AutoWhorl $Whorl
        $autoKernelExe = Resolve-AutoKernel $Kernel
        if (-not $PSBoundParameters.ContainsKey('KernelVersion')) {
            $vi = (Get-Item -LiteralPath $autoKernelExe).VersionInfo
            $detectedVer = if ($vi.ProductVersion) { $vi.ProductVersion.Trim() } elseif ($vi.FileVersion) { $vi.FileVersion.Trim() } else { '' }
            if ($detectedVer -match '^[0-9A-Za-z][0-9A-Za-z._-]*$' -and -not $detectedVer.Contains('..')) {
                $KernelVersion = $detectedVer
            }
        }
        $autoHome = Join-Path ([IO.Path]::GetTempPath()) ('whorl-detectprobe-auto-' + [guid]::NewGuid().ToString('N'))
        New-Item -ItemType Directory -Force -Path $autoHome | Out-Null
        $autoEnv = @{
            WHORL_HOME       = $autoHome
            WHORL_KERNEL     = $autoKernelExe
            WHORL_KERNEL_DIR = $null
        }
        $cr = Invoke-ExeCapture -FilePath $autoWhorlExe -ArgumentList @('create', '--name', 'detectprobe-auto', '--os', 'windows', '--json') -WorkingDirectory $script:RepoRoot -EnvOverrides $autoEnv
        if ($cr.ExitCode -ne 0) {
            throw "-Auto 创建临时窗口失败 (exit=$($cr.ExitCode)): $($cr.StdErr)"
        }
        $created = @($cr.StdOut | ConvertFrom-Json)
        if ($created.Count -eq 0 -or [string]::IsNullOrWhiteSpace([string]$created[0].id)) {
            throw "-Auto create 未返回窗口 id: $($cr.StdOut)"
        }
        $autoWinId = [string]$created[0].id
        $op = Invoke-ExeCapture -FilePath $autoWhorlExe -ArgumentList @('open', $autoWinId, '--debug-cdp', '--detach') -WorkingDirectory $script:RepoRoot -EnvOverrides $autoEnv
        if ($op.ExitCode -ne 0) {
            throw "-Auto 启动 --debug-cdp 窗口失败 (exit=$($op.ExitCode)): $($op.StdErr)"
        }
        $rtFile = Join-Path $autoHome 'runtime.json'
        $deadline = [DateTime]::UtcNow.AddSeconds(30)
        while ([DateTime]::UtcNow -lt $deadline) {
            if (Test-Path -LiteralPath $rtFile -PathType Leaf) {
                try {
                    $rt = Get-Content -LiteralPath $rtFile -Raw -Encoding UTF8 | ConvertFrom-Json
                    $sessions = Get-Prop $rt 'sessions'
                    $sess = if ($sessions) { Get-Prop $sessions $autoWinId } else { $null }
                    $p = if ($sess) { Get-Prop $sess 'port' } else { $null }
                    if ($null -ne $p -and [int]$p -gt 0) {
                        $resolvedPort = [int]$p
                        break
                    }
                } catch {}
            }
            Start-Sleep -Milliseconds 200
        }
        if ($resolvedPort -le 0) {
            throw "-Auto 未在 $rtFile 中等到窗口 $autoWinId 的 debug-CDP 端口"
        }
        $sourceLabel = "auto window $autoWinId (kernel=$autoKernelExe, home=$autoHome)"
    } elseif ($hasPort) {
        if ($Port -lt 1 -or $Port -gt 65535) { throw "-Port 必须在 1..65535，收到 $Port" }
        $resolvedPort = $Port
        $sourceLabel = "port $Port"
    } else {
        if (-not [string]::IsNullOrWhiteSpace($DataHome)) {
            $homeDir = $DataHome
        } elseif (-not [string]::IsNullOrWhiteSpace($env:WHORL_HOME)) {
            $homeDir = $env:WHORL_HOME
        } else {
            $homeDir = Join-Path $script:RepoRoot 'data'
        }
        $homeDir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($homeDir)
        $runtimeFile = Join-Path $homeDir 'runtime.json'
        if (-not (Test-Path -LiteralPath $runtimeFile -PathType Leaf)) {
            throw "找不到 runtime.json: $runtimeFile（用 -Home 指定 whorl 数据目录）"
        }
        $runtime = Get-Content -LiteralPath $runtimeFile -Raw -Encoding UTF8 | ConvertFrom-Json
        $sessions = Get-Prop $runtime 'sessions'
        if ($null -eq $sessions) { throw "$runtimeFile 没有 sessions 表" }
        $sessionProp = $sessions.PSObject.Properties[$Window]
        if ($null -eq $sessionProp) {
            $known = @($sessions.PSObject.Properties.Name) -join ', '
            if ($known -eq '') { $known = '（空）' }
            throw "runtime.json 中找不到窗口 '$Window'（当前会话: $known）"
        }
        $rawPort = Get-Prop $sessionProp.Value 'port'
        if ($null -eq $rawPort -or $rawPort -is [bool] -or $rawPort -is [string]) {
            throw "runtime.json 窗口 '$Window' 的 port 缺失或不是整数"
        }
        $windowPort = [int64]$rawPort
        if ($windowPort -eq 0) {
            throw "窗口 '$Window' 是生产零 CDP 会话（runtime.json port=0）：没有调试端口，无法做 CDP 检测。先 whorl close $Window，再显式重开：whorl open $Window --debug-cdp --detach。未写入证据文件。"
        }
        if ($windowPort -lt 1 -or $windowPort -gt 65535) {
            throw "runtime.json 窗口 '$Window' 的 port 无效: $windowPort"
        }
        $resolvedPort = [int]$windowPort
        $sourceLabel = "window $Window ($runtimeFile)"
    }

    if ([string]::IsNullOrWhiteSpace($KernelVersion) -or
        $KernelVersion -notmatch '^[0-9A-Za-z][0-9A-Za-z._-]*$' -or
        $KernelVersion.Contains('..')) {
        throw "-KernelVersion 不是安全的版本标签: '$KernelVersion'（例: 159.0.8154.34）"
    }

    # Resolve baseline file BEFORE writing new output so -DiffLatest never picks the file we are about to write
    $baselinePath = ''
    $baselineReport = $null
    if (-not [string]::IsNullOrWhiteSpace($Baseline)) {
        $baselinePath = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Baseline)
        if (-not (Test-Path -LiteralPath $baselinePath -PathType Leaf)) {
            throw "指定的 -Baseline 不存在: $baselinePath"
        }
    } elseif ($DiffLatest) {
        $verDir = Join-Path (Join-Path (Join-Path $script:RepoRoot 'app') 'evidence') (Join-Path 'detectprobe' $KernelVersion)
        if (Test-Path -LiteralPath $verDir -PathType Container) {
            $latest = Get-ChildItem -LiteralPath $verDir -Recurse -File -Filter '*.json' -ErrorAction SilentlyContinue |
                Sort-Object LastWriteTimeUtc -Descending |
                Select-Object -First 1
            if ($latest) { $baselinePath = $latest.FullName }
        }
    }
    if (-not [string]::IsNullOrWhiteSpace($baselinePath)) {
        $baselineReport = Get-Content -LiteralPath $baselinePath -Raw -Encoding UTF8 | ConvertFrom-Json -ErrorAction Stop
        Assert-ValidSitesReport -Report $baselineReport -ExpectedPort 0 -SkipPortCheck
    }

    $versionUrl = "http://127.0.0.1:$resolvedPort/json/version"
    $versionInfo = $null
    $cdpDeadline = [DateTime]::UtcNow.AddSeconds(15)
    while ([DateTime]::UtcNow -lt $cdpDeadline) {
        try {
            $versionInfo = Invoke-RestMethod -Uri $versionUrl -TimeoutSec 3 -NoProxy -ErrorAction Stop
            if ($versionInfo -and (Get-Prop $versionInfo 'webSocketDebuggerUrl')) { break }
        } catch {
            if (-not $Auto) {
                throw ("CDP 不可达: $versionUrl — $($_.Exception.Message)`n" +
                    '仅支持显式 debug-CDP 窗口；生产默认零 CDP（port=0）没有调试端口，CDP 探针会被拒绝。未写入证据文件。')
            }
        }
        Start-Sleep -Milliseconds 250
    }
    $wsUrl = [string](Get-Prop $versionInfo 'webSocketDebuggerUrl')
    if ([string]::IsNullOrWhiteSpace($wsUrl)) {
        throw "端口 $resolvedPort 的 /json/version 不可达或缺少 webSocketDebuggerUrl: $versionUrl"
    }

    if ([string]::IsNullOrWhiteSpace($Out)) {
        $stamp = [DateTime]::UtcNow.ToString("yyyyMMdd'T'HHmmss'Z'", [Globalization.CultureInfo]::InvariantCulture)
        $evidenceRoot = Join-Path (Join-Path $script:RepoRoot 'app') 'evidence'
        $outFull = Join-Path (Join-Path (Join-Path $evidenceRoot 'detectprobe') $KernelVersion) ($stamp + '.json')
    } else {
        $outFull = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Out)
    }
    if (-not $outFull.EndsWith('.json', [StringComparison]::OrdinalIgnoreCase)) {
        throw "-Out 必须是 .json 文件: $outFull"
    }
    if (Test-Path -LiteralPath $outFull) {
        throw "证据文件已存在，拒绝覆盖: $outFull（换一个 -Out）"
    }

    $manifest = Join-Path (Join-Path $script:RepoRoot 'app\core-rs') 'Cargo.toml'
    $builtCandidates = @(
        (Join-Path $script:RepoRoot 'app\core-rs\target\release\whorl-detectprobe.exe'),
        (Join-Path $script:RepoRoot 'app\core-rs\target\debug\whorl-detectprobe.exe')
    )
    $built = $builtCandidates | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
    $sitesExtra = @()
    if (-not [string]::IsNullOrWhiteSpace($Sites)) {
        $sitesExtra = @('--sites', $Sites.Trim())
    }
    if ($null -ne $built) {
        $fileName = [string]$built
        $exeArgs = @('sites', '--port', "$resolvedPort", '--json') + $sitesExtra
        $probeLabel = "$fileName $($exeArgs -join ' ')"
    } else {
        $cargoCmd = Get-Command cargo -ErrorAction SilentlyContinue
        if ($null -eq $cargoCmd) {
            throw '未找到 whorl-detectprobe.exe（target\release 或 target\debug），PATH 中也没有 cargo。先 cargo build -p whorl-detectprobe。未写入证据文件。'
        }
        $fileName = [string]$cargoCmd.Source
        $exeArgs = @('run', '--quiet', '--manifest-path', $manifest, '-p', 'whorl-detectprobe', '--',
            'sites', '--port', "$resolvedPort", '--json') + $sitesExtra
        $probeLabel = "cargo run --quiet -p whorl-detectprobe -- sites --port $resolvedPort --json"
    }

    $run = Invoke-ExeCapture -FilePath $fileName -ArgumentList $exeArgs -WorkingDirectory $script:RepoRoot
    if (-not [string]::IsNullOrWhiteSpace($run.StdErr)) {
        [Console]::Error.Write($run.StdErr)
        if (-not $run.StdErr.EndsWith("`n")) { [Console]::Error.WriteLine() }
    }
    if ($run.ExitCode -ne 0 -and $run.ExitCode -ne 1) {
        throw "detectprobe 异常退出（exit=$($run.ExitCode)），未写入证据文件。命令: $probeLabel"
    }
    $report = $null
    try {
        $report = $run.StdOut | ConvertFrom-Json -ErrorAction Stop
    } catch {
        throw "detectprobe 未产出有效 JSON（exit=$($run.ExitCode)）: $($_.Exception.Message)。未写入证据文件。"
    }
    try {
        Assert-ValidSitesReport -Report $report -ExpectedPort $resolvedPort
    } catch {
        throw "detectprobe JSON 报告形状不符: $($_.Exception.Message)。未写入证据文件。"
    }
    $summary = Get-Prop $report 'summary'
    $redCount = Read-Count $summary 'red' 'report.summary'
    $errorsProp = $report.PSObject.Properties['errors']
    if ($null -ne $errorsProp -and $null -ne $errorsProp.Value) {
        $errors = @($errorsProp.Value)
    } else {
        $errors = @()
    }
    $errorCount = @($errors).Count
    if ($run.ExitCode -eq 0 -and ($redCount -gt 0 -or $errorCount -gt 0)) {
        throw "detectprobe 退出码与报告不一致（exit=0 但 red=$redCount errors=$errorCount），未写入证据文件。"
    }
    if ($run.ExitCode -eq 1 -and $redCount -eq 0 -and $errorCount -eq 0) {
        throw 'detectprobe 退出码与报告不一致（exit=1 但报告无红项且无 errors），未写入证据文件。'
    }

    # Atomic write of raw unmodified JSON
    $outDir = Split-Path -Parent $outFull
    [void][IO.Directory]::CreateDirectory($outDir)
    $tmp = Join-Path $outDir ('.' + [IO.Path]::GetFileName($outFull) + '.' + [Guid]::NewGuid().ToString('N') + '.tmp')
    try {
        [IO.File]::WriteAllText($tmp, $run.StdOut, [Text.UTF8Encoding]::new($false))
        if (Test-Path -LiteralPath $outFull) {
            throw "证据文件已存在，拒绝覆盖: $outFull"
        }
        [IO.File]::Move($tmp, $outFull, $false)
    } finally {
        if (Test-Path -LiteralPath $tmp) {
            Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue
        }
    }

    Write-Output 'detectprobe sites baseline — debug-CDP explicit opt-in (NOT production zero-CDP equivalence)'
    Write-Output "target: $sourceLabel  kernel-label: $KernelVersion  port: $resolvedPort"
    foreach ($site in @($report.sites)) {
        $siteSummary = Get-Prop $site 'summary'
        Write-Output ''
        Write-Output ("[{0}] {1} ({2}/{3} green, {4} ms)" -f (Get-Prop $site 'site'), (Get-Prop $site 'url'),
            (Read-Count $siteSummary 'green' 'site.summary'), (Read-Count $siteSummary 'total' 'site.summary'),
            (Get-Prop $site 'durationMs'))
        foreach ($item in @($site.items)) {
            $mark = if ([bool]$item.ok) { '[green]' } else { '[RED]  ' }
            Write-Output ("  {0} {1} — {2}" -f $mark, $item.id, $item.detail)
        }
    }
    if ($errorCount -gt 0) {
        Write-Output ''
        Write-Output 'errors:'
        foreach ($err in $errors) { Write-Output "  - $err" }
    }
    Write-Output ''
    Write-Output ("summary: total={0} green={1} red={2} sites={3} errors={4}" -f
        (Read-Count $summary 'total' 'report.summary'), (Read-Count $summary 'green' 'report.summary'),
        $redCount, @($report.sites).Count, $errorCount)

    $finalExit = $run.ExitCode
    if ($null -ne $baselineReport) {
        $diff = Compare-Reports $report $baselineReport
        Write-Output ''
        Write-Output "baseline diff vs: $baselinePath"
        $newRedList = @($diff.NewRed)
        $knownRedList = @($diff.KnownRed)
        $fixedList = @($diff.Fixed)
        Write-Output ("  NEW RED:   {0}" -f $newRedList.Count)
        foreach ($x in $newRedList) { Write-Output ("    [NEW RED]   {0} — {1}" -f $x.Key, $x.Detail) }
        Write-Output ("  KNOWN RED: {0}" -f $knownRedList.Count)
        foreach ($x in $knownRedList) { Write-Output ("    [KNOWN RED] {0} — {1}" -f $x.Key, $x.Detail) }
        Write-Output ("  FIXED:     {0}" -f $fixedList.Count)
        foreach ($x in $fixedList) { Write-Output ("    [FIXED]     {0} — {1}" -f $x.Key, $x.Detail) }
        if ($newRedList.Count -eq 0 -and $errorCount -eq 0) {
            Write-Output 'verdict: PASS (baseline diff: 0 NEW RED, 0 site errors)'
            $finalExit = 0
        } else {
            Write-Output ("verdict: REGRESSION (NEW RED={0}, site errors={1}; exit=1)" -f $newRedList.Count, $errorCount)
            $finalExit = 1
        }
    } else {
        if ($DiffLatest) {
            Write-Output 'baseline diff: 首次建基线（未找到同版本历史基线），按普通模式判定。'
        }
        if ($run.ExitCode -eq 0) {
            Write-Output 'verdict: GREEN (all reported items green; no site errors)'
        } else {
            Write-Output 'verdict: RED (red items or site errors; exit=1)'
        }
    }
    Write-Output "raw evidence: $outFull"
    exit $finalExit
} catch {
    [Console]::Error.WriteLine("detectprobe-baseline: 错误: $($_.Exception.Message)")
    exit 1
} finally {
    if ($Auto -and -not [string]::IsNullOrWhiteSpace($autoHome)) {
        try {
            if (-not [string]::IsNullOrWhiteSpace($autoWinId) -and -not [string]::IsNullOrWhiteSpace($autoWhorlExe)) {
                [void](Invoke-ExeCapture -FilePath $autoWhorlExe -ArgumentList @('close', $autoWinId) -WorkingDirectory $script:RepoRoot -EnvOverrides $autoEnv)
            }
            $norm = $autoHome.TrimEnd('\')
            $esc = $norm.Replace('\', '\\')
            $alive = @(Get-CimInstance Win32_Process -Filter "Name='chrome.exe'" -ErrorAction SilentlyContinue |
                Where-Object { $_.CommandLine -and ($_.CommandLine -like "*$norm*" -or $_.CommandLine -like "*$esc*") -and $_.CommandLine -notmatch '--type=' })
            foreach ($p in $alive) {
                try { & taskkill.exe /PID $p.ProcessId /F /T 2>$null | Out-Null } catch {}
            }
            if (-not $KeepHome -and (Test-Path -LiteralPath $autoHome)) {
                Remove-Item -LiteralPath $autoHome -Recurse -Force -ErrorAction SilentlyContinue
            }
        } catch {
            Write-Warning "detectprobe-baseline cleanup warning: $($_.Exception.Message)"
        }
    }
}
