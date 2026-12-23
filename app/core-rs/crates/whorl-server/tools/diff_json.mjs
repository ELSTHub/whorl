// 对比两份 JSON 的解析后值（首个/最后一个参数为文件路径），列出前 40 处差异；相等则 exit 0。
import fs from "node:fs";

const [aPath, bPath] = process.argv.slice(2);
if (!aPath || !bPath) {
  console.error("usage: node diff_json.mjs a.json b.json");
  process.exit(2);
}
const a = JSON.parse(fs.readFileSync(aPath, "utf8"));
const b = JSON.parse(fs.readFileSync(bPath, "utf8"));
let n = 0;
const LIMIT = 40;
function diff(x, y, p) {
  if (x === y) return;
  if (typeof x !== "object" || x === null || typeof y !== "object" || y === null) {
    if (n < LIMIT) console.log(`${p}\n  a: ${JSON.stringify(x)}\n  b: ${JSON.stringify(y)}`);
    n++;
    return;
  }
  const keys = new Set([...Object.keys(x), ...Object.keys(y)]);
  for (const k of keys) {
    if (!(k in x)) {
      if (n < LIMIT) console.log(`${p}/${k} only in b: ${JSON.stringify(y[k]).slice(0, 160)}`);
      n++;
    } else if (!(k in y)) {
      if (n < LIMIT) console.log(`${p}/${k} only in a: ${JSON.stringify(x[k]).slice(0, 160)}`);
      n++;
    } else diff(x[k], y[k], `${p}/${k}`);
  }
}
diff(a, b, "");
console.log(n === 0 ? "EQUAL" : `DIFFS ${n}`);
process.exit(n === 0 ? 0 : 1);
