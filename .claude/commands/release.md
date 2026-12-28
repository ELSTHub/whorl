---
description: 检查 Changelog、生成中文更新日志、提交并打 tag 推送 GitHub 发版
---

按以下步骤执行 Whorl 发版（严格遵守 `CLAUDE.md` 的中文 Changelog 规范，不使用 `--no-verify`，不加 Claude co-author）：

1. 运行 `git status` 与 `git fetch origin --tags`，确认工作区只有本次要发的改动，远端没有新提交落后。
2. 校验本地提交符合规范：`node scripts/check-changelog.mjs --range origin/main..HEAD`（若存在未提交改动则一并提交，提交信息写英文标题加中文 `Changelog:` 正文）。
3. 确定版本号：未指定参数 `$ARGUMENTS` 时，取远端最新语义化版本 `vX.Y.Z`，patch 加 1 得到基础版本 `X.(Y).(Z+1)`，完整 tag 为 `v<基础版本>-YYYYMMDD.<shortsha>`（`shortsha` 为最终发版提交的 `git rev-parse --short=7 HEAD`）。
4. 生成中文日志：`node scripts/changelog.mjs --version <基础版本> --write`（写入 `## <基础版本> (YYYY-MM-DD)` 段落）；若有缺少 Changelog 的警告，先补进 `scripts/changelog-legacy.json` 或修正后再生成，不静默跳过。生成后通读一遍 `CHANGELOG.md` 顶部段落，确认中文通顺、分类正确，必要时直接润色该段中文措辞。
5. 提交 `CHANGELOG.md`（若第 2 步有未提交代码改动，与代码一起提交）：英文标题 + 中文 `Changelog:` 行，正常通过 `pre-commit` 钩子。
6. 取最终提交短 hash 拼出 `<tag>` = `v<基础版本>-YYYYMMDD.<shortsha>`（可用 `node -e` 按 HEAD 提交 UTC 日期计算 `YYYYMMDD`）。
7. 推送分支：`git push origin main`（pre-push 指纹门禁必须通过，失败先修门禁）。推送 tag：`git push origin <tag>`。
8. 用 `gh run list --workflow=Release --limit 3` 找到刚触发的 Release 运行，`gh run watch <run-id> --exit-status` 跟踪到完成，汇报 Release 地址和构建结果。
