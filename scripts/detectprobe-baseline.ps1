# detectprobe-baseline.ps1 —— 对显式 debug-CDP 的 whorl 窗口采集第三方检测站原始报告。
#
#   pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -Help
#   pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -Port 9300
#   pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -Window win_d728af_0001
#   pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -Port 9300 -Out app\evidence\detectprobe\150.0.7871.186\20261222T000000Z-debug-cdp.json
#
# 仅调用真实的 whorl-detectprobe sites --json；不合成、不补齐、不改写报告。
# 退出码：0 = 二进制报告全绿且无站点错误；1 = 端口/参数/落盘错误，或有红项/站点错误。

[CmdletBinding()]
param(
    [string]$KernelVersion = '150.0.7871.186',
    [string]$Out = '',
    [int]$Port = 0,
    [string]$Window = '',
    [Alias('Home')]
    [string]$DataHome = '',
    [switch]$Help
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$script:RepoRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$script:Usage = @'
detectprobe-baseline.ps1 —— 采集第三方检测站原始 JSON（仅限显式 debug-CDP 窗口）

用法（仓库根目录）:
  pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 [-KernelVersion <版本>] [-Out <文件.json>]
       [-Port <CDP端口> | -Window <窗口id> [-Home <whorl数据目录>]]
  pwsh -NoProfile -File .\scripts\detectprobe-baseline.ps1 -Help

参数:
  -KernelVersion  内核版本标签，用于默认输出目录；默认 150.0.7871.186。不会校验或修改内核。
  -Out            原始报告路径；默认 app\evidence\detectprobe\<KernelVersion>\<UTC时间戳>.json
                  （相对仓库根；显式相对路径相对当前目录）。拒绝覆盖已有文件。
  -Port           运行中窗口的 CDP 端口（1..65535）。与 -Window 二选一。
  -Window         whorl 数据目录 runtime.json 里的窗口 id；脚本读取 sessions[窗口].port。
  -Home           可选，whorl 数据目录；默认 WHORL_HOME、旧名 WHORL_HOME、仓库 data\。
  -Help           显示本帮助并退出 0，不探测端口、不运行检测。

前提——debug-CDP 是显式 opt-in:
  生产默认零 CDP（runtime.json 的 port=0），没有调试端口，无法用 CDP 探测。
  采集前必须显式打开调试端口（会改变被测面，不是生产零 CDP 基线）:
    whorl open <窗口id> --debug-cdp --detach
    # 或：whorl serve --debug-cdp，再经该服务的 API/UI 打开窗口
  若已有零 CDP 窗口在运行，先 whorl close <窗口id> 再以 --debug-cdp 重开。
  脚本先请求 http://127.0.0.1:<port>/json/version；不可达或非 CDP 响应则退出 1，不写证据。

执行:
  优先用已构建的 whorl-detectprobe.exe（target\release 后 target\debug），否则在
  app\core-rs 下回退 `cargo run --quiet -p whorl-detectprobe -- sites ...`。
  实际命令形态: <detectprobe> sites --port <port> --json
  站点: 内置全部 5 个（creepjs / pixelscan / sannysoft / browserleaks-canvas /
  browserleaks-webrtc）；每站默认最多等 120 秒，最坏约 10 分钟，站点结果含超时即 errors。

输出与退出码:
  stdout 打印每个站点的 [green]/[RED] 项、汇总、裁决、原始证据绝对路径；
  原始 JSON 原样原子落盘（UTF-8、无 BOM、不改内容）。二进制 stderr 转发到 stderr。
  0 = 报告全绿且无站点 errors；1 = 有红项/站点 errors，或脚本/二进制/IO 失败。
  不伪造缺失结果；读取/探测失败时不会创建 JSON 文件。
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
    param($Report, [int64]$ExpectedPort)
    if ($null -eq $Report) { throw '报告为空' }
    if ((Get-Prop $Report 'tool') -ne 'detectprobe-sites') {
        throw "报告 tool 不是 detectprobe-sites: $(Get-Prop $Report 'tool')"
    }
    $reportPort = Read-Count $Report 'port' 'report'
    if ($reportPort -ne $ExpectedPort) {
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
        [string]$WorkingDirectory
    )
    $psi = [System.Diagnostics.ProcessStartInfo]::new()
    $psi.FileName = $FilePath
    foreach ($arg in $ArgumentList) { $psi.ArgumentList.Add($arg) }
    $psi.WorkingDirectory = $WorkingDirectory
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $utf8 = [System.Text.UTF8Encoding]::new($false)
    $psi.StandardOutputEncoding = $utf8
    $psi.StandardErrorEncoding = $utf8
    $proc = [System.Diagnostics.Process]::new()
    $proc.StartInfo = $psi
    try {
        if (-not $proc.Start()) { throw "无法启动进程: $FilePath" }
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

if ($Help) {
    Write-Usage
    exit 0
}

try {
    if ([string]::IsNullOrWhiteSpace($KernelVersion) -or
        $KernelVersion -notmatch '^[0-9A-Za-z][0-9A-Za-z._-]*$' -or
        $KernelVersion.Contains('..')) {
        throw "-KernelVersion 不是安全的版本标签: '$KernelVersion'（例: 150.0.7871.186）"
    }
    $Window = $Window.Trim()
    if ($PSBoundParameters.ContainsKey('Port') -and $Port -ne 0 -and $Window -ne '') {
        throw '同时给了 -Port 与 -Window；只选一个（-Window 会自动从 runtime.json 解析端口）'
    }
    $resolvedPort = 0
    $sourceLabel = ''
    if ($Port -ne 0 -or $PSBoundParameters.ContainsKey('Port')) {
        if ($Port -lt 1 -or $Port -gt 65535) { throw "-Port 必须在 1..65535，收到 $Port" }
        $resolvedPort = $Port
        $sourceLabel = "port $Port"
    } elseif ($Window -ne '') {
        if (-not [string]::IsNullOrWhiteSpace($DataHome)) {
            $homeDir = $DataHome
        } elseif (-not [string]::IsNullOrWhiteSpace($env:WHORL_HOME)) {
            $homeDir = $env:WHORL_HOME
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
            throw "窗口 '$Window' 是生产零 CDP 会话（runtime.json port=0）：没有调试端口，无法做 CDP 检测。先 whorl close $Window，再显式重开：whorl open $Window --debug-cdp --detach（或 whorl serve --debug-cdp 后经该服务打开）。未写入证据文件。"
        }
        if ($windowPort -lt 1 -or $windowPort -gt 65535) {
            throw "runtime.json 窗口 '$Window' 的 port 无效: $windowPort"
        }
        $resolvedPort = [int]$windowPort
        $sourceLabel = "window $Window ($runtimeFile)"
    } else {
        throw '需要 -Port <CDP端口> 或 -Window <窗口id>；用 -Help 查看采集前提'
    }

    $versionUrl = "http://127.0.0.1:$resolvedPort/json/version"
    try {
        $versionInfo = Invoke-RestMethod -Uri $versionUrl -TimeoutSec 5 -NoProxy -ErrorAction Stop
    } catch {
        throw ("CDP 不可达: $versionUrl — $($_.Exception.Message)`n" +
            '仅支持显式 debug-CDP 窗口；生产默认零 CDP（port=0）没有调试端口，CDP 探针会被拒绝。' + "`n" +
            "先关闭旧的零 CDP 窗口，再显式重开: whorl open <窗口id> --debug-cdp --detach`n" +
            '或: whorl serve --debug-cdp（随后经该服务的 API/UI 打开窗口）。未写入证据文件。')
    }
    $wsUrl = [string](Get-Prop $versionInfo 'webSocketDebuggerUrl')
    if ([string]::IsNullOrWhiteSpace($wsUrl)) {
        throw "端口 $resolvedPort 的 /json/version 可达但不是可用 CDP 端点（缺 webSocketDebuggerUrl）: $versionUrl"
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
    if ($null -ne $built) {
        $fileName = [string]$built
        $exeArgs = @('sites', '--port', "$resolvedPort", '--json')
        $probeLabel = $fileName
    } else {
        $cargoCmd = Get-Command cargo -ErrorAction SilentlyContinue
        if ($null -eq $cargoCmd) {
            throw '未找到 whorl-detectprobe.exe（target\release 或 target\debug），PATH 中也没有 cargo。先在该 crate 上 cargo build -p whorl-detectprobe。未写入证据文件。'
        }
        $fileName = [string]$cargoCmd.Source
        $exeArgs = @('run', '--quiet', '--manifest-path', $manifest, '-p', 'whorl-detectprobe', '--',
            'sites', '--port', "$resolvedPort", '--json')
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
    $errorCount = $errors.Count
    if ($run.ExitCode -eq 0 -and ($redCount -gt 0 -or $errorCount -gt 0)) {
        throw "detectprobe 退出码与报告不一致（exit=0 但 red=$redCount errors=$errorCount），未写入证据文件。"
    }
    if ($run.ExitCode -eq 1 -and $redCount -eq 0 -and $errorCount -eq 0) {
        throw 'detectprobe 退出码与报告不一致（exit=1 但报告无红项且无 errors），未写入证据文件。'
    }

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
    if ($run.ExitCode -eq 0) {
        Write-Output 'verdict: GREEN (all reported items green; no site errors)'
    } else {
        Write-Output 'verdict: RED (red items or site errors; exit=1)'
    }
    Write-Output "raw evidence: $outFull"
    exit $run.ExitCode
} catch {
    [Console]::Error.WriteLine("detectprobe-baseline: 错误: $($_.Exception.Message)")
    exit 1
}
