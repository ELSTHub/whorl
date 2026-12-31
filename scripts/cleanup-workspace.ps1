#Requires -Version 7.0
<#
.SYNOPSIS
    Whorl 工作区清理（零新依赖，阈值自动清）。
.DESCRIPTION
    默认清理 .codex-test-target、data/.tmp-* 与超过阈值的 Cargo target；
    -IncludeWorktrees 额外按安全条件清理 .claude/worktrees/* 与 worktree-* 分支。
.EXAMPLE
    pwsh -NoProfile -ExecutionPolicy Bypass -File scripts/cleanup-workspace.ps1 -DryRun
#>
[CmdletBinding()]
param(
    [ValidateRange(0, [double]::MaxValue)][double]$MaxTargetGB = 10,
    [switch]$ForceTargets,
    [switch]$IncludeWorktrees,
    [switch]$ForceDirtyWorktrees,
    [switch]$KeepData,
    [switch]$DryRun
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
try { [Console]::OutputEncoding = [System.Text.Encoding]::UTF8 } catch {}
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$script:rootFull = [System.IO.Path]::GetFullPath($RepoRoot).TrimEnd('\', '/')
$script:cmp = if ($IsWindows) { [System.StringComparison]::OrdinalIgnoreCase } else { [System.StringComparison]::Ordinal }
$script:reclaimed = [int64]0; $script:removed = 0; $script:skipped = 0; $script:branches = 0
$script:failures = [System.Collections.Generic.List[string]]::new()

function Format-GiB([int64]$Bytes) { ('{0:N2} GiB' -f ($Bytes / 1GB)) }

function Get-FreeSpaceGiB {
    try { [math]::Round(([System.IO.DriveInfo]::new([System.IO.Path]::GetPathRoot($RepoRoot))).AvailableFreeSpace / 1GB, 2) } catch { $null }
}

# 仅允许仓库内部的严格子路径，拒绝空路径、根目录、父目录逃逸
function Assert-InsideRepo([string]$Path) {
    if ([string]::IsNullOrWhiteSpace($Path)) { throw '非法空路径' }
    $full = [System.IO.Path]::GetFullPath($Path).TrimEnd('\', '/')
    if ($full -eq $script:rootFull -or -not $full.StartsWith($script:rootFull + [System.IO.Path]::DirectorySeparatorChar, $script:cmp)) {
        throw "路径不在仓库内部，拒绝删除: $full"
    }
    return $full
}

# 不跟随符号链接 / junction 的快速目录大小统计
function Get-DirSize([string]$Path) {
    if (-not (Test-Path -LiteralPath $Path)) { return [int64]0 }
    $item = Get-Item -LiteralPath $Path -Force -ErrorAction SilentlyContinue
    if (-not $item -or ($item.Attributes -band [System.IO.FileAttributes]::ReparsePoint)) { return [int64]0 }
    if (-not $item.PSIsContainer) { return [int64]$item.Length }
    $opts = [System.IO.EnumerationOptions]::new()
    $opts.RecurseSubdirectories = $true
    $opts.AttributesToSkip = [System.IO.FileAttributes]::ReparsePoint
    $opts.IgnoreInaccessible = $true
    [int64]$sum = 0
    try { foreach ($f in [System.IO.Directory]::EnumerateFiles($Path, '*', $opts)) { try { $sum += ([System.IO.FileInfo]::new($f)).Length } catch {} } } catch {}
    return $sum
}

function Remove-DirSafe {
    param([string]$Path, [string]$Reason, [int64]$KnownBytes = -1, [switch]$NoByteCount)
    if (-not (Test-Path -LiteralPath $Path)) { return }
    try { $full = Assert-InsideRepo $Path } catch {
        $script:failures.Add("$Path : $($_.Exception.Message)"); Write-Warning $_.Exception.Message; return
    }
    $rel = [System.IO.Path]::GetRelativePath($script:rootFull, $full)
    $bytes = if ($KnownBytes -ge 0) { $KnownBytes } else { Get-DirSize $full }
    if (-not $DryRun) {
        try {
            $item = Get-Item -LiteralPath $full -Force
            if ($item.Attributes -band [System.IO.FileAttributes]::ReparsePoint) {
                # junction / symlink 只解除链接本身，不触碰目标内容
                if ($item.PSIsContainer) { [System.IO.Directory]::Delete($full, $false) } else { [System.IO.File]::Delete($full) }
            } elseif (-not $item.PSIsContainer) { Remove-Item -LiteralPath $full -Force -ErrorAction Stop }
            elseif ($IsWindows) {
                & cmd.exe /d /c rmdir /s /q "`"$full`"" > $null 2>&1
                if ($LASTEXITCODE -ne 0 -and (Test-Path -LiteralPath $full)) { Remove-Item -LiteralPath $full -Recurse -Force -ErrorAction Stop }
            } else { Remove-Item -LiteralPath $full -Recurse -Force -ErrorAction Stop }
        } catch { Write-Warning "删除 $rel 出现异常: $($_.Exception.Message)" }
        if (Test-Path -LiteralPath $full) { $script:failures.Add("删除失败: $rel"); Write-Warning "删除失败（目录仍存在）: $rel"; return }
    }
    if (-not $NoByteCount) { $script:reclaimed += $bytes }
    $script:removed++
    $tag = if ($DryRun) { '[DRY] 将删除' } else { '[OK] 已删除' }
    Write-Output "  $tag $rel（$(Format-GiB $bytes)，$Reason）"
}

function Invoke-Git {
    param([string[]]$GitArgs, [string]$WorkDir = $RepoRoot)
    $out = & git -C $WorkDir @GitArgs 2>&1
    [pscustomobject]@{ ExitCode = $LASTEXITCODE; Output = @($out | ForEach-Object { $_.ToString() }) }
}

function Get-WorktreeList {
    $res = Invoke-Git @('-c', 'core.quotePath=false', 'worktree', 'list', '--porcelain')
    $list = [System.Collections.Generic.List[object]]::new()
    if ($res.ExitCode -ne 0) { return [pscustomobject]@{ Ok = $false; Items = $list.ToArray() } }
    $cur = $null
    foreach ($line in $res.Output) {
        if ($line.StartsWith('worktree ')) {
            if ($cur) { $list.Add([pscustomobject]$cur) }
            $cur = @{ Path = [System.IO.Path]::GetFullPath($line.Substring(9).Trim('"')); Branch = ''; Locked = $false; LockReason = '' }
        } elseif ($cur -and $line.StartsWith('branch ')) { $cur.Branch = $line.Substring(7) }
        elseif ($cur -and ($line -eq 'locked' -or $line.StartsWith('locked '))) {
            $cur.Locked = $true
            $cur.LockReason = if ($line.Length -gt 7) { $line.Substring(7).Trim() } else { '' }
        }
    }
    if ($cur) { $list.Add([pscustomobject]$cur) }
    [pscustomobject]@{ Ok = $true; Items = $list.ToArray() }
}

function Get-ActiveProcesses {
    # 包装为对象返回，避免空数组被展开为 $null 而误判为读取失败
    try {
        if ($IsWindows) {
            $lines = @(Get-CimInstance Win32_Process -Filter "Name='claude.exe' OR Name='cargo.exe' OR Name='rustc.exe'" -ErrorAction Stop | ForEach-Object { $_.CommandLine } | Where-Object { $_ })
        } else {
            $lines = @()
            foreach ($p in [System.IO.Directory]::GetDirectories('/proc')) {
                try { $c = [System.IO.File]::ReadAllText((Join-Path $p 'cmdline')).Replace([char]0, ' '); if ($c -match '(claude|cargo|rustc)(\.exe)?(\s|$)') { $lines += $c } } catch {}
            }
        }
        return [pscustomobject]@{ Ok = $true; Lines = $lines }
    } catch { Write-Warning "无法读取进程命令行: $($_.Exception.Message)"; return [pscustomobject]@{ Ok = $false; Lines = @() } }
}

function Test-PathReferenced([string[]]$CmdLines, [string]$FullPath, [string]$RelPath) {
    # 路径后不允许紧跟字母数字、_ 或 . -，避免 worktrees/foo 误匹配 worktrees/foo-2
    $escF = [regex]::Escape($FullPath); $escF2 = [regex]::Escape($FullPath.Replace('\', '/'))
    $escR = [regex]::Escape($RelPath); $escR2 = [regex]::Escape($RelPath.Replace('\', '/'))
    $pat = "($escF|$escF2|$escR|$escR2)(?![\w.-])"
    $escName = [regex]::Escape((Split-Path -Leaf $FullPath))
    # 同时识别 claude -w <name> / --worktree <name>（命令行里不含完整路径）
    $wtArgPat = "(?i)\bclaude(?:\.exe)?\b.*(?:\s|^)(?:-w|--worktree)(?:=|\s+)`"?$escName`"?(?![\w.-])"
    $opts = if ($IsWindows) { [System.Text.RegularExpressions.RegexOptions]::IgnoreCase } else { [System.Text.RegularExpressions.RegexOptions]::None }
    foreach ($cmd in $CmdLines) {
        if ([regex]::IsMatch($cmd, $pat, $opts) -or [regex]::IsMatch($cmd, $wtArgPat)) { return $true }
    }
    return $false
}

# 仅当锁格式为 "claude session ... (pid N)" 且该 PID 已退出（或不再是 claude 进程）时视作过期锁
function Test-StaleClaudeLock([string]$LockReason) {
    if ([string]::IsNullOrWhiteSpace($LockReason)) { return $false }
    if ($LockReason -notmatch '(?i)^claude session\s+.+\(pid\s+(\d+)\)$') { return $false }
    [int]$lockPid = 0
    if (-not [int]::TryParse($Matches[1], [ref]$lockPid) -or $lockPid -le 0) { return $false }
    $proc = Get-Process -Id $lockPid -ErrorAction SilentlyContinue
    if (-not $proc) { return $true }
    return ($proc.ProcessName -notmatch '(?i)^claude$')
}

function Get-BranchAhead([string]$BranchRef) {
    $r = Invoke-Git @('rev-list', '--count', "refs/heads/main..$BranchRef")
    [int]$n = -1
    if ($r.ExitCode -ne 0 -or -not [int]::TryParse(($r.Output | Select-Object -First 1), [ref]$n)) { return -1 }
    return $n
}

function Invoke-WorktreeCleanup {
    Write-Output "`n== .claude/worktrees 与 worktree-* 分支 =="
    $wtRoot = Join-Path (Join-Path $RepoRoot '.claude') 'worktrees'
    $wtRootFull = [System.IO.Path]::GetFullPath($wtRoot)
    if ((Invoke-Git @('rev-parse', '--git-dir')).ExitCode -ne 0) { Write-Warning '当前目录不是 git 仓库，跳过 worktree 检查。'; $script:skipped++; return }
    $hasMain = ((Invoke-Git @('rev-parse', '--verify', '--quiet', 'refs/heads/main')).ExitCode -eq 0)
    if (-not $hasMain) { Write-Warning '未找到本地 main 分支 (refs/heads/main)，跳过 worktree 移除与分支删除（绝不强制删除）。' }

    $wl = Get-WorktreeList
    $candidates = @($wl.Items | Where-Object {
        $rel = [System.IO.Path]::GetRelativePath($wtRootFull, $_.Path)
        $_.Path.StartsWith($wtRootFull + [System.IO.Path]::DirectorySeparatorChar, $script:cmp) -and $rel -ne '.' -and $rel -notmatch '[\\/]'
    })
    if (Test-Path -LiteralPath $wtRoot) {
        $candPaths = @($candidates | ForEach-Object { $_.Path })
        foreach ($child in @(Get-ChildItem -LiteralPath $wtRoot -Force -ErrorAction SilentlyContinue | Where-Object { $_.PSIsContainer })) {
            if (-not @($candPaths | Where-Object { $_.Equals($child.FullName, $script:cmp) }).Count) {
                Write-Warning "跳过未挂载的孤儿目录 $($child.Name)（非已注册的 git worktree，请人工确认）。"; $script:skipped++
            }
        }
    }

    $procInfo = if ($candidates.Count -gt 0 -and $hasMain) { Get-ActiveProcesses } else { [pscustomobject]@{ Ok = $true; Lines = @() } }
    $heavyRel = @('app\core-rs\target', 'app\desktop-tauri\src-tauri\target', 'app\ui\node_modules', 'app\desktop-tauri\node_modules', '.codex-test-target')
    $removedPaths = [System.Collections.Generic.List[string]]::new()
    $freedBranches = [System.Collections.Generic.List[string]]::new()

    foreach ($wt in $candidates) {
        $wtPath = $wt.Path
        $relPath = [System.IO.Path]::GetRelativePath($script:rootFull, $wtPath)
        $bytes = Get-DirSize $wtPath
        $skipWhy = $null
        $staleLock = $false
        if (-not $hasMain) { $skipWhy = '缺少 main 基准分支' }
        elseif (-not $wt.Branch.StartsWith('refs/heads/')) { $skipWhy = '游离 HEAD（无分支，无法确认 ahead=0）' }
        elseif ($wt.Locked) {
            if (Test-StaleClaudeLock $wt.LockReason) { $staleLock = $true }
            else { $skipWhy = "worktree 处于 locked 状态（$($wt.LockReason)）" }
        }
        if (-not $skipWhy) {
            $ahead = Get-BranchAhead $wt.Branch
            if ($ahead -lt 0) { $skipWhy = '无法计算相对 main 的 ahead 提交数' }
            elseif ($ahead -ne 0) { $skipWhy = "分支 $($wt.Branch.Substring(11)) 领先 main $ahead 个提交（ahead != 0）" }
            elseif (-not $ForceDirtyWorktrees) {
                $st = Invoke-Git @('status', '--porcelain') -WorkDir $wtPath
                if ($st.ExitCode -ne 0) { $skipWhy = '无法读取 worktree 工作区状态' }
                elseif (@($st.Output | Where-Object { $_ }).Count -gt 0) { $skipWhy = '存在未提交更改（可加 -ForceDirtyWorktrees）' }
            }
            if (-not $skipWhy -and -not $procInfo.Ok) { $skipWhy = '无法确认活动进程引用状态' }
            elseif (-not $skipWhy -and (Test-PathReferenced $procInfo.Lines $wtPath $relPath)) { $skipWhy = '被运行中的 claude.exe / cargo.exe / rustc.exe 命令行引用' }
        }
        if ($skipWhy) { Write-Warning "[SKIP] $relPath（$(Format-GiB $bytes)）：$skipWhy"; $script:skipped++; continue }

        $branchShort = $wt.Branch.Substring(11)
        if ($DryRun) {
            $removedPaths.Add($wtPath); $freedBranches.Add($branchShort)
            $script:reclaimed += $bytes; $script:removed++
            $lockNote = if ($staleLock) { '先 unlock 过期锁，' } else { '' }
            Write-Output "  [DRY] 将移除 worktree $relPath（$(Format-GiB $bytes)，分支 $branchShort ahead=0，${lockNote}随后 git worktree remove --force）"
            continue
        }
        if ($staleLock) {
            $ul = Invoke-Git @('worktree', 'unlock', $wtPath)
            if ($ul.ExitCode -ne 0) { $script:failures.Add("git worktree unlock 失败: $relPath"); Write-Warning "git worktree unlock 失败 ($relPath): $($ul.Output -join ' ')"; continue }
            Write-Output "  [OK] 已解除过期锁 $relPath（$($wt.LockReason)）"
        }
        # 先删重型未跟踪子目录（字节已含于 worktree 总量，不重复计数）
        foreach ($subRel in $heavyRel) {
            $subPath = Join-Path $wtPath $subRel
            if (Test-Path -LiteralPath $subPath) { Remove-DirSafe $subPath '预清理 worktree 大体积子目录' -NoByteCount }
        }
        $rm = Invoke-Git @('worktree', 'remove', '--force', $wtPath)
        if ($rm.ExitCode -eq 0 -and -not (Test-Path -LiteralPath $wtPath)) {
            $removedPaths.Add($wtPath); $freedBranches.Add($branchShort)
            $script:reclaimed += $bytes; $script:removed++
            Write-Output "  [OK] 已移除 worktree $relPath（$(Format-GiB $bytes)，分支 $branchShort）"
        } else { $script:failures.Add("git worktree remove 失败: $relPath"); Write-Warning "git worktree remove 失败 ($relPath): $($rm.Output -join ' ')" }
    }

    if (-not $DryRun) {
        $prune = Invoke-Git @('worktree', 'prune')
        if ($prune.ExitCode -ne 0) { Write-Warning "git worktree prune 返回非零: $($prune.Output -join ' ')" } else { Write-Output '  [OK] 已执行 git worktree prune' }
    } else { Write-Output '  [DRY] 将执行 git worktree prune' }

    # worktree-* 分支只经 git branch -d 安全删除，且要求相对 main ahead=0、未被任何 worktree 检出
    $brRes = Invoke-Git @('branch', '--list', 'worktree-*', '--format=%(refname:short)')
    $branchList = if ($brRes.ExitCode -eq 0) { @($brRes.Output | Where-Object { $_ -and $_.Trim() } | ForEach-Object { $_.Trim() }) } else { @() }
    if ($DryRun) {
        $mountKnown = $wl.Ok
        $stillMounted = @($wl.Items | Where-Object { $_.Branch -and $freedBranches -notcontains $_.Branch.Substring(11) } | ForEach-Object { $_.Branch.Substring(11) })
    } else {
        $wlAfter = Get-WorktreeList
        $mountKnown = $wlAfter.Ok
        $stillMounted = @($wlAfter.Items | Where-Object { $_.Branch } | ForEach-Object { $_.Branch.Substring(11) })
    }
    foreach ($b in $branchList) {
        $ahead = if ($hasMain) { Get-BranchAhead "refs/heads/$b" } else { -1 }
        if ($ahead -ne 0) { Write-Warning "[SKIP] 分支 $b（缺少 main、领先 main 或未确认 ahead=0，保留）"; $script:skipped++; continue }
        if (-not $mountKnown -or ($stillMounted -contains $b)) { Write-Warning "[SKIP] 分支 $b（仍被 worktree 检出或状态未知，保留）"; $script:skipped++; continue }
        if ($DryRun) { Write-Output "  [DRY] 将执行 git branch -d $b（安全删除）"; $script:branches++; continue }
        $bd = Invoke-Git @('branch', '-d', $b)
        if ($bd.ExitCode -eq 0) { Write-Output "  [OK] 已删除分支 $b（git branch -d）"; $script:branches++ }
        else { Write-Warning "git branch -d $b 被安全拒绝，保留分支: $($bd.Output -join ' ')"; $script:skipped++ }
    }

    # 若 .claude/worktrees 已空（DryRun 按计划移除后估算），移除该空目录
    if (Test-Path -LiteralPath $wtRoot) {
        $left = @(Get-ChildItem -LiteralPath $wtRoot -Force -ErrorAction SilentlyContinue | Where-Object { $removedPaths -notcontains $_.FullName })
        if ($left.Count -eq 0) { Remove-DirSafe $wtRoot '空的 .claude/worktrees 目录' -NoByteCount }
    }
}

try {
    $freeBefore = Get-FreeSpaceGiB
    $modeText = if ($DryRun) { 'DryRun 预演，不修改任何文件' } else { '实际执行' }
    Write-Output "Whorl 工作区清理（$modeText）"
    Write-Output "仓库根: $RepoRoot"
    Write-Output ("参数: MaxTargetGB={0} ForceTargets={1} KeepData={2} IncludeWorktrees={3} ForceDirtyWorktrees={4}" -f $MaxTargetGB, $ForceTargets, $KeepData, $IncludeWorktrees, $ForceDirtyWorktrees)
    if (-not $IsWindows) { Write-Output '非 Windows 平台：删除使用 Remove-Item -Recurse -Force。' }
    if ($ForceDirtyWorktrees -and -not $IncludeWorktrees) { Write-Output '提示: -ForceDirtyWorktrees 仅在同时指定 -IncludeWorktrees 时生效，本次忽略。' }

    Write-Output "`n== 固定临时产物与目标目录 =="
    $codexCache = Join-Path $RepoRoot '.codex-test-target'
    if (Test-Path -LiteralPath $codexCache) { Remove-DirSafe $codexCache '纯临时测试缓存' } else { Write-Output '  .codex-test-target 不存在，跳过。' }

    # data/.tmp-* 严格只匹配 data 直接子项 .tmp-*，绝不触碰 kernel/profiles/webview/main-store.* 等
    $dataDir = Join-Path $RepoRoot 'data'
    if ($KeepData) { Write-Output '  [SKIP] data/.tmp-*（已指定 -KeepData）'; $script:skipped++ }
    elseif (Test-Path -LiteralPath $dataDir) {
        $tmpItems = @(Get-ChildItem -LiteralPath $dataDir -Force -ErrorAction SilentlyContinue | Where-Object { $_.Name -like '.tmp-*' })
        if ($tmpItems.Count -eq 0) { Write-Output '  data/.tmp-* 无匹配项。' }
        foreach ($it in $tmpItems) { Remove-DirSafe $it.FullName 'data 临时验证配置 (.tmp-*)' }
    } else { Write-Output '  data/ 不存在，跳过 data/.tmp-*。' }

    foreach ($tRel in @('app/core-rs/target', 'app/desktop-tauri/src-tauri/target')) {
        $tPath = Join-Path $RepoRoot $tRel
        if (-not (Test-Path -LiteralPath $tPath)) { Write-Output "  $tRel 不存在，跳过。"; continue }
        $bytes = Get-DirSize $tPath
        if ($ForceTargets -or ($bytes / 1GB) -ge $MaxTargetGB) {
            Remove-DirSafe $tPath $(if ($ForceTargets) { 'ForceTargets 强制清理' } else { "达到阈值 $MaxTargetGB GiB" }) -KnownBytes $bytes
        } else { Write-Output "  [SKIP] $tRel 当前 $(Format-GiB $bytes)，阈值 $MaxTargetGB GiB，保留（-ForceTargets 可强制）。"; $script:skipped++ }
    }

    if ($IncludeWorktrees) { Invoke-WorktreeCleanup }
    else {
        Write-Output "`n== .claude/worktrees 概览（未加 -IncludeWorktrees，不清理） =="
        $wtRoot = Join-Path (Join-Path $RepoRoot '.claude') 'worktrees'
        $wtDirs = if (Test-Path -LiteralPath $wtRoot) { @(Get-ChildItem -LiteralPath $wtRoot -Force -ErrorAction SilentlyContinue | Where-Object { $_.PSIsContainer }) } else { @() }
        if ($wtDirs.Count -gt 0) {
            [int64]$wtBytes = 0; foreach ($d in $wtDirs) { $wtBytes += Get-DirSize $d.FullName }
            Write-Output "  发现 $($wtDirs.Count) 个 .claude/worktrees/* 目录，共 $(Format-GiB $wtBytes)。如需安全清理请追加 -IncludeWorktrees。"
            $script:skipped += $wtDirs.Count
        } else { Write-Output '  .claude/worktrees 下无子目录（如需检查 worktree-* 分支可加 -IncludeWorktrees）。' }
    }

    $freeAfter = Get-FreeSpaceGiB
    $verb = if ($DryRun) { '预计可回收' } else { '已回收' }
    Write-Output "`n================ 清理汇总 ================"
    Write-Output ("{0} : {1}（{2:N0} 字节）" -f $verb, (Format-GiB $script:reclaimed), $script:reclaimed)
    $removedText = if ($DryRun) { '（计划删除）' } else { '（已删除）' }
    Write-Output ("处理项: {0} 个{1}，跳过: {2} 项，worktree-* 分支删除/计划: {3} 个，失败: {4} 项" -f $script:removed, $removedText, $script:skipped, $script:branches, $script:failures.Count)
    if ($null -ne $freeBefore) {
        if ($null -ne $freeAfter -and -not $DryRun) { Write-Output ("磁盘可用空间: 清理前 $freeBefore GiB -> 清理后 $freeAfter GiB（变化 {0:+0.00;-0.00;0.00} GiB）" -f ($freeAfter - $freeBefore)) }
        else { Write-Output "磁盘当前可用空间: $freeBefore GiB" }
    }
    if ($script:failures.Count -gt 0) { Write-Output ('失败明细:' + "`n  - " + ($script:failures -join "`n  - ")); exit 1 }
    exit 0
} catch {
    [Console]::Error.WriteLine("清理脚本发生未预期错误: $($_.Exception.Message)`n$($_.ScriptStackTrace)")
    exit 1
}
