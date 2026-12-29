function Invoke-ExeCapture {
    param(
        [string]$FilePath,
        [string[]]$ArgumentList,
        [string]$WorkingDirectory,
        [hashtable]$EnvOverrides = @{},
        [int]$TimeoutSeconds = 0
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
        $waitMs = if ($TimeoutSeconds -gt 0) { $TimeoutSeconds * 1000 } else { -1 }
        if (-not $proc.WaitForExit($waitMs)) {
            if (-not $proc.HasExited) {
                $proc.Kill($true)
                [void]$proc.WaitForExit(5000)
            }
            throw "检测进程超过 ${TimeoutSeconds} 秒，已中止: $FilePath"
        }
        # 子进程可能继承输出管道。超时后不能继续阻塞在 GetResult。
        if ($TimeoutSeconds -gt 0 -and -not [Threading.Tasks.Task]::WaitAll(
            [Threading.Tasks.Task[]]@($outTask, $errTask), 5000)) {
            throw "等待检测进程输出超时: $FilePath"
        }
        $stdout = $outTask.GetAwaiter().GetResult()
        $stderr = $errTask.GetAwaiter().GetResult()
        $exitCode = $proc.ExitCode
    } finally {
        $proc.Dispose()
    }
    return [pscustomobject]@{ ExitCode = $exitCode; StdOut = $stdout; StdErr = $stderr }
}
