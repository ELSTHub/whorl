# Whorl 协作约定（跨 AI 平台通用）

提交规范、中文 Changelog 与门禁细则见 [CLAUDE.md](CLAUDE.md)，所有平台一视同仁。

## 发版（仅在用户明确说「发包 / 发版 / release」时执行）

1. `node scripts/release.mjs <X.Y.Z可选> --prepare`（工作区若有未提交改动，用 `-m "type(scope): subject\n\nChangelog: 中文说明"` 一并提交；未指定版本时自动取远端最新版本 patch + 1）。
2. 通读并润色 `CHANGELOG.md` 顶部新生成的段落。
3. `node scripts/release.mjs --resume --watch`，完成后汇报 Release 地址与构建结果。

预览不改动：`node scripts/release.mjs --dry-run`。

禁止 `--no-verify`，禁止在提交信息加 `Claude` / `Co-Authored-By: Claude`，平时只提交代码绝不主动打 tag。
