#requires -Version 7.0
<#
.SYNOPSIS
    Check prerequisites for, then build (optionally), whorl's patched Chromium kernel.

.DESCRIPTION
    Native Chromium 150.0.7871.186 build driver for Windows x64. No Python scripts
    are authored by whorl; depot_tools' own gclient/autoninja are used when present.
    The shipped vendor\ungoogled-chromium_*-whorl_windows_x64 tree is never touched:
    the build goes to native-build\chromium, and -OutDir packages into a separate
    directory only when explicitly requested.

.EXAMPLE
    pwsh -NoProfile -File scripts\build-whorl-kernel.ps1 -Help
    pwsh -NoProfile -File scripts\build-whorl-kernel.ps1 -CheckOnly
    pwsh -NoProfile -File scripts\build-whorl-kernel.ps1 -Root C:\path\to\whorl
#>
[CmdletBinding()]
param(
    [switch]$Help,
    [switch]$CheckOnly,
    [string]$Root = '',
    [int]$Jobs = 0,
    [switch]$FetchOnly,
    [string]$OutDir = ''
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$script:ChromiumVersion = '150.0.7871.186'
$script:ChromiumCommit = '0fcdce5f4fdec8d442d7df760cb541f1ca6e446d'
$script:MinFreeDiskGB = 150.0
$script:DepotToolsUrl = 'https://chromium.googlesource.com/chromium/tools/depot_tools.git'

function Write-Usage {
    Write-Host @'
build-whorl-kernel.ps1 — build whorl's patched Chromium kernel (Windows x64)

USAGE
  pwsh -NoProfile -File scripts\build-whorl-kernel.ps1 [-Root <repo>] [-CheckOnly]
  pwsh -NoProfile -File scripts\build-whorl-kernel.ps1 [-Root <repo>] [-FetchOnly]
  pwsh -NoProfile -File scripts\build-whorl-kernel.ps1 [-Root <repo>] [-Jobs <N>] [-OutDir <dir>]
  pwsh -NoProfile -File scripts\build-whorl-kernel.ps1 -Help

PARAMETERS
  -Help        Show this text and exit.
  -CheckOnly   Print a PASS/WARN/FAIL prerequisite table and run the offline verifier.
               Exits non-zero only when a hard prerequisite is missing: free disk,
               git, native\series/patches, or the pinned version constants.
  -Root <dir>  whorl repo root (default: parent of this script's directory).
  -FetchOnly   Fetch pinned upstream preimages (native\verify-patches.mjs --fetch)
               and verify the series, then stop before gclient/gn/ninja.
  -Jobs <N>    Parallel autoninja jobs. 0 (default) uses autoninja's own default.
  -OutDir <d>  Also package the built Release files to
               <d>\ungoogled-chromium_150.0.7871.186-whorl_windows_x64.
               Default: do not package. vendor\ is never written.

REAL BUILD (in order; each step skips work already present)
  1. Verify free disk (>= 150 GB on the target drive), git, and the patch series.
  2. Ensure depot_tools at <root>\.tmp\depot_tools (git clone if absent); prepend it
     to PATH for this process; DEPOT_TOOLS_WIN_TOOLCHAIN=0.
  3. Write <root>\native-build\chromium\.gclient pinned to tag 150.0.7871.186 and run
     gclient sync --no-history --shallow --revision src@150.0.7871.186; verify HEAD
     is 0fcdce5f4fdec8d442d7df760cb541f1ca6e446d (fetch tag if not).
  4. Apply native\patches in native\series order with git apply in native-build\chromium\src,
     skipping patches already applied (reverse --check).
  5. gn gen out\Release with the official x64 args; autoninja -C out\Release chrome.
  6. Locate out\Release\chrome.exe and print its path.

DISK / TIME
  >= 150 GB free on the build drive; expect hours of wall time for the first build.
'@
}

function Resolve-WhorlRoot {
    param([string]$Given)
    if (-not [string]::IsNullOrWhiteSpace($Given)) { return [IO.Path]::GetFullPath($Given) }
    $scriptDir = Split-Path -Parent $PSCommandPath
    return [IO.Path]::GetFullPath((Join-Path $scriptDir '..'))
}

function Get-FreeGB {
    param([string]$PathForDrive)
    $full = [IO.Path]::GetFullPath($PathForDrive)
    $driveName = $full.Substring(0, 1)
    $drive = Get-PSDrive -PSProvider FileSystem -Name $driveName -ErrorAction SilentlyContinue
    if (-not $drive -or $null -eq $drive.Free) { return -1.0 }
    return [math]::Round([double]$drive.Free / 1GB, 2)
}

function Find-VsWhere {
    $candidates = @()
    if (${env:ProgramFiles(x86)}) { $candidates += (Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe') }
    if ($env:ProgramFiles) { $candidates += (Join-Path $env:ProgramFiles 'Microsoft Visual Studio\Installer\vswhere.exe') }
    $cmd = Get-Command vswhere.exe -ErrorAction SilentlyContinue
    if ($cmd) { $candidates += $cmd.Source }
    foreach ($c in $candidates) { if ($c -and (Test-Path -LiteralPath $c)) { return $c } }
    return $null
}

function Get-VsInstallation {
    $vswhere = Find-VsWhere
    if (-not $vswhere) { return $null }
    $lines = @(& $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath 2>$null)
    if ($LASTEXITCODE -ne 0 -or $lines.Count -eq 0) { return $null }
    $path = ($lines | Select-Object -First 1).ToString().Trim()
    if (-not $path) { return $null }
    return $path
}

function Resolve-DepotTools {
    param([string]$RootDir, [bool]$CloneIfMissing)
    $local = Join-Path $RootDir '.tmp\depot_tools'
    foreach ($n in @('gclient.bat', 'gclient')) {
        $cmd = Get-Command $n -ErrorAction SilentlyContinue
        if ($cmd) {
            $dir = Split-Path -Parent $cmd.Source
            if ((Split-Path -Leaf $dir) -eq 'depot_tools') { return @{ Dir = $dir; Source = 'PATH' } }
        }
    }
    if (Test-Path -LiteralPath (Join-Path $local 'gclient.bat')) { return @{ Dir = $local; Source = 'local clone' } }
    if ($CloneIfMissing) {
        $parent = Split-Path -Parent $local
        if (-not (Test-Path -LiteralPath $parent)) { New-Item -ItemType Directory -Force -Path $parent | Out-Null }
        Write-Host "[depot_tools] cloning $script:DepotToolsUrl -> $local"
        & git clone --depth 1 $script:DepotToolsUrl $local
        if ($LASTEXITCODE -ne 0) { throw "git clone depot_tools failed (exit $LASTEXITCODE)" }
        if (-not (Test-Path -LiteralPath (Join-Path $local 'gclient.bat'))) { throw "depot_tools checkout incomplete: gclient.bat missing at $local" }
        return @{ Dir = $local; Source = 'cloned' }
    }
    return @{ Dir = $null; Source = 'missing'; Expected = $local }
}

function Get-VsCheckRow {
    $vs = Get-VsInstallation
    if (-not $vs) {
        return @{ State = 'WARN'; Detail = 'VS 2022 Build Tools with MSVC x64 + Windows SDK not found via vswhere; re-checked before a real build' }
    }
    $sdkInclude = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\Include'
    $sdkVersions = @()
    if (Test-Path -LiteralPath $sdkInclude) {
        $sdkVersions = @(Get-ChildItem -LiteralPath $sdkInclude -Directory -ErrorAction SilentlyContinue | Where-Object { $_.Name -match '^10\.\d+' } | Sort-Object Name -Descending | Select-Object -ExpandProperty Name)
    }
    if ($sdkVersions.Count -eq 0) {
        return @{ State = 'WARN'; Detail = ("MSVC x64 at {0}; Windows SDK not found under {1} (install Windows 11 SDK 10.0.26100+)" -f $vs, $sdkInclude) }
    }
    return @{ State = 'PASS'; Detail = ("{0}; MSVC x64 (VC.Tools.x86.x64); Windows SDK {1}" -f $vs, ($sdkVersions -join ', ')) }
}

function Get-CheckRows {
    param([string]$RootDir)
    $rows = [System.Collections.Generic.List[object]]::new()
    $add = { param($Area, $State, $Detail) $rows.Add([pscustomobject]@{ Area = $Area; State = $State; Detail = $Detail }) }

    $freeGB = Get-FreeGB -PathForDrive $RootDir
    $driveName = ([IO.Path]::GetPathRoot([IO.Path]::GetFullPath($RootDir))).TrimEnd('\')
    $buildRoot = Join-Path $RootDir 'native-build\chromium'
    if ($freeGB -ge $script:MinFreeDiskGB) {
        & $add "disk ($driveName)" 'PASS' ("{0:N2} GB free; need >= {1} GB (build at {2})" -f $freeGB, $script:MinFreeDiskGB, $buildRoot)
    } else {
        & $add "disk ($driveName)" 'FAIL' ("{0:N2} GB free; need >= {1} GB on {2}" -f $freeGB, $script:MinFreeDiskGB, $driveName)
    }

    $gitCmd = Get-Command git -ErrorAction SilentlyContinue
    if ($gitCmd) {
        $gv = @(& git --version 2>$null)
        & $add 'git' 'PASS' ("{0} ({1})" -f ($gv | Select-Object -First 1), $gitCmd.Source)
    } else {
        & $add 'git' 'FAIL' 'git.exe not on PATH'
    }

    $dt = Resolve-DepotTools -RootDir $RootDir -CloneIfMissing $false
    if ($dt.Dir) {
        $py = Join-Path $dt.Dir 'python3.bat'
        if (Test-Path -LiteralPath $py) {
            & $add 'depot_tools' 'PASS' ("{0} ({1}); python3.bat present" -f $dt.Dir, $dt.Source)
        } else {
            & $add 'depot_tools' 'WARN' ("{0} ({1}); all tools not fetched yet — run `gclient.bat`/bootstrap before a real build" -f $dt.Dir, $dt.Source)
        }
    } else {
        & $add 'depot_tools' 'WARN' ("not on PATH or at {0}; a real build will git clone {1}" -f $dt.Expected, $script:DepotToolsUrl)
    }

    $vsRow = Get-VsCheckRow
    & $add 'Visual Studio' $vsRow.State $vsRow.Detail

    if ($dt.Dir -and (Test-Path -LiteralPath (Join-Path $dt.Dir 'python3.bat'))) {
        & $add 'python3' 'PASS' ("{0} (from depot_tools)" -f (Join-Path $dt.Dir 'python3.bat'))
    } elseif ($dt.Dir) {
        & $add 'python3' 'WARN' ("python3.bat not fetched yet under {0}; depot_tools fetches its own python3 on first run" -f $dt.Dir)
    } else {
        & $add 'python3' 'WARN' 'depot_tools not present yet; its bundled python3 is fetched with depot_tools'
    }

    if ($script:ChromiumVersion -eq '150.0.7871.186' -and $script:ChromiumCommit -eq '0fcdce5f4fdec8d442d7df760cb541f1ca6e446d') {
        & $add 'pinned version' 'PASS' ("Chromium {0}; commit {1}" -f $script:ChromiumVersion, $script:ChromiumCommit)
    } else {
        & $add 'pinned version' 'FAIL' 'version/commit constants drifted from the pinned 150.0.7871.186 baseline'
    }

    $seriesPath = Join-Path $RootDir 'native\series'
    if (Test-Path -LiteralPath $seriesPath) {
        $names = @(Get-Content -LiteralPath $seriesPath | ForEach-Object { $_.Trim() } | Where-Object { $_ -and -not $_.StartsWith('#') })
        $missing = @(); $present = 0; $bytes = 0
        foreach ($n in $names) {
            $p = Join-Path $RootDir ('native\patches\' + $n)
            if (Test-Path -LiteralPath $p) { $present++; $bytes += (Get-Item -LiteralPath $p).Length } else { $missing += $n }
        }
        if ($names.Count -gt 0 -and $missing.Count -eq 0) {
            & $add 'native patches' 'PASS' ("{0} patches listed in native\series, all present, {1:N0} bytes total" -f $present, $bytes)
        } elseif ($names.Count -eq 0) {
            & $add 'native patches' 'FAIL' 'native\series is empty'
        } else {
            & $add 'native patches' 'FAIL' ("missing from native\patches: {0}" -f ($missing -join ', '))
        }
    } else {
        & $add 'native patches' 'FAIL' ("{0} not found" -f $seriesPath)
    }

    if (Test-Path -LiteralPath (Join-Path $RootDir 'native\verify-patches.mjs')) {
        & $add 'verifier' 'PASS' (Join-Path $RootDir 'native\verify-patches.mjs')
    } else {
        & $add 'verifier' 'WARN' 'native\verify-patches.mjs missing'
    }

    return @{ Rows = $rows; FreeGB = $freeGB }
}

function Write-RowsTable {
    param($Rows, [int]$DetailWidth = 90)
    $wArea = [math]::Max(16, (($Rows | ForEach-Object { $_.Area.Length } | Measure-Object -Maximum).Maximum))
    Write-Host ("{0}  {1}  {2}" -f 'check'.PadRight($wArea), 'state', 'detail')
    Write-Host ("{0}  {1}  {2}" -f ('-' * $wArea), '-----', ('-' * $DetailWidth))
    foreach ($r in $Rows) { Write-Host ("{0}  {1}  {2}" -f $r.Area.PadRight($wArea), $r.State.PadRight(5), $r.Detail) }
}

function Invoke-RealBuild {
    param([string]$RootDir, [int]$JobCount, [switch]$OnlyFetch, [string]$OutputDir)

    $check = Get-CheckRows -RootDir $RootDir
    $hardFail = @($check.Rows | Where-Object { $_.State -eq 'FAIL' })
    if ($hardFail.Count -gt 0) {
        Write-RowsTable -Rows $check.Rows
        throw 'hard prerequisite check failed (disk >= 150 GB, git, pinned version, native patches); nothing was changed'
    }

    $env:GIT_TERMINAL_PROMPT = '0'
    $workRoot = Join-Path $RootDir 'native-build'
    $chromiumRoot = Join-Path $workRoot 'chromium'
    $srcDir = Join-Path $chromiumRoot 'src'

    if ($OnlyFetch) {
        Write-Host "[fetch] node native\verify-patches.mjs --fetch (cache: $RootDir\.tmp\whorl-native-base)"
        & node (Join-Path $RootDir 'native\verify-patches.mjs') --fetch
        if ($LASTEXITCODE -ne 0) { throw "pinned upstream fetch/verify failed (exit $LASTEXITCODE)" }
        Write-Host '[fetch] pinned preimages fetched and series verified (-FetchOnly stops here)'
        return
    }

    $vsRow = Get-VsCheckRow
    if ($vsRow.State -ne 'PASS') { throw ("Visual Studio prerequisites missing before build: " + $vsRow.Detail) }

    $dt = Resolve-DepotTools -RootDir $RootDir -CloneIfMissing $true
    $env:PATH = "$($dt.Dir);$env:PATH"
    $env:DEPOT_TOOLS_WIN_TOOLCHAIN = '0'
    $pyBatch = Join-Path $dt.Dir 'python3.bat'
    if (-not (Test-Path -LiteralPath $pyBatch)) {
        $bootstrap = Join-Path $dt.Dir 'bootstrap\bootstrap_win_tools.py'
        if (Test-Path -LiteralPath $bootstrap) {
            Write-Host '[depot_tools] bootstrapping bundled python3'
            Push-Location $dt.Dir
            try {
                & cmd /c "bootstrap\bootstrap_win_tools.py"
                if ($LASTEXITCODE -ne 0) { throw "depot_tools bootstrap failed (exit $LASTEXITCODE)" }
            } finally { Pop-Location }
        }
    }
    if (-not (Test-Path -LiteralPath $pyBatch)) { throw "depot_tools python3.bat missing after bootstrap: $pyBatch" }
    Write-Host "[depot_tools] using $($dt.Dir)"

    $versionFile = Join-Path $chromiumRoot 'WHORL_PINNED_VERSION'
    New-Item -ItemType Directory -Force -Path $chromiumRoot | Out-Null
    $havePinned = (Test-Path -LiteralPath $versionFile) -and ((Get-Content -Raw -LiteralPath $versionFile).Trim() -eq $script:ChromiumVersion)
    $gclientFile = Join-Path $chromiumRoot '.gclient'

    if (-not $havePinned) {
        # Offline bootstrap of the pinned preimage subset (also proves the series applies).
        & node (Join-Path $RootDir 'native\verify-patches.mjs') --fetch
        if ($LASTEXITCODE -ne 0) { throw "pinned upstream fetch/verify failed (exit $LASTEXITCODE)" }

        $gclientText = @"
solutions = [
  {
    "name": "src",
    "url": "https://chromium.googlesource.com/chromium/src.git@refs/tags/$script:ChromiumVersion",
    "managed": False,
    "custom_deps": {},
    "custom_vars": {},
    "safesync_url": "",
  },
]
"@
        if (-not (Test-Path -LiteralPath $gclientFile) -or ((Get-Content -Raw -LiteralPath $gclientFile) -notmatch [regex]::Escape($script:ChromiumVersion))) {
            Set-Content -LiteralPath $gclientFile -Value $gclientText -Encoding utf8NoBOM
            Write-Host "[gclient] wrote $gclientFile (Chromium $script:ChromiumVersion)"
        } else {
            Write-Host "[gclient] $gclientFile already pinned; skipping write"
        }

        Push-Location $chromiumRoot
        try {
            if (-not (Test-Path -LiteralPath (Join-Path $srcDir '.git'))) {
                Write-Host "[gclient] first sync of Chromium $script:ChromiumVersion — downloads tens of GB; expect a long wait"
                & gclient.bat sync --no-history --shallow --revision "src@$script:ChromiumVersion" --with_tags
            } else {
                Write-Host '[gclient] src\.git exists; syncing pinned revision (no-op when already current)'
                & gclient.bat sync --no-history --shallow --revision "src@$script:ChromiumVersion"
            }
            if ($LASTEXITCODE -ne 0) { throw "gclient sync failed (exit $LASTEXITCODE)" }
        } finally { Pop-Location }

        $actualRev = @(& git -C $srcDir rev-parse HEAD 2>$null) | Select-Object -First 1
        if (-not $actualRev) { throw "src\.git missing HEAD after gclient sync ($srcDir)" }
        if (-not $actualRev.Trim().StartsWith('0fcdce5f4fdec8d442d7df760cb541f1ca6e446d')) {
            Write-Host "[gclient] WARN: src HEAD is $actualRev, expected $script:ChromiumCommit; checking out pinned tag"
            & git -C $srcDir fetch --depth 1 origin "refs/tags/$script:ChromiumVersion"
            if ($LASTEXITCODE -ne 0) { throw "git fetch pinned tag failed (exit $LASTEXITCODE)" }
            & git -C $srcDir checkout --detach FETCH_HEAD
            if ($LASTEXITCODE -ne 0) { throw "git checkout pinned tag failed (exit $LASTEXITCODE)" }
        }
        Set-Content -LiteralPath $versionFile -Value $script:ChromiumVersion -Encoding utf8NoBOM
    } else {
        Write-Host "[gclient] $versionFile says $script:ChromiumVersion already synced; skipping gclient sync"
    }

    if (-not (Test-Path -LiteralPath (Join-Path $srcDir 'BUILD.gn'))) { throw "Chromium source missing: $srcDir\BUILD.gn not found" }

    $seriesPath = Join-Path $RootDir 'native\series'
    $names = @(Get-Content -LiteralPath $seriesPath | ForEach-Object { $_.Trim() } | Where-Object { $_ -and -not $_.StartsWith('#') })
    $appliedCount = 0
    foreach ($n in $names) {
        $p = Join-Path $RootDir ('native\patches\' + $n)
        $ErrorActionPreference = 'Continue'
        & git -C $srcDir apply --reverse --check $p 2>$null
        $reverseExit = $LASTEXITCODE
        $ErrorActionPreference = 'Stop'
        if ($reverseExit -eq 0) { Write-Host "[patch] already applied, skipping: $n"; continue }
        & git -C $srcDir apply --check $p
        if ($LASTEXITCODE -ne 0) { throw "patch does not apply cleanly: $n (upstream mismatch or partial state). Run node native\verify-patches.mjs --tree <pinned-tree> to diagnose." }
        & git -C $srcDir apply --whitespace=nowarn $p
        if ($LASTEXITCODE -ne 0) { throw "git apply failed: $n (exit $LASTEXITCODE)" }
        $appliedCount++
        Write-Host "[patch] applied: $n"
    }
    Write-Host "[patch] cumulative state: $appliedCount newly applied, $($names.Count) total in series"

    $outRelease = Join-Path $srcDir 'out\Release'
    $argsFile = Join-Path $outRelease 'args.gn'
    if (-not (Test-Path -LiteralPath $argsFile)) {
        $argsLine = 'is_debug=false is_component_build=false symbol_level=0 blink_symbol_level=0 target_cpu="x64" is_official_build=true enable_nacl=false treat_warnings_as_errors=false'
        & gn.bat gen $outRelease "--args=$argsLine"
        if ($LASTEXITCODE -ne 0) { throw "gn gen failed (exit $LASTEXITCODE)" }
    } else {
        Write-Host "[gn] $argsFile exists; skipping gn gen"
    }

    $ninjaArgs = @('-C', $outRelease, 'chrome')
    if ($JobCount -gt 0) { $ninjaArgs = @('-j', "$JobCount") + $ninjaArgs }
    Write-Host "[ninja] autoninja $($ninjaArgs -join ' ')"
    & autoninja.bat @ninjaArgs
    if ($LASTEXITCODE -ne 0) { throw "autoninja failed (exit $LASTEXITCODE)" }

    $chromeExe = Join-Path $outRelease 'chrome.exe'
    if (-not (Test-Path -LiteralPath $chromeExe)) { throw "build reported success but $chromeExe not found" }
    Write-Host "[result] chrome.exe: $chromeExe"

    if (-not [string]::IsNullOrWhiteSpace($OutputDir)) {
        $pkgName = "ungoogled-chromium_$script:ChromiumVersion-whorl_windows_x64"
        $dest = Join-Path ([IO.Path]::GetFullPath($OutputDir)) $pkgName
        New-Item -ItemType Directory -Force -Path $dest | Out-Null
        Write-Host "[package] copying built Release output to $dest"
        $copyItems = @('chrome.exe', 'chrome.dll', 'chrome_elf.dll', 'd3dcompiler_47.dll', 'libEGL.dll', 'libGLESv2.dll', 'resources.pak', 'chrome_100_percent.pak', 'chrome_200_percent.pak', 'icudtl.dat', 'v8_context_snapshot.bin', 'vk_swiftshader.dll', 'vk_swiftshader_icd.json')
        foreach ($item in $copyItems) {
            $s = Join-Path $outRelease $item
            if (Test-Path -LiteralPath $s) { Copy-Item -LiteralPath $s -Destination (Join-Path $dest $item) -Force }
        }
        foreach ($dir in @('locales', 'resources')) {
            $sd = Join-Path $outRelease $dir
            if (Test-Path -LiteralPath $sd) { Copy-Item -LiteralPath $sd -Destination (Join-Path $dest $dir) -Recurse -Force }
        }
        Write-Host "[package] packaged: $dest"
    }
}

if ($Help) { Write-Usage; exit 0 }

try {
    $repoRoot = Resolve-WhorlRoot -Given $Root
    if (-not (Test-Path -LiteralPath $repoRoot)) { throw "repo root not found: $repoRoot" }
    if ($CheckOnly) {
        $check = Get-CheckRows -RootDir $repoRoot
        Write-RowsTable -Rows $check.Rows
        $pinnedTree = Join-Path $repoRoot '.tmp\whorl-native-tree'
        $nodeCmd = Get-Command node -ErrorAction SilentlyContinue
        if ($nodeCmd -and (Test-Path -LiteralPath (Join-Path $repoRoot 'native\verify-patches.mjs')) -and (Test-Path -LiteralPath $pinnedTree)) {
            Write-Host "`n[verify] node native\verify-patches.mjs --tree $pinnedTree"
            $verifyOut = @(& node (Join-Path $repoRoot 'native\verify-patches.mjs') --tree $pinnedTree 2>&1 | ForEach-Object { $_.ToString() })
            $verifyExit = $LASTEXITCODE
            $verifyOut | Where-Object { $_ -match '^(RESULT:|\d+/\d+ patches OK)' } | ForEach-Object { Write-Host $_ }
            if ($verifyExit -ne 0) { Write-Warning 'apply verification did not pass; inspect node native\verify-patches.mjs output' }
        } else {
            Write-Host "`n[verify] skipped (needs node and a pinned tree at $pinnedTree; run node native\verify-patches.mjs --fetch once to create it)"
        }
        $failCount = @($check.Rows | Where-Object { $_.State -eq 'FAIL' }).Count
        $warnCount = @($check.Rows | Where-Object { $_.State -eq 'WARN' }).Count
        Write-Host ("`nprerequisites: {0} PASS, {1} WARN, {2} FAIL (free on target drive: {3:N2} GB; need >= {4:N1} GB)" -f ($check.Rows.Count - $failCount - $warnCount), $warnCount, $failCount, $check.FreeGB, $script:MinFreeDiskGB)
        if ($failCount -eq 0) { Write-Host 'result: READY — hard prerequisites satisfied; -CheckOnly does not fetch or build'; exit 0 }
        Write-Host 'result: NOT READY — fix the FAIL rows above'; exit 1
    }
    Invoke-RealBuild -RootDir $repoRoot -JobCount $Jobs -OnlyFetch:$FetchOnly -OutputDir $OutDir
    exit 0
} catch {
    Write-Error ("build-whorl-kernel.ps1: " + $_.Exception.Message)
    exit 1
}
