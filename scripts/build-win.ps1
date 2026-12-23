# build-win.ps1 —— 组装 Windows 可分发目录（自带指纹内核，不引第三方打包器）
#
#   .\scripts\build-win.ps1              # 构建 Rust 后端 + 组装目录分发版（默认带指纹内核）
#   .\scripts\build-win.ps1 -Zip         # 另外打包 dist\whorl-win32-x64-<version>.zip + 输出 sha256（含内核）
#   .\scripts\build-win.ps1 -SkipBackendBuild -Zip
#   .\scripts\build-win.ps1 -SkipKernel  # 仅开发用：不复制指纹内核（win-install.ps1 会拒绝安装；不能与 -Zip 同用）
#   .\scripts\build-win.ps1 -Help
#
# Rust 后端构建：cargo build --manifest-path app\core-rs\Cargo.toml --release --bin whorl
#
# 产物：dist\whorl-win32-x64\
#   whorl.exe                 （electron.exe 改名）
#   resources\app\desktop\    （壳源码，main = desktop/src/main.js）
#   resources\app\ui\         （静态前端）
#   resources\app\core\bin\whorl.exe（Rust 后端）
#   resources\vendor\ungoogled-chromium_150.0.7871.186-1.1_windows_x64\（指纹内核，整目录复制）
#   -Zip 追加：dist\whorl-win32-x64-<version>.zip（压缩包内顶层目录 whorl-win32-x64\）
#
# 目录布局必须保持 app/desktop、app/ui、app/core 三级并列（core 在打包产物中是 Rust 后端的运行目录）：main.js 里
# APP_DIR = DESKTOP_DIR/.. 依赖这个形状（UI_DIR=CORE_DIR=APP_DIR/下）。

param(
    [switch]$SkipBackendBuild,
    [switch]$SkipKernel,
    [switch]$Zip,
    [switch]$Help
)

$ErrorActionPreference = "Stop"
if ($Help) {
    foreach ($line in Get-Content -LiteralPath $PSCommandPath) {
        if ($line -notmatch '^#') { break }
        Write-Host ($line -replace '^# ?', '')
    }
    exit 0
}

$Root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$Dist = Join-Path $Root "dist"
$Out = Join-Path $Dist "whorl-win32-x64"
$ElectronDist = Join-Path $Root "probe\npm\node_modules\electron\dist"
# 指纹内核目录名与桌面壳（app/desktop/src/main.js、updater.js）钉死的一致。
$KernelDirName = "ungoogled-chromium_150.0.7871.186-1.1_windows_x64"
$KernelSrc = Join-Path $Root "vendor\$KernelDirName"

if ($Zip -and $SkipKernel) {
    throw "-Zip 必须包含指纹内核，不能与 -SkipKernel 同用"
}
if (-not $SkipKernel) {
    if (-not (Test-Path -LiteralPath $KernelSrc -PathType Container)) {
        throw "找不到指纹内核源目录：$KernelSrc（需要 vendor\$KernelDirName\chrome.exe；先按 SETUP.md 准备 Windows 内核）"
    }
    foreach ($need in @(
            "chrome.exe",
            "chrome.dll",
            "chrome_elf.dll",
            "chrome_100_percent.pak",
            "chrome_200_percent.pak",
            "resources.pak",
            "icudtl.dat",
            "v8_context_snapshot.bin",
            "vk_swiftshader_icd.json",
            "kernel.json"
        )) {
        if (-not (Test-Path -LiteralPath (Join-Path $KernelSrc $need) -PathType Leaf)) {
            throw "指纹内核源不完整：$KernelSrc 缺少 $need（需完整解压 $KernelDirName；不要用 -SkipKernel 产出安装包）"
        }
    }
}

if (-not (Test-Path $ElectronDist)) {
    throw "找不到 Electron dist: $ElectronDist（先 cd probe\npm; npm ci; 再 node node_modules\electron\install.js）"
}

# 1) Rust 后端（cargo build --release --bin whorl）
if (-not $SkipBackendBuild) {
    $rustManifest = Join-Path $Root "app\core-rs\Cargo.toml"
    if (-not (Test-Path -LiteralPath $rustManifest)) { throw "找不到 Rust 工作区: $rustManifest" }
    & cargo build --manifest-path $rustManifest --release --bin whorl
    if ($LASTEXITCODE -ne 0) { throw "cargo build 失败" }
}

if (Test-Path $Out) { Remove-Item -Recurse -Force $Out }
New-Item -ItemType Directory -Force -Path $Out | Out-Null

# 2) Electron 运行时
Copy-Item -Path (Join-Path $ElectronDist "*") -Destination $Out -Recurse -Force
Rename-Item -Path (Join-Path $Out "electron.exe") -NewName "whorl.exe"
$defaultApp = Join-Path $Out "resources\default_app.asar"
if (Test-Path $defaultApp) { Remove-Item -Force $defaultApp }

# 3) 应用（保持 desktop/ui/core 三级并列）
$AppRes = Join-Path $Out "resources\app"
New-Item -ItemType Directory -Force -Path $AppRes | Out-Null

# 壳源码：不带 node_modules（只带 ws 依赖）+ 不带 stub（stub 是开发期占位）
$deskOut = Join-Path $AppRes "desktop"
New-Item -ItemType Directory -Force -Path $deskOut | Out-Null
Copy-Item (Join-Path $Root "app\desktop\src") (Join-Path $deskOut "src") -Recurse -Force
Copy-Item (Join-Path $Root "app\desktop\resources") (Join-Path $deskOut "resources") -Recurse -Force -ErrorAction SilentlyContinue
if (Test-Path (Join-Path $Root "app\desktop\package.json")) {
    Copy-Item (Join-Path $Root "app\desktop\package.json") (Join-Path $deskOut "package.json") -Force
}
$wsSrc = Join-Path $Root "app\desktop\node_modules\ws"
if (Test-Path $wsSrc) {
    $wsOut = Join-Path $deskOut "node_modules\ws"
    New-Item -ItemType Directory -Force -Path $wsOut | Out-Null
    Copy-Item (Join-Path $wsSrc "*") $wsOut -Recurse -Force
}

# 静态前端
Copy-Item (Join-Path $Root "app\ui") (Join-Path $AppRes "ui") -Recurse -Force

# Rust 二进制（构建产物在 app\core-rs\target\release\whorl.exe）
$coreOut = Join-Path $AppRes "core\bin"
New-Item -ItemType Directory -Force -Path $coreOut | Out-Null
$rustBin = Join-Path $Root "app\core-rs\target\release\whorl.exe"
if (-not (Test-Path -LiteralPath $rustBin)) { $rustBin = Join-Path $Root "app\core-rs\target\debug\whorl.exe" }
if (-not (Test-Path -LiteralPath $rustBin)) { throw "找不到 Rust 后端产物：$rustBin（先 cargo build --release --bin whorl）" }
Copy-Item $rustBin (Join-Path $coreOut "whorl.exe") -Force

# 入口 package.json：main 指向 desktop/src/main.js
@'
{
  "name": "whorl",
  "version": "0.1.0",
  "private": true,
  "main": "desktop/src/main.js"
}
'@ | Set-Content -Path (Join-Path $AppRes "package.json") -Encoding UTF8

# 4) 指纹内核：整目录复制到 resources\vendor\<同名目录>
#    桌面壳从 resources\vendor\<内核>\chrome.exe 取内核，Rust kernelpath 也会从后端 exe 向上找到 resources\vendor。
#    不依赖安装后的联网下载；不要只拷 chrome.exe，dll/pak/bin/json 与 locales 等子目录必须一起走。
if (-not $SkipKernel) {
    $vendorOut = Join-Path $Out "resources\vendor"
    New-Item -ItemType Directory -Force -Path $vendorOut | Out-Null
    $KernelDst = Join-Path $vendorOut $KernelDirName
    & robocopy $KernelSrc $KernelDst /MIR /NFL /NDL /NJH /NJS /NP /R:2 /W:2 | Out-Host
    $rc = $LASTEXITCODE
    if ($rc -ge 8) { throw "复制指纹内核失败（robocopy 退出码 $rc）：$KernelSrc -> $KernelDst" }
    $dstChrome = Join-Path $KernelDst "chrome.exe"
    if (-not (Test-Path -LiteralPath $dstChrome -PathType Leaf)) {
        throw "指纹内核复制后缺少 $dstChrome（robocopy 退出码 $rc）"
    }
    $srcFiles = @(Get-ChildItem -LiteralPath $KernelSrc -Recurse -File -Force)
    $dstFiles = @(Get-ChildItem -LiteralPath $KernelDst -Recurse -File -Force)
    $srcBytes = ($srcFiles | Measure-Object Length -Sum).Sum
    $dstBytes = ($dstFiles | Measure-Object Length -Sum).Sum
    if ($srcFiles.Count -ne $dstFiles.Count -or $srcBytes -ne $dstBytes) {
        throw ("指纹内核复制不完整：源 {0} 个文件 / {1} 字节，目标 {2} 个文件 / {3} 字节" -f $srcFiles.Count, $srcBytes, $dstFiles.Count, $dstBytes)
    }
}

Write-Host "built: $Out"
if ($SkipKernel) {
    Write-Host "kernel: skipped (-SkipKernel；不可用于安装或 -Zip)"
} else {
    Write-Host ("kernel: {0} ({1} files)" -f $KernelDst, $dstFiles.Count)
}
Write-Host ("size: {0:N1} MB" -f ((Get-ChildItem -Recurse -File $Out | Measure-Object Length -Sum).Sum / 1MB))
Write-Host "run: $Out\whorl.exe"

if ($Zip) {
    $version = "0.1.0"
    $deskPkg = Join-Path $Out "resources\app\package.json"
    if (Test-Path $deskPkg) {
        try {
            $v = (Get-Content $deskPkg -Raw | ConvertFrom-Json).version
            if ($v) { $version = [string]$v }
        } catch { }
    }
    $zipPath = Join-Path $Dist ("whorl-win32-x64-{0}.zip" -f $version)
    if (Test-Path $zipPath) { Remove-Item -LiteralPath $zipPath -Force }
    Compress-Archive -Path $Out -DestinationPath $zipPath -CompressionLevel Optimal
    # 回读 zip：确认指纹内核确实进包（chrome.exe/chrome.dll 在，且文件数与目录分发版一致）。
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = [IO.Compression.ZipFile]::OpenRead($zipPath)
    try {
        $entries = @($archive.Entries | ForEach-Object { $_.FullName -replace '\\', '/' })
    } finally {
        $archive.Dispose()
    }
    $kernelPrefix = "whorl-win32-x64/resources/vendor/$KernelDirName/"
    foreach ($need in @("chrome.exe", "chrome.dll")) {
        if ($entries -notcontains ($kernelPrefix + $need)) {
            Remove-Item -LiteralPath $zipPath -Force -ErrorAction SilentlyContinue
            throw "zip 未包含指纹内核：缺少 $kernelPrefix$need（$zipPath）"
        }
    }
    $kernelEntries = @($entries | Where-Object { $_.StartsWith($kernelPrefix, [StringComparison]::Ordinal) -and -not $_.EndsWith('/') })
    if ($kernelEntries.Count -ne $dstFiles.Count) {
        Remove-Item -LiteralPath $zipPath -Force -ErrorAction SilentlyContinue
        throw "zip 中指纹内核文件数不符：目录分发版 $($dstFiles.Count) 个，压缩包 $($kernelEntries.Count) 个（$zipPath）"
    }
    $hash = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
    $sizeMB = (Get-Item -LiteralPath $zipPath).Length / 1MB
    Write-Host ("zip kernel: {0} files" -f $kernelEntries.Count)
    Write-Host ("zip: {0} ({1:N1} MB)" -f $zipPath, $sizeMB)
    Write-Host ("sha256: {0}  {1}" -f $hash, (Split-Path -Leaf $zipPath))
}
