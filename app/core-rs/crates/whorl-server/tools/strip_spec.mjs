// 从 Go 导出的 openapi.json 还原「enrich 之前」的字面量（仅保留 paths 的原始字段 + Error schema）。
// 产物 src/openapi_spec.json 只用于给 openapi.rs::enrich 当输入；不是 golden 夹具。
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const src = path.resolve(here, "../testdata/server/openapi.json");
const dst = path.resolve(here, "../src/openapi_spec.json");
const spec = JSON.parse(fs.readFileSync(src, "utf8"));
let stripped = 0;
for (const ops of Object.values(spec.paths)) {
  for (const [m, op] of Object.entries(ops)) {
    if (m === "post" || m === "put" || m === "patch") {
      if ("requestBody" in op) stripped++;
      delete op.requestBody;
    }
  }
}
spec.components.schemas = { Error: spec.components.schemas.Error };
fs.writeFileSync(dst, JSON.stringify(spec, null, 1) + "\n");
console.log("paths", Object.keys(spec.paths).length, "stripped requestBody", stripped);
