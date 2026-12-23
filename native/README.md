# whorl native kernel patches

Renderer-side native patches for Chromium/Blink, authored against a pinned upstream subset and exported with `git format-patch`. They are opt-in command-line switches; with no `--whorl-patch-*` flags the code paths fall through to stock Blink.

## Status

| | |
|---|---|
| Series | 6 patches, `native/series`, 55,992 bytes total |
| Upstream pin | Chromium tag `150.0.7871.186` |
| Upstream commit | `0fcdce5f4fdec8d442d7df760cb541f1ca6e446d` (from `git ls-remote https://chromium.googlesource.com/chromium/src refs/tags/150.0.7871.186`) |
| Local baseline commit | `2d09af9b45d6061551ce9c24691a76071f682cef` — scratch tree `.tmp/whorl-native-tree`, not in this repo's history |
| Apply check | authored + `git apply --check` verified cumulatively against the pinned upstream tree; **NOT compiled** |
| Shipped kernel | `vendor/ungoogled-chromium_150.0.7871.186-1.1_windows_x64` is **unpatched**; no native Chromium binary artifact exists in this repo |

Nothing in this directory changes the vendor checkout or the Rust kernel. A real build requires the full Chromium sync and Ninja toolchain (see Build).

## Switch contract (as implemented in `whorl_fingerprint.h` / `.cc`, patch 0001)

Every capability is opt-in. `--whorl-patch-enable=<comma-separated capabilities>` must name it **and** its value switch must carry a valid policy-1 value. Capability names: `pixel`, `offline-audio`, `analyser`, `media-devices`, `screen`. Malformed, missing, or policy-0 values leave stock behavior untouched. Specs are parsed once per process (`GetPixelSpec`, `GetOfflineAudioSpec`, `GetAnalyserSpec`, `GetMediaDevicesSpec`, `GetScreenSpec`).

| CLI switch (with leading `--`) | Capability | Value grammar |
|---|---|---|
| `--whorl-patch-enable` | gate for all | comma-separated list, tokens trimmed |
| `--whorl-patch-pixel` | `pixel` | `1:<64 hex>` (32-byte key; policy 0 valid syntax, inactive) |
| `--whorl-patch-offline-audio` | `offline-audio` | `1:<64 hex>` |
| `--whorl-patch-analyser` | `analyser` | `1:<64 hex>` |
| `--whorl-patch-media-devices` | `media-devices` | `1:<speakers 0-8>,<microphones 0-8>,<cameras 0-8>,<32 hex key>` |
| `--whorl-patch-screen` | `screen` | `1:<width>,<height>,<avail_width>,<avail_height>,<avail_left>,<avail_top>,<color_depth>,<is_extended 0\|1>`; all unsigned decimal; `1<=width,height<=65536`, `1<=avail_width<=width`, `1<=avail_height<=height`, `avail_left<=width-avail_width`, `avail_top<=height-avail_height`, `1<=color_depth<=64`, `is_extended<=1` |

All six switches are propagated from browser to renderer in `RenderProcessHostImpl::PropagateBrowserCommandLineToRenderer` (`content/browser/renderer_host/render_process_host_impl.cc`, `kSwitchNames[]`). Switch names are constants in `third_party/blink/renderer/platform/whorl/whorl_fingerprint.h` (`kEnableSwitch`, `kPixelSwitch`, `kOfflineAudioSwitch`, `kAnalyserSwitch`, `kMediaDevicesSwitch`, `kScreenSwitch`) and are defined only in this patch series — not in the shipped vendor binary. The browser launcher must pass them through to the patched `chrome.exe`; the existing Rust side `app/core-rs/crates/whorl-kernel/src/args.rs` only emits the older `--fingerprint*` names (observed, read-only) and does not yet emit `--whorl-patch-*`.

## Capability table

| Patch | Capability | Hook files / symbols | Effective observable |
|---|---|---|---|
| 0001 Implement the whorl native fingerprint data channel | data channel + gate | `whorl_fingerprint.{h,cc}` (new); `render_process_host_impl.cc::PropagateBrowserCommandLineToRenderer`; `platform/BUILD.gn` (`//crypto` dep, `sources += whorl/...`) | Parses specs; `ApplyPixelProjection`, `MakeProjectedPixelCopy`, `ApplyOfflineAudio`, `ApplyAnalyserAudio`, `DeriveMediaDeviceId` |
| 0002 Project offline audio samples before completion delivery | `offline-audio` | `OfflineAudioContext::FireCompletionEvent` (`offline_audio_context.cc`) | `AudioBuffer` channel float samples delivered to `oncomplete`/promise are LSB-projected in place before dispatch |
| 0003 Project native AnalyserNode float readbacks | `analyser` | `RealtimeAnalyser::GetFloatFrequencyData`, `GetFloatTimeDomainData` (`realtime_analyser.cc`) | `AnalyserNode.getFloatFrequencyData/getFloatTimeDomainData` output projected; FFT size bound into nonce; byte readbacks stock |
| 0004 Substitute a native media-device topology | `media-devices` | `MediaDevices::DevicesEnumerated` (`media_devices.cc`) | `enumerateDevices()` returns synthesized counts/labels and deterministic HMAC-SHA256 device/group IDs |
| 0005 Apply RGB readback projection to canvas and WebGL pixels | `pixel` | `BaseRenderingContext2D::getImageDataInternal` (`base_rendering_context_2d.cc`); `CanvasAsyncBlobCreator::CanvasAsyncBlobCreator` (`canvas_async_blob_creator.cc`); `ImageDataBuffer::ToDataURL` (`image_data_buffer.cc`); `WebGLRenderingContextBase::ReadPixelsHelper` (`webgl_rendering_context_base.cc`) — plus `MakeProjectedPixelCopy` in `whorl_fingerprint.cc` | See readback coverage below |
| 0006 Project Screen getters from a native command-line profile | `screen` | `Screen::width`, `height`, `availWidth`, `availHeight`, `availLeft`, `availTop`, `colorDepth` (so `pixelDepth`), `isExtended` (`core/frame/screen.cc`); `ParseScreenSpec`, `GetScreenSpec` (`whorl_fingerprint.cc`) | `screen.*` values come from the profile for live windows |

### 0005 readback coverage detail

All pixel hooks read `GetPixelSpec()` and leave snapshots/backing stores untouched.

| Surface | Hook | Notes |
|---|---|---|
| Canvas2D `getImageData` | `getImageDataInternal`, after the successful copy into `ImageData` and before return | projects the returned `ImageData` pixmap at `(sx, sy)`; the canvas snapshot is not written |
| `HTMLCanvasElement.toBlob` | `CanvasAsyncBlobCreator` constructor, after `peekPixels(&src_data_)` | swaps `skia_image_`/`src_data_` to a private projected raster (idle/worker/in-thread encoders all consume `src_data_`) |
| `OffscreenCanvas.convertToBlob` | same `CanvasAsyncBlobCreator` constructor | both HTML and Offscreen entry points construct this object |
| `HTMLCanvasElement.toDataURL` | `ImageDataBuffer::ToDataURL` (PNG/JPEG/WebP) | encodes a private projected raster; original `ImageDataBuffer::pixmap_` untouched; on allocation failure falls back to the stock pixmap |
| WebGL `readPixels` (WebGL1 + WebGL2 ArrayBufferView overloads) | `WebGLRenderingContextBase::ReadPixelsHelper`, after `ContextGL()->ReadPixels(...)` | projects client buffer only when `format==GL_RGBA && type==GL_UNSIGNED_BYTE`, `width>0`, `height>0`, `pack_row_length==0`, `pack_skip_pixels==0`, `pack_skip_rows==0`, `pack_alignment` in {1,2,4,8}; origin `(x, y)`; other formats/types/pack layouts and `PIXEL_PACK_BUFFER` (WebGL2 buffer-offset overload) stay stock |

`MakeProjectedPixelCopy(const SkPixmap& source, const PixelSpec& spec)` accepts RGBA8888/BGRA8888 with premultiplied, unpremultiplied, or opaque alpha; unpremultiplies premultiplied sources in the private copy via `SkPixmap::readPixels`, then applies `ApplyPixelProjection(destination, 0, 0, spec)` and returns `SkImages::RasterFromData(...)`. Returns null for other formats or failed allocation; callers then keep the stock path. The Skia calls were checked against upstream headers at `skia_revision` `587c5b0f5a7b0260826a0c19094c2d952195066e` from the pinned Chromium `DEPS` (Skia's `SkPixmap`, `SkImageInfo`, `SkImage`, `SkData`), not compiled.

Known coverage gaps (by design; none of this was compiled): WebGL2 `readPixels` into a bound `PIXEL_PACK_BUFFER`; non-RGBA/`UNSIGNED_BYTE` readbacks (float/half-float/other formats); non-default pack layouts (`PACK_ROW_LENGTH`, `PACK_SKIP_PIXELS`, `PACK_SKIP_ROWS` non-zero); `ImageBitmap` readbacks, Canvas2D `bitmaprenderer` transfers, WebGPU and video-frame readbacks.

`OffscreenCanvas.getImageData` is the same `BaseRenderingContext2D::getImageDataInternal` path as Canvas2D and is covered by that hook; `OffscreenCanvas.convertToBlob` and HTML `toBlob` are covered through `CanvasAsyncBlobCreator`; HTML `toDataURL` is covered through `ImageDataBuffer::ToDataURL`.

## Patch series and upstream files

Series order in `native/series` (apply to the pinned upstream tree in this order):

1. `0001-Implement-the-whorl-native-fingerprint-data-channel.patch` — modifies `content/browser/renderer_host/render_process_host_impl.cc`, `third_party/blink/renderer/platform/BUILD.gn`; adds `third_party/blink/renderer/platform/whorl/whorl_fingerprint.cc`, `.h`.
2. `0002-Project-offline-audio-samples-before-completion-deli.patch` — modifies `third_party/blink/renderer/modules/webaudio/offline_audio_context.cc`.
3. `0003-Project-native-AnalyserNode-float-readbacks.patch` — modifies `third_party/blink/renderer/modules/webaudio/realtime_analyser.cc`.
4. `0004-Substitute-a-native-media-device-topology.patch` — modifies `third_party/blink/renderer/modules/mediastream/media_devices.cc`.
5. `0005-Apply-RGB-readback-projection-to-canvas-and-WebGL-pi.patch` — modifies `third_party/blink/renderer/modules/canvas/canvas2d/base_rendering_context_2d.cc`, `third_party/blink/renderer/core/html/canvas/canvas_async_blob_creator.cc`, `third_party/blink/renderer/platform/graphics/image_data_buffer.cc`, `third_party/blink/renderer/modules/webgl/webgl_rendering_context_base.cc`.
6. `0006-Project-Screen-getters-from-a-native-command-line-pr.patch` — modifies `third_party/blink/renderer/core/frame/screen.cc`.

Nothing else is touched. The scratch-only header `third_party/blink/renderer/modules/webgl/webgl2_rendering_context_base.h` pinned on the scratch `main` branch is not part of the series and no exported hunk references it. `whorl_fingerprint.{h,cc}` in 0001 is the final content; no later patch edits it.

`native/verify-patches.mjs --tree <checkout>` auto-detects the base commit from the first patch's preimage blob IDs, clones with `git clone --shared --no-checkout`, checks out that base, then applies every patch from `native/series` with `git apply --check --verbose` followed by `git apply --index`. The source tree is never mutated. `--fetch` downloads each preimage from `https://chromium.googlesource.com/chromium/src/+/refs/tags/150.0.7871.186/<path>?format=TEXT` (base64), verifies the series in a local tree, and reuses cached files.

## Build steps (Windows x64)

Driven by `scripts/build-whorl-kernel.ps1` (PowerShell 7). Manual equivalent:

```powershell
# 1) Toolchain: depot_tools on PATH, then a Visual Studio 2022 Build Tools developer environment
$RepoRoot = (Get-Location).Path
git clone https://chromium.googlesource.com/chromium/tools/depot_tools.git "$RepoRoot\.tmp\depot_tools"
$env:PATH = "$RepoRoot\.tmp\depot_tools;$env:PATH"
$env:DEPOT_TOOLS_WIN_TOOLCHAIN = '0'

# 2) Check prerequisites only (disk >= 150 GB, git, patches, VS, SDK)
pwsh -NoProfile -File "$RepoRoot\scripts\build-whorl-kernel.ps1" -CheckOnly

# 3) Fetch pinned Chromium source at tag 150.0.7871.186 into native-build\chromium\src
#    (the script writes this .gclient and runs gclient sync --no-history --shallow)
@'
solutions = [{"name":"src","url":"https://chromium.googlesource.com/chromium/src.git@refs/tags/150.0.7871.186","managed":False,"custom_deps":{},"custom_vars":{},"safesync_url":""}]
'@ | Set-Content -Encoding utf8 "$RepoRoot\native-build\chromium\.gclient"
Push-Location "$RepoRoot\native-build\chromium"
gclient.bat sync --no-history --shallow --revision src@150.0.7871.186
Pop-Location

# 4) Apply the series in order (Git Bash / PowerShell with git on PATH)
Push-Location "$RepoRoot\native-build\chromium\src"
Get-Content "$RepoRoot\native\series" | Where-Object { $_.Trim() } | ForEach-Object { git apply --whitespace=nowarn (Join-Path "$RepoRoot\native\patches" $_.Trim()); if ($LASTEXITCODE -ne 0) { throw "failed: $_" } }
Pop-Location

# 5) Configure and build
Push-Location "$RepoRoot\native-build\chromium\src"
gn.bat gen out\Release --args="is_debug=false is_component_build=false symbol_level=0 blink_symbol_level=0 target_cpu=\"x64\" is_official_build=true enable_nacl=false treat_warnings_as_errors=false proprietary_codecs=true ffmpeg_branding=\"Chrome\""
autoninja.bat -C out\Release chrome
Pop-Location

# 6) Output
# <repo>\native-build\chromium\src\out\Release\chrome.exe
```

`-FetchOnly` only runs `native\verify-patches.mjs --fetch` (pinned subset + apply check) and stops. On a real build, depot_tools' `gclient.bat` fetches its own Windows tools on first run; the script bootstraps `bootstrap\bootstrap_win_tools.py` if `python3.bat` is still absent, and checks VS 2022 Build Tools (MSVC x64 + Windows SDK) via vswhere before syncing. `-OutDir <dir>` packages the built Release files to `<dir>\ungoogled-chromium_150.0.7871.186-whorl_windows_x64`; by default nothing is copied and `vendor\` is never written.

Disk and time: expect **>= 150 GB free** on the build drive (actual check on F: at time of writing: ~525 GB free) and **hours** of wall time for a first full Chromium/Blink build (plus tens of GB of download). The script refuses a real build when free space is below 150 GB. The shipped `vendor\ungoogled-chromium_150.0.7871.186-1.1_windows_x64` is the unpatched vendor tree and is not overwritten.

## Verification

Offline apply check (real output in `native/VERIFY.md`):

```powershell
node native\verify-patches.mjs --tree .tmp\whorl-native-tree
node native\verify-patches.mjs --selftest
```

After a real build, run the patched kernel (the launcher must forward the switches; the script currently emits none itself):

```powershell
# example policy-1 32-byte keys (hex); replace with real profile values
$RepoRoot = (Get-Location).Path
$key = '000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f'
$exe = "$RepoRoot\native-build\chromium\src\out\Release\chrome.exe"
& $exe --user-data-dir="$RepoRoot\.tmp\whorl-native-profile" --whorl-patch-enable=pixel,screen,offline-audio,analyser,media-devices `
  --whorl-patch-pixel="1:$key" --whorl-patch-offline-audio="1:$key" --whorl-patch-analyser="1:$key" `
  --whorl-patch-media-devices='1:2,1,1,00112233445566778899aabbccddeeff' `
  --whorl-patch-screen='1:1920,1080,1920,1040,0,0,24,0' `
  --remote-debugging-port=9222 https://example.com
```

In the page/CDP session assert:

- `navigator.webdriver` is still `false` (normal automation-detection flag; these switches do not set it).
- `screen.width/height/availWidth/availHeight/availLeft/availTop/colorDepth/pixelDepth` equal the `--whorl-patch-screen` fields (`pixelDepth === colorDepth`), and `screen.isExtended` is `false` with no `window-management` permission.
- Canvas pixel deltas: in the page, `c.getContext('2d').getImageData(0,0,w,h).data` differs from an unprojected reference only in RGB LSBs (at most ±1 per channel on non-flat regions; alpha unchanged). Draw a non-uniform gradient first (flat quantized regions are skipped). `c.toDataURL('image/png')` decoded pixels, and `c.toBlob`/`OffscreenCanvas.convertToBlob` blobs decoded, carry the same LSB projection while repeated `getImageData` calls on the same canvas return identical bytes (the backing store was not modified). Calling `getImageData`, then `toDataURL`, then `getImageData` again yields identical projected bytes.
- WebGL: after `ctx.readPixels(0,0,w,h,gl.RGBA,gl.UNSIGNED_BYTE,arr)`, `arr` differs from stock only in RGB LSBs; `gl.readPixels` with a non-canonical pack layout or format is unchanged.
- Without `--whorl-patch-enable`, every value above equals stock Blink. `--whorl-patch-pixel`, `--whorl-patch-offline-audio`, `--whorl-patch-analyser`, and `--whorl-patch-screen` values prefixed `0:` also leave stock Blink (valid syntax, inactive).

## Files

- `native/series` — ordered list of patch filenames.
- `native/patches/0001..0006-*.patch` — exported from scratch repo `final-series` at commits `c1023b9, 02e370e, 41f7847, e78d629, c7f9c15, 00e2c86` on top of `2d09af9`; header `From` lines match those commits.
- `native/verify-patches.mjs` — zero-dependency Node ESM verifier (`--help`, `--tree`, `--fetch`, `--selftest`; non-zero exit on failure).
- `native/VERIFY.md` — captured verification output.
- `scripts/build-whorl-kernel.ps1` — prerequisite check and build driver.
