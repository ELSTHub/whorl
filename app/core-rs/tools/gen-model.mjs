#!/usr/bin/env node
// gen-model.mjs — 把 app/core/internal/model/*.go 的 struct 机械转换成 serde 结构体。
//
// 为什么用脚本而不是手抄：Window 一个 struct 就有 143 个 json 字段，手抄必错，
// 而且这份契约（字段名、omitempty、*bool）是 store 兼容的根。改 Go 模型后重跑一次即可。
//
// 用法：
//   node tools/gen-model.mjs                 # 写 crates/whorl-model/src/generated.rs
//   node tools/gen-model.mjs --check         # 只比对不写；有差异退出码 2（CI / 提交前钩子）
//   node tools/gen-model.mjs --selftest      # 内置样例自测
//   node tools/gen-model.mjs --help
//
// 映射规则（与 app/core-rs/ARCHITECTURE.md §3 一致）：
//   string→String  bool→bool  int/int64→i64  float64→f64
//   []T→Vec<T>  *T→Option<T>  map[K]V→BTreeMap<K,V>  其它→同名结构体引用
//   json:"-"→#[serde(skip)]   omitempty→skip_serializing_if   所有字段→#[serde(default)]
//   非 *T 字段→deserialize_with（[]T 用 null_to_empty，其余用 null_as_default：Go 对 null 一律当零值）
//   字段名→snake_case（缩写词按 Go 惯例切分：OSType→os_type，WebRTCSwitch→web_rtc_switch）

import { readFileSync, writeFileSync, readdirSync, existsSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const DEFAULT_SRC = resolve(HERE, "../../core/internal/model");
const DEFAULT_OUT = resolve(HERE, "../crates/whorl-model/src/generated.rs");

const RUST_KEYWORDS = new Set([
  "as", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "false", "fn",
  "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref",
  "return", "self", "Self", "static", "struct", "super", "trait", "true", "type", "unsafe",
  "use", "where", "while", "async", "await", "abstract", "become", "box", "do", "final",
  "macro", "override", "priv", "typeof", "unsized", "virtual", "yield", "try",
]);

function usage() {
  console.log(`用法: node tools/gen-model.mjs [--src DIR] [--out FILE] [--check] [--selftest] [--help]
  --src DIR    Go model 目录（默认 ../core/internal/model）
  --out FILE   输出 .rs 文件（默认 ../crates/whorl-model/src/generated.rs）
  --check      只比对不写；与现有文件不同则退出码 2
  --selftest   用内置样例验证转换规则`);
}

/** Go 类型表达式 → Rust 类型。未知类型按同包结构体引用处理。 */
export function rustType(go) {
  const t = go.trim();
  if (t === "string") return "String";
  if (t === "bool") return "bool";
  if (t === "int" || t === "int64") return "i64";
  if (t === "float64") return "f64";
  const m = /^map\[(\w+)\](.+)$/.exec(t);
  if (m) return `std::collections::BTreeMap<${rustType(m[1])}, ${rustType(m[2])}>`;
  if (t.startsWith("[]")) return `Vec<${rustType(t.slice(2))}>`;
  if (t.startsWith("*")) return `Option<${rustType(t.slice(1))}>`;
  return t;
}

/** Go 导出名 → snake_case，缩写词按大小写边界切分；Rust 关键字加 r# 前缀。 */
export function snake(name) {
  // 词边界：WindowIDs → window_ids（复数缩写不拆）；WebRTCSwitch → web_rtc_switch；OSType → os_type
  const tokens = name.match(/[A-Z]+s(?![a-z])|[A-Z]+(?![a-z])|[A-Z][a-z0-9]*|[a-z0-9]+/g) ?? [name];
  const s = tokens.map((p) => p.toLowerCase()).join("_");
  return RUST_KEYWORDS.has(s) ? `r#${s}` : s;
}

function skipFn(go) {
  const t = go.trim();
  if (t === "string") return "String::is_empty";
  if (t === "bool") return "crate::is_false";
  if (t === "int" || t === "int64") return "crate::is_zero_i64";
  if (t === "float64") return "crate::is_zero_f64";
  if (t.startsWith("[]")) return "Vec::is_empty";
  if (t.startsWith("*")) return "Option::is_none";
  if (t.startsWith("map[")) return "std::collections::BTreeMap::is_empty";
  return null; // 结构体值不做 omitempty（Go 对 struct 也不会因零值省略）
}

/** 从 Go 源文件里抠出所有 `type X struct {...}`，返回 [{name, file, fields:[{name,go,json,omit}]}]。 */
export function parseGo(src, fileName) {
  const lines = src.split(/\r?\n/);
  const structs = [];
  let cur = null;
  for (const line of lines) {
    const head = /^type (\w+) struct \{\s*$/.exec(line);
    if (head && !cur) { cur = { name: head[1], file: fileName, fields: [] }; continue; }
    if (cur && /^\}/.test(line)) { structs.push(cur); cur = null; continue; }
    if (!cur) continue;
    if (/^\s*\/\//.test(line) || !line.trim()) continue;
    const f = /^\s+([A-Z]\w*)\s+(.+?)\s+`json:"([^",]*)(,omitempty)?"[^\n]*$/.exec(line);
    if (!f) {
      if (/^\s+[A-Z]\w*\s+/.test(line)) {
        throw new Error(`${fileName}: 无法解析字段行: ${line.trim()}`);
      }
      continue;
    }
    cur.fields.push({ name: f[1], go: f[2], json: f[3], omit: Boolean(f[4]) });
  }
  if (cur) throw new Error(`${fileName}: struct ${cur.name} 没有闭合`);
  return structs;
}

// Go 里有自定义 UnmarshalJSON 的类型：Rust 侧不走 derive(Deserialize)，改调 lib.rs 里的手写函数
// （函数接收已解析的 Value，返回 Result<T, ModelError>）。新增条目时同步在 whorl-model/src/lib.rs 提供函数。
const CUSTOM_DESERIALIZERS = {
  Relay: "crate::relay_from_value", // Go Relay.UnmarshalJSON：对象或裸字符串 id（"hk-relay-02"）都接受
};

export function emit(structs) {
  const out = [];
  out.push("//! 由 `tools/gen-model.mjs` 从 `app/core/internal/model/*.go` 自动生成 —— 不要手改。");
  out.push("//! 改 Go 模型后重跑生成；`--check` 模式用于确认两边没有漂移。");
  out.push("//!");
  out.push("//! 字段语义：所有字段 `#[serde(default)]`（对应 Go 零值语义：缺键 = 零值），");
  out.push("//! `null` 一律当零值（非 `Option` 字段挂 `null_as_default` / `null_to_empty`），");
  out.push("//! `omitempty` → `skip_serializing_if`。json 名与 Go tag 逐字一致，这是 store 兼容的根。");
  out.push("#![allow(clippy::all)]");
  out.push("");
  out.push("use serde::{Deserialize, Serialize};");
  for (const s of structs) {
    out.push("");
    out.push(`/// 对应 Go \`${s.file}\` 的 \`type ${s.name} struct\`。`);
    const custom = CUSTOM_DESERIALIZERS[s.name];
    out.push(`#[derive(Debug, Clone, PartialEq, Default, Serialize${custom ? "" : ", Deserialize"})]`);
    out.push(`pub struct ${s.name} {`);
    for (const f of s.fields) {
      if (f.json === "-") {
        out.push("    #[serde(skip)]");
      } else {
        // Go 的 encoding/json 对任何字段收到 null 都当零值放行，serde 只对 Option<T> 放行：
        //   []T  → null_to_empty（字段整体 null → 空 Vec；数组里的 null 元素 → T::default()）
        //   *T   → Option<T> 原生接受 null（nil 指针），不需要处理
        //   其余 → null_as_default（null → T::default()；类型不符仍报错，与 Go 一致）
        const extras = [];
        if (f.omit) extras.push(`skip_serializing_if = "${skipFn(f.go)}"`);
        const goType = f.go.trim();
        if (goType.startsWith("[]")) extras.push(`deserialize_with = "crate::null_to_empty"`);
        else if (!goType.startsWith("*")) extras.push(`deserialize_with = "crate::null_as_default"`);
        out.push(`    #[serde(default, rename = "${f.json}"${extras.length ? `, ${extras.join(", ")}` : ""})]`);
      }
      out.push(`    pub ${snake(f.name)}: ${rustType(f.go)},`);
    }
    out.push("}");
    if (custom) {
      out.push("");
      out.push(`/// 由 \`${custom}\` 解码：对应 Go \`${s.name}.UnmarshalJSON\` 的多形态输入。`);
      out.push(`impl<'de> Deserialize<'de> for ${s.name} {`);
      out.push("    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {");
      out.push("        let v = serde_json::Value::deserialize(d)?;");
      out.push(`        ${custom}(&v).map_err(serde::de::Error::custom)`);
      out.push("    }");
      out.push("}");
    }
    const keys = s.fields.filter((f) => f.json !== "-").map((f) => f.json);
    out.push("");
    out.push(`impl ${s.name} {`);
    out.push(`    /// 本结构体所有 json 键（供入参层做 Go 风格的大小写不敏感归一）。`);
    out.push(`    pub const JSON_KEYS: &'static [&'static str] = &[${keys.map((k) => JSON.stringify(k)).join(", ")}];`);
    out.push("}");
  }
  out.push("");
  return out.join("\n");
}

function collect(srcDir) {
  const files = readdirSync(srcDir).filter((f) => f.endsWith(".go") && !f.endsWith("_test.go")).sort();
  const all = [];
  for (const f of files) all.push(...parseGo(readFileSync(join(srcDir, f), "utf8"), f));
  if (all.length === 0) throw new Error(`${srcDir} 里没有找到 struct`);
  return all;
}

function selftest() {
  const sample = `package model
type Window struct {
	// comment
	ID         string \`json:"id"\`
	GroupID    string \`json:"groupId"\`
	OSType     string \`json:"osType"\`
	WebRTCSwitch bool \`json:"webRtcSwitch,omitempty"\`
	AutoTZ     *bool \`json:"autoTimezoneFromProxy,omitempty"\`
	Lat        float64 \`json:"latitude,omitempty"\`
	PluginID   []string \`json:"pluginId"\`
	Flags      map[string]string \`json:"flags"\`
	MaxSet     bool \`json:"-"\`
	Relay      Relay \`json:"relay"\`
}
`;
  const got = emit(parseGo(sample, "sample.go"));
  const expect = [
    "pub id: String,",
    'rename = "groupId"',
    "pub group_id: String,",
    "pub os_type: String,",
    "pub web_rtc_switch: bool,",
    'skip_serializing_if = "crate::is_false"',
    "pub auto_tz: Option<bool>,",
    'skip_serializing_if = "crate::is_zero_f64"',
    "pub plugin_id: Vec<String>,",
    "std::collections::BTreeMap<String, String>",
    "#[serde(skip)]",
    "pub max_set: bool,",
    "pub relay: Relay,",
    'deserialize_with = "crate::null_as_default"',
    'deserialize_with = "crate::null_to_empty"',
  ];
  const missing = expect.filter((e) => !got.includes(e));
  if (missing.length) {
    console.error("selftest 失败，输出里缺少:\n  " + missing.join("\n  "));
    process.exit(1);
  }
  // Option（Go *T）字段不能挂 null_as_default：Option 原生接受 null。
  const gotLines = got.split("\n");
  const optIdx = gotLines.findIndex((l) => l.includes("pub auto_tz: Option<bool>,"));
  if (optIdx <= 0 || gotLines[optIdx - 1].includes("null_as_default")) {
    console.error("selftest 失败: Option 字段不应挂 null_as_default");
    process.exit(1);
  }
  if (snake("Type") !== "r#type") { console.error("selftest 失败: 关键字处理"); process.exit(1); }
  const snakeCases = { WindowIDs: "window_ids", HTTPServer: "http_server", OSType: "os_type", WebRTCSwitch: "web_rtc_switch", URLs: "urls", IPLocationPauseSwitch: "ip_location_pause_switch" };
  for (const [go, want] of Object.entries(snakeCases)) {
    if (snake(go) !== want) { console.error(`selftest 失败: ${go} → ${snake(go)}，期望 ${want}`); process.exit(1); }
  }
  console.log(`selftest ok (${expect.length + Object.keys(snakeCases).length + 1} 条断言)`);
}

function main(argv) {
  let src = DEFAULT_SRC, out = DEFAULT_OUT, check = false;
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === "--help" || a === "-h") { usage(); return 0; }
    if (a === "--selftest") { selftest(); return 0; }
    if (a === "--check") { check = true; continue; }
    if (a === "--src") { src = resolve(argv[++i]); continue; }
    if (a === "--out") { out = resolve(argv[++i]); continue; }
    console.error(`未知参数: ${a}`); usage(); return 1;
  }
  if (!existsSync(src)) { console.error(`目录不存在: ${src}`); return 1; }
  const text = emit(collect(src));
  if (check) {
    const cur = existsSync(out) ? readFileSync(out, "utf8") : "";
    if (cur !== text) { console.error(`generated.rs 与 Go 模型不一致: ${out}`); return 2; }
    console.log(`generated.rs 与 Go 模型一致 (${out})`); return 0;
  }
  writeFileSync(out, text, "utf8");
  console.log(`写入 ${out} (${text.split("\n").length} 行)`); return 0;
}

if (process.argv[1] && pathToFileURL(process.argv[1]).href === import.meta.url) {
  process.exit(main(process.argv.slice(2)));
}
