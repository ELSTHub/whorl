---
description: 检查 Changelog、生成中文更新日志、提交并打 tag 推送 GitHub 发版
---

执行 Whorl 发版，统一调用跨平台脚本（任何 AI 平台规则相同，见根目录 `AGENTS.md`）：

1. 运行 `node scripts/release.mjs $ARGUMENTS --prepare`（若存在未提交代码改动，先自行按规范提交，或附加 `-m "type(scope): subject\n\nChangelog: 中文说明"`；`$ARGUMENTS` 可指定 `X.Y.Z` 基础版本，留空自动取远端最新语义化版本 patch + 1）。
2. 通读 `CHANGELOG.md` 顶部新生成的 `## <基础版本> (YYYY-MM-DD)` 段落：确认中文通顺、分类正确、无口语机翻，直接编辑润色；若有缺少 Changelog 的报错，先补 `scripts/changelog-legacy.json` 再重跑 `--prepare`。
3. 润色确认后执行 `node scripts/release.mjs --resume --watch`：脚本自动提交 `CHANGELOG.md`、按 HEAD UTC 日期与短 hash 生成 `v<基础版本>-YYYYMMDD.<shortsha>`、一次 `git push` 同时推分支与 tag（pre-push 指纹门禁只跑一次），并 `gh run watch` 跟踪构建到完成。
4. 汇报 Release 地址和 Windows / Linux 构建结果。禁止 `--no-verify`，禁止 Claude co-author，未经用户明确要求发版不要打 tag。
