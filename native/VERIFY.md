# Native patch verification — captured output

Ran on Windows, PowerShell 7.6.11, git 2.56.0.windows.4, Node v24.21.0. Output blocks below are verbatim `Tee-Object` captures (line endings normalized, nothing else changed).

## 1. Verifier against the pinned scratch tree

Command (exit 0):

```powershell
node native\verify-patches.mjs --tree .tmp\whorl-native-tree
echo "exit=$LASTEXITCODE"
```

Output:

```text
tree: <repo-root>\.tmp\whorl-native-tree
base commit: 2d09af9b45d6061551ce9c24691a76071f682cef
series: <repo-root>\native\series
patch                                                              bytes  files  result
---------------------------------------------------------------  -------  -----  ------
0001-Implement-the-whorl-native-fingerprint-data-channel.patch     30311      4  OK  (applied (git apply --check + --index))
                                                                 - content/browser/renderer_host/render_process_host_impl.cc
                                                                 - third_party/blink/renderer/platform/BUILD.gn
                                                                 - third_party/blink/renderer/platform/whorl/whorl_fingerprint.cc
                                                                 - third_party/blink/renderer/platform/whorl/whorl_fingerprint.h
0002-Project-offline-audio-samples-before-completion-deli.patch     2933      1  OK  (applied (git apply --check + --index))
                                                                 - third_party/blink/renderer/modules/webaudio/offline_audio_context.cc
0003-Project-native-AnalyserNode-float-readbacks.patch              2143      1  OK  (applied (git apply --check + --index))
                                                                 - third_party/blink/renderer/modules/webaudio/realtime_analyser.cc
0004-Substitute-a-native-media-device-topology.patch                7706      1  OK  (applied (git apply --check + --index))
                                                                 - third_party/blink/renderer/modules/mediastream/media_devices.cc
0005-Apply-RGB-readback-projection-to-canvas-and-WebGL-pi.patch     9568      4  OK  (applied (git apply --check + --index))
                                                                 - third_party/blink/renderer/core/html/canvas/canvas_async_blob_creator.cc
                                                                 - third_party/blink/renderer/modules/canvas/canvas2d/base_rendering_context_2d.cc
                                                                 - third_party/blink/renderer/modules/webgl/webgl_rendering_context_base.cc
                                                                 - third_party/blink/renderer/platform/graphics/image_data_buffer.cc
0006-Project-Screen-getters-from-a-native-command-line-pr.patch     3331      1  OK  (applied (git apply --check + --index))
                                                                 - third_party/blink/renderer/core/frame/screen.cc

6/6 patches OK; cumulative applied index entries: 12
RESULT: PASS
```

The source tree (`.tmp\whorl-native-tree`, branch `final-series` at `00e2c86`) was not modified by the run: the verifier makes a `git clone --shared --no-checkout` under `.tmp\`, checks out the auto-detected base `2d09af9b…`, applies each patch with `git apply --index`, and deletes its scratch directory in `finally`. Captured log: `.tmp\whorl-verify-tree.log`.

## 2. Verifier selftest

Command (exit 0):

```powershell
node native\verify-patches.mjs --selftest
echo "exit=$LASTEXITCODE"
```

Output (`.tmp\whorl-selftest.log`):

```text
PASS: meta parser lists files of p1
PASS: meta parser lists files of p2
PASS: two-patch cumulative series passes
PASS: selftest applied tree changed 3 files (got 3)
PASS: corrupted second patch is rejected
PASS: corrupted first patch is rejected
PASS: source tree working directory left clean
source HEAD after verify: 63dda7a59cb6
SELFTEST: PASS
```

## 3. Bootstrap fetch mode

Command:

```powershell
node native\verify-patches.mjs --fetch
```

Fresh run: `fetch: 10 downloaded, 0 cached -> <repo-root>\.tmp\whorl-native-base-tree` followed by the same per-patch OK table and `RESULT: PASS`, exit 0. Second run (reuse) captured in `.tmp\whorl-verify-fetch.log`:

```text
fetch: 0 downloaded, 10 cached -> <repo-root>\.tmp\whorl-native-base-tree
```

The 10 downloaded preimages were byte-compared (SHA-256) against the pinned base commit `2d09af9` in the scratch repo: 10 identical, 0 differing. On-disk raw total: 908,671 bytes.

## 4. Build script AST check

```powershell
$tokens = $null; $errors = $null
[System.Management.Automation.Language.Parser]::ParseFile((Resolve-Path scripts\build-whorl-kernel.ps1).Path, [ref]$tokens, [ref]$errors) | Out-Null
"AST parse errors: " + @($errors).Count
```

Output: `0` (zero parse errors).

## 5. `build-whorl-kernel.ps1 -Help`

Command (exit 0); captured in `.tmp\whorl-build-help.log`:

```powershell
pwsh -NoProfile -File scripts\build-whorl-kernel.ps1 -Help
echo "exit=$LASTEXITCODE"
```

```text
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
```

## 6. `build-whorl-kernel.ps1 -CheckOnly`

Command (exit 0); captured in `.tmp\whorl-build-check.log`:

```powershell
pwsh -NoProfile -File scripts\build-whorl-kernel.ps1 -CheckOnly
echo "exit=$LASTEXITCODE"
```

```text
check             state  detail
----------------  -----  ------------------------------------------------------------------------------------------
disk (F:)         PASS   524.84 GB free; need >= 150 GB (build at <repo-root>\native-build\chromium)
git               PASS   git version 2.56.0.windows.4 (git.exe)
depot_tools       WARN   not on PATH or at <repo-root>\.tmp\depot_tools; a real build will git clone https://chromium.googlesource.com/chromium/tools/depot_tools.git
Visual Studio     PASS   C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools; MSVC x64 (VC.Tools.x86.x64); Windows SDK 10.0.26100.0, 10.0.22621.0
python3           WARN   depot_tools not present yet; its bundled python3 is fetched with depot_tools
pinned version    PASS   Chromium 150.0.7871.186; commit 0fcdce5f4fdec8d442d7df760cb541f1ca6e446d
native patches    PASS   6 patches listed in native\series, all present, 55,992 bytes total
verifier          PASS   <repo-root>\native\verify-patches.mjs

[verify] node native\verify-patches.mjs --tree <repo-root>\.tmp\whorl-native-tree
6/6 patches OK; cumulative applied index entries: 12
RESULT: PASS

prerequisites: 6 PASS, 2 WARN, 0 FAIL (free on target drive: 524.84 GB; need >= 150.0 GB)
result: READY — hard prerequisites satisfied; -CheckOnly does not fetch or build
```

The two WARN rows: depot_tools is not installed on this machine yet — the real build clones it to `.tmp\depot_tools` and fetches its bundled python; this is not a hard prerequisite for `-CheckOnly`. Disk numbers fluctuate with normal activity. VS 2022 Build Tools with MSVC x64 and Windows SDK 10.0.26100.0 were located. The `[verify]` lines are printed by `-CheckOnly` itself, which runs the offline verifier against `.tmp\whorl-native-tree` when it exists.

`-FetchOnly` was also run through the script: same per-patch OK table, `6/6 patches OK`, `RESULT: PASS`, then `[fetch] pinned preimages fetched and series verified (-FetchOnly stops here)`, exit 0. `-CheckOnly -Root <nonexistent>` prints `repo root not found: …` and exits 1.

## 7. Not performed

No `gclient sync`, `gn gen`, `autoninja`, or `git commit`/`git push` in the main whorl repo was run. The patches are authored and apply-checked only; they were **not compiled**, and the shipped `vendor\ungoogled-chromium_150.0.7871.186-1.1_windows_x64` is unpatched. No `native\DEFERRED.md`: patch 0006 (screen) was authored in the same policy-grammar style as 0005 rather than deferred.