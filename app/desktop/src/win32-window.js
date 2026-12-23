'use strict';
/**
 * win32-window.js —— Windows 窗口枚举 / 移动 / 屏幕几何 / 进程查询的共享能力。
 *
 * 全部经 `powershell.exe -NoProfile -NonInteractive -EncodedCommand <base64 utf16le>`
 * 内嵌 Add-Type(C#) 调 user32 P/Invoke。没有第三方 npm 依赖，Linux 不受影响。
 *
 * 约定：
 *   - 每个函数都 resolve 一个对象，永远不抛；失败给 `{ ok:false, reason }`。
 *   - PowerShell 无输出 / 输出不是 JSON / 超时 / 被禁用，一律算失败，不把空结果当成功。
 *   - 请求 JSON 走环境变量 `WHORL_WIN32_REQ`（base64 UTF-8），避免命令行引号转义问题。
 *   - 可用 `WHORL_WIN32_POWERSHELL` 覆盖解释器路径（测试用它模拟引擎不可用）。
 *   - `WHORL_WIN32_DISABLE=1` 直接返回 `{ ok:false, reason:'win32 disabled ...' }`。
 */

const { execFile, execFileSync } = require('node:child_process');

const IS_WIN = process.platform === 'win32';
const DEFAULT_TIMEOUT = 15000;

const PS_SCRIPT = String.raw`
$ErrorActionPreference = 'Stop'
try {
  Add-Type -Language CSharp -TypeDefinition @'
using System;
using System.Text;
using System.Collections.Generic;
using System.Runtime.InteropServices;

public class WhorlWin32Api {
  public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc cb, IntPtr lParam);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr hWnd, StringBuilder sb, int max);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowTextLength(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hWnd, IntPtr after, int x, int y, int cx, int cy, uint flags);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int cmd);
  [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern int GetSystemMetrics(int index);

  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left; public int Top; public int Right; public int Bottom; }

  public static void EnableDpiAwareness() { try { SetProcessDPIAware(); } catch { } }

  public static List<IntPtr> Enumerate() {
    var list = new List<IntPtr>();
    EnumWindows(delegate(IntPtr h, IntPtr l) { list.Add(h); return true; }, IntPtr.Zero);
    return list;
  }
  public static string Title(IntPtr h) {
    int len = GetWindowTextLength(h);
    if (len <= 0) return "";
    var sb = new StringBuilder(len + 1);
    GetWindowText(h, sb, sb.Capacity);
    return sb.ToString();
  }
  public static uint Pid(IntPtr h) { uint p; GetWindowThreadProcessId(h, out p); return p; }
  public static RECT Rect(IntPtr h) { RECT r; GetWindowRect(h, out r); return r; }
  public static bool IsIconicSafe(IntPtr h) { return IsIconic(h); }
  public static bool IsValid(IntPtr h) { return IsWindow(h); }
  public static bool BringToFront(IntPtr h) {
    if (IsIconic(h)) ShowWindow(h, 9);
    return SetForegroundWindow(h);
  }
  public static bool Move(IntPtr h, int x, int y, int w, int hgt) {
    if (IsIconic(h)) ShowWindow(h, 9);
    // SWP_NOZORDER(0x0004) | SWP_NOACTIVATE(0x0010) | SWP_SHOWWINDOW(0x0040)
    return SetWindowPos(h, IntPtr.Zero, x, y, w, hgt, 0x0004 | 0x0010 | 0x0040);
  }
  public static bool Show(IntPtr h, bool show) {
    return ShowWindow(h, show ? 5 : 0);
  }
  public static int ScreenWidth() { return GetSystemMetrics(0); }
  public static int ScreenHeight() { return GetSystemMetrics(1); }
}
'@

  [Console]::OutputEncoding = [System.Text.Encoding]::UTF8
  [WhorlWin32Api]::EnableDpiAwareness()

  $raw = [Environment]::GetEnvironmentVariable('WHORL_WIN32_REQ')
  if (-not $raw) { throw 'missing WHORL_WIN32_REQ' }
  $reqText = [System.Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($raw))
  $req = $reqText | ConvertFrom-Json

  $op = [string]$req.op
  $result = $null

  if ($op -eq 'list') {
    $procNames = @{}
    try {
      foreach ($p in (Get-Process -ErrorAction SilentlyContinue)) {
        try { $procNames[[int]$p.Id] = [string]$p.ProcessName } catch { }
      }
    } catch { }

    $wins = New-Object System.Collections.ArrayList
    foreach ($h in [WhorlWin32Api]::Enumerate()) {
      if (-not [WhorlWin32Api]::IsWindowVisible($h)) { continue }
      $r = [WhorlWin32Api]::Rect($h)
      $w = $r.Right - $r.Left
      $ht = $r.Bottom - $r.Top
      if ($w -le 0 -or $ht -le 0) { continue }
      $hwnd = $h.ToInt64()
      $procId = [int][WhorlWin32Api]::Pid($h)
      $null = $wins.Add([pscustomobject]@{
        hwnd = $hwnd
        hex = ('0x{0:x}' -f $hwnd)
        pid = $procId
        process = $(if ($procNames.ContainsKey($procId)) { $procNames[$procId] } else { '' })
        title = [WhorlWin32Api]::Title($h)
        x = $r.Left
        y = $r.Top
        width = $w
        height = $ht
        minimized = [WhorlWin32Api]::IsIconicSafe($h)
      })
    }
    $result = [pscustomobject]@{
      ok = $true
      op = 'list'
      interactive = [Environment]::UserInteractive
      screen = [pscustomobject]@{ width = [WhorlWin32Api]::ScreenWidth(); height = [WhorlWin32Api]::ScreenHeight() }
      windows = $wins
    }
  }
  elseif ($op -eq 'move') {
    $moves = @()
    if ($null -ne $req.moves) { $moves = @($req.moves) }
    $out = New-Object System.Collections.ArrayList
    foreach ($m in $moves) {
      $h = [IntPtr]::new([int64]$m.hwnd)
      if (-not [WhorlWin32Api]::IsValid($h)) {
        $null = $out.Add([pscustomobject]@{ ok = $false; hwnd = [int64]$m.hwnd; reason = 'window handle is no longer valid' })
        continue
      }
      $cur = [WhorlWin32Api]::Rect($h)
      $cx = [int]$cur.Left
      $cy = [int]$cur.Top
      $cw = [int]($cur.Right - $cur.Left)
      $ch = [int]($cur.Bottom - $cur.Top)
      if ($null -ne $m.x) { $cx = [int]$m.x }
      if ($null -ne $m.y) { $cy = [int]$m.y }
      if ($null -ne $m.width) { $cw = [int]$m.width }
      if ($null -ne $m.height) { $ch = [int]$m.height }
      $ok = [WhorlWin32Api]::Move($h, $cx, $cy, $cw, $ch)
      if ($ok -and $m.activate) { $null = [WhorlWin32Api]::BringToFront($h) }
      $after = [WhorlWin32Api]::Rect($h)
      $null = $out.Add([pscustomobject]@{
        ok = $ok
        hwnd = [int64]$m.hwnd
        hex = ('0x{0:x}' -f [int64]$m.hwnd)
        x = [int]$after.Left
        y = [int]$after.Top
        width = [int]($after.Right - $after.Left)
        height = [int]($after.Bottom - $after.Top)
        reason = $(if ($ok) { $null } else { 'SetWindowPos returned false' })
      })
    }
    $result = [pscustomobject]@{ ok = $true; op = 'move'; moves = $out }
  }
  elseif ($op -eq 'show') {
    $h = [IntPtr]::new([int64]$req.hwnd)
    if (-not [WhorlWin32Api]::IsValid($h)) {
      $result = [pscustomobject]@{ ok = $false; op = 'show'; hwnd = [int64]$req.hwnd; reason = 'window handle is no longer valid' }
    } else {
      $visible = [WhorlWin32Api]::Show($h, [bool]$req.show)
      $result = [pscustomobject]@{ ok = $true; op = 'show'; hwnd = [int64]$req.hwnd; show = [bool]$req.show; result = $visible }
    }
  }
  elseif ($op -eq 'proc') {
    $procId = [int]$req.pid
    $p = Get-CimInstance Win32_Process -Filter ("ProcessId = " + $procId) -ErrorAction Stop | Select-Object -First 1
    if ($null -eq $p) {
      $result = [pscustomobject]@{ ok = $false; op = 'proc'; pid = $procId; reason = 'process not found' }
    } else {
      $result = [pscustomobject]@{
        ok = $true
        op = 'proc'
        pid = $procId
        name = [string]$p.Name
        commandLine = [string]$p.CommandLine
        parentPid = [int]$p.ParentProcessId
      }
    }
  }
  elseif ($op -eq 'procs') {
    $procs = New-Object System.Collections.ArrayList
    foreach ($p in (Get-CimInstance Win32_Process -ErrorAction Stop)) {
      $null = $procs.Add([pscustomobject]@{
        pid = [int]$p.ProcessId
        name = [string]$p.Name
        commandLine = [string]$p.CommandLine
        parentPid = [int]$p.ParentProcessId
      })
    }
    $result = [pscustomobject]@{ ok = $true; op = 'procs'; procs = $procs }
  }
  elseif ($op -eq 'screen') {
    $result = [pscustomobject]@{
      ok = $true
      op = 'screen'
      width = [WhorlWin32Api]::ScreenWidth()
      height = [WhorlWin32Api]::ScreenHeight()
    }
  }
  else {
    throw ("unknown op: " + $op)
  }

  $json = $result | ConvertTo-Json -Depth 8 -Compress
  [Console]::Out.Write($json)
}
catch {
  $msg = [string]$_.Exception.Message
  if ($msg.Length -gt 400) { $msg = $msg.Substring(0, 400) }
  $err = [pscustomobject]@{ ok = $false; reason = $msg } | ConvertTo-Json -Depth 4 -Compress
  [Console]::Out.Write($err)
}
`;

function powershellExe() {
  return process.env.WHORL_WIN32_POWERSHELL || 'powershell.exe';
}

function buildArgs(req) {
  const encodedScript = Buffer.from(PS_SCRIPT, 'utf16le').toString('base64');
  return ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-EncodedCommand', encodedScript];
}

function buildEnv(req) {
  const env = { ...process.env };
  env.WHORL_WIN32_REQ = Buffer.from(JSON.stringify(req), 'utf8').toString('base64');
  return env;
}

function precheck() {
  if (!IS_WIN) return { ok: false, reason: `win32 only (platform=${process.platform})` };
  if (process.env.WHORL_WIN32_DISABLE === '1') return { ok: false, reason: 'win32 engine disabled via WHORL_WIN32_DISABLE=1' };
  return null;
}

function parseOutput(stdout, stderr, err, timeout) {
  const out = (stdout || '').trim();
  if (err) {
    const timedOut = err.killed || err.signal === 'SIGTERM' || /ETIMEDOUT|timed? ?out|timeout/i.test(err.message || '');
    const tail = (stderr || '').trim().slice(-300);
    return { ok: false, reason: `powershell failed${timedOut ? ' (timeout)' : ''}: ${err.message}${tail ? ` | ${tail}` : ''}` };
  }
  if (!out) return { ok: false, reason: 'powershell produced no output' };
  let json;
  try {
    json = JSON.parse(out);
  } catch (e) {
    return { ok: false, reason: `powershell output is not JSON: ${out.slice(0, 200)}` };
  }
  if (!json || typeof json !== 'object') return { ok: false, reason: 'powershell output is not an object' };
  if (json.ok === false) return { ok: false, reason: String(json.reason || 'win32 operation failed') };
  return { ok: true, json };
}

function asArray(v) {
  if (Array.isArray(v)) return v;
  if (v == null) return [];
  return [v];
}

async function runAsync(req, timeout = DEFAULT_TIMEOUT) {
  const pre = precheck();
  if (pre) return pre;
  return new Promise((resolve) => {
    try {
      execFile(powershellExe(), buildArgs(req), {
        timeout, encoding: 'utf8', maxBuffer: 8 * 1024 * 1024, env: buildEnv(req), windowsHide: true,
      }, (err, stdout, stderr) => {
        resolve(parseOutput(stdout, stderr, err, timeout));
      });
    } catch (e) {
      resolve({ ok: false, reason: `spawn failed: ${e.message}` });
    }
  });
}

function runSync(req, timeout = DEFAULT_TIMEOUT) {
  const pre = precheck();
  if (pre) return pre;
  let stdout = '';
  let stderr = '';
  let err = null;
  try {
    stdout = execFileSync(powershellExe(), buildArgs(req), {
      encoding: 'utf8', timeout, maxBuffer: 8 * 1024 * 1024, env: buildEnv(req), windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'],
    });
  } catch (e) {
    err = e;
    stdout = e.stdout != null ? String(e.stdout) : '';
    stderr = e.stderr != null ? String(e.stderr) : '';
  }
  return parseOutput(stdout, stderr, err, timeout);
}

/** 列出可见顶层窗口：{ ok:true, windows:[{hwnd,hex,pid,process,title,x,y,width,height,minimized}], screen, interactive } */
async function list(opts = {}) {
  const timeout = opts.timeout || DEFAULT_TIMEOUT;
  const r = await runAsync({ op: 'list' }, timeout);
  if (!r.ok) return { ok: false, reason: r.reason };
  const j = r.json;
  return {
    ok: true,
    windows: asArray(j.windows),
    screen: j.screen || null,
    interactive: j.interactive !== false,
  };
}

function listSync(opts = {}) {
  const timeout = opts.timeout || DEFAULT_TIMEOUT;
  const r = runSync({ op: 'list' }, timeout);
  if (!r.ok) return { ok: false, reason: r.reason };
  const j = r.json;
  return {
    ok: true,
    windows: asArray(j.windows),
    screen: j.screen || null,
    interactive: j.interactive !== false,
  };
}

/**
 * 移动/改尺寸，批量走一次 PowerShell。
 * @param {Array<{hwnd:number, x?:number, y?:number, width?:number, height?:number, activate?:boolean}>} moves
 * @returns {Promise<{ok:boolean, moves?:Array, reason?:string}>}
 */
async function moveMany(moves, opts = {}) {
  const listMoves = asArray(moves).map((m) => ({
    hwnd: Number(m.hwnd),
    x: m.x == null ? null : Math.round(Number(m.x)),
    y: m.y == null ? null : Math.round(Number(m.y)),
    width: m.width == null ? null : Math.round(Number(m.width)),
    height: m.height == null ? null : Math.round(Number(m.height)),
    activate: !!m.activate,
  }));
  const r = await runAsync({ op: 'move', moves: listMoves }, opts.timeout || DEFAULT_TIMEOUT);
  if (!r.ok) return { ok: false, reason: r.reason };
  return { ok: true, moves: asArray(r.json.moves) };
}

function moveManySync(moves, opts = {}) {
  const listMoves = asArray(moves).map((m) => ({
    hwnd: Number(m.hwnd),
    x: m.x == null ? null : Math.round(Number(m.x)),
    y: m.y == null ? null : Math.round(Number(m.y)),
    width: m.width == null ? null : Math.round(Number(m.width)),
    height: m.height == null ? null : Math.round(Number(m.height)),
    activate: !!m.activate,
  }));
  const r = runSync({ op: 'move', moves: listMoves }, opts.timeout || DEFAULT_TIMEOUT);
  if (!r.ok) return { ok: false, reason: r.reason };
  return { ok: true, moves: asArray(r.json.moves) };
}

async function moveOne(move, opts = {}) {
  const r = await moveMany([move], opts);
  if (!r.ok) return { ok: false, reason: r.reason };
  const first = r.moves[0];
  if (!first || !first.ok) return { ok: false, reason: (first && first.reason) || 'move returned nothing', moves: r.moves };
  return { ok: true, move: first };
}

/** 显示/隐藏窗口（对应 xdotool windowmap/windowunmap）。 */
async function showWindow(hwnd, show = true, opts = {}) {
  const r = await runAsync({ op: 'show', hwnd: Number(hwnd), show: !!show }, opts.timeout || DEFAULT_TIMEOUT);
  if (!r.ok) return { ok: false, reason: r.reason };
  return { ok: true, show: !!show };
}

/** 主屏像素几何：{ ok:true, width, height } */
async function screenGeometry(opts = {}) {
  const r = await runAsync({ op: 'screen' }, opts.timeout || DEFAULT_TIMEOUT);
  if (!r.ok) return { ok: false, reason: r.reason };
  return { ok: true, width: Number(r.json.width) || 0, height: Number(r.json.height) || 0 };
}

/** 进程命令行（cmdlineOf 的 Windows 实现）：{ ok:true, pid, name, commandLine, parentPid } */
function procInfoSync(pid, opts = {}) {
  const r = runSync({ op: 'proc', pid: Number(pid) }, opts.timeout || DEFAULT_TIMEOUT);
  if (!r.ok) return { ok: false, reason: r.reason };
  return {
    ok: true,
    pid: Number(r.json.pid) || Number(pid),
    name: r.json.name || '',
    commandLine: r.json.commandLine || '',
    parentPid: Number(r.json.parentPid) || 0,
  };
}

async function procInfo(pid, opts = {}) {
  const r = await runAsync({ op: 'proc', pid: Number(pid) }, opts.timeout || DEFAULT_TIMEOUT);
  if (!r.ok) return { ok: false, reason: r.reason };
  return {
    ok: true,
    pid: Number(r.json.pid) || Number(pid),
    name: r.json.name || '',
    commandLine: r.json.commandLine || '',
    parentPid: Number(r.json.parentPid) || 0,
  };
}

/** 全量进程列表（tasklist/CIM 等价物）：{ ok:true, procs:[{pid,name,commandLine,parentPid}] } */
function listProcsSync(opts = {}) {
  const r = runSync({ op: 'procs' }, opts.timeout || DEFAULT_TIMEOUT);
  if (!r.ok) return { ok: false, reason: r.reason };
  const raw = asArray(r.json.procs);
  return {
    ok: true,
    procs: raw.map((p) => ({
      pid: Number(p.pid) || 0,
      name: p.name || '',
      commandLine: p.commandLine || '',
      parentPid: Number(p.parentPid) || 0,
    })),
  };
}

module.exports = {
  IS_WIN,
  DEFAULT_TIMEOUT,
  list,
  listSync,
  moveOne,
  moveMany,
  moveManySync,
  showWindow,
  screenGeometry,
  procInfo,
  procInfoSync,
  listProcsSync,
};
