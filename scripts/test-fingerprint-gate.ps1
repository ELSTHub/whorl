#requires -Version 7.0
# 使用本地报告替身运行真实 L2 脚本，不启动浏览器或访问外站。
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
$root = Join-Path ([IO.Path]::GetTempPath()) ("whorl-gate-test-" + [guid]::NewGuid())
[void][IO.Directory]::CreateDirectory($root)
try {
    $gate = Join-Path $root 'verify-fingerprint-gate.ps1'
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'verify-fingerprint-gate.ps1') -Destination $gate
    @'
param([switch]$Auto, [string]$Out)
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'report.json') -Destination $Out
'@ | Set-Content -LiteralPath (Join-Path $root 'detectprobe-baseline.ps1')

    $green = @{ site = 'sannysoft'; items = @(@{ id = 'sannysoft.result'; ok = $true }) }
    $red = @{ site = 'sannysoft'; items = @(@{ id = 'sannysoft.result'; ok = $false; detail = 'failed' }) }
    $offline = 'unreachable: navigation_failed: creepjs: timeout'
    $cases = @(
        @{ name = 'green'; sites = @($green); errors = @(); exit = 0 }
        @{ name = 'partial'; sites = @($green); errors = @($offline); exit = 0 }
        @{ name = 'offline'; sites = @(); errors = @($offline); exit = 1 }
        @{ name = 'empty'; sites = @(@{ site = 'empty'; items = @() }); errors = @(); exit = 1 }
        @{ name = 'legacy'; sites = @($green); errors = @('unreachable: creepjs: timeout'); exit = 1 }
        @{ name = 'script'; sites = @($green); errors = @('creepjs: script error'); exit = 1 }
        @{ name = 'red'; sites = @($red); errors = @($offline); exit = 1 }
    )
    foreach ($case in $cases) {
        $case | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $root 'report.json')
        $result = & pwsh -NoProfile -File $gate -Mode l2 -OutDir (Join-Path $root $case.name) 2>&1
        if ($LASTEXITCODE -ne $case.exit) { throw "$($case.name) exit=$LASTEXITCODE $result" }
        Write-Output "PASS $($case.name)"
    }
} finally {
    if ([IO.Path]::GetDirectoryName($root) -eq [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetTempPath()) -and
        [IO.Path]::GetFileName($root) -match '^whorl-gate-test-[0-9a-f-]{36}$') {
        Remove-Item -LiteralPath $root -Recurse -Force
    }
}
