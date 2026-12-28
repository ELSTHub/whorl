# Whorl 协作约定

## 提交与中文 Changelog（强制）

仓库通过 `.githooks/commit-msg` 与 CI `changelog` job 强制校验：

1. 提交标题使用英文 Conventional Commits：`feat` / `fix` / `perf` / `security` / `refactor` / `docs` / `chore` / `ci` / `test` / `style` / `build`，格式 `type(scope): english subject`。
2. `feat` / `fix` / `perf` / `security` 必须在正文写 1～5 行 `Changelog: <中文>`，描述用户能感知的变化，8～80 字，含中文，末尾不加句号；`Merge` / `Revert` 提交豁免。
3. `refactor` / `docs` / `chore` / `ci` / `test` / `style` / `build` 不强制写 `Changelog:`，写了就会进入更新日志「其他变更」分组。
4. 禁止使用 `git commit --no-verify` 绕过校验。旧提交未带 `Changelog:` 的一次性中文映射放在 `scripts/changelog-legacy.json`，仅限历史存量提交。
5. 首次 `npm install`（根目录或 `app/ui`）会自动运行 `scripts/setup-git-hooks.mjs` 配置 `core.hooksPath=.githooks` 和 `commit.template=.gitmessage.txt`。手动启用：`node scripts/setup-git-hooks.mjs`。

示例：

```text
fix(window): bind proxy atomically on window creation

Changelog: 修复创建窗口失败时遗留孤立代理记录的问题
```

## 发版（GitHub 发包）

- 用户明确说「发包 / 发版 / release」时才打 tag 和触发 Release；平时只提交代码，绝不主动打 tag。
- 跨平台发版统一走脚本 `node scripts/release.mjs`（流程见 [AGENTS.md](AGENTS.md)）：`--prepare` 生成中文日志 → 人工/AI 润色 `CHANGELOG.md` → `--resume --watch` 提交、打 tag、单次 `git push` 推送分支与 tag 并盯构建；预览用 `--dry-run`。
- 每次 Release 必须先在 `CHANGELOG.md` 顶部写好对应基础版本号的中文段落（如 `## 0.1.7`）：`node scripts/changelog.mjs --version 0.1.7 --write` 自动生成后人工通读润色；`.githooks/pre-push` 会在推送任何 `refs/tags/v*` 前按基础版本号执行 `changelog.mjs --check`，缺失会在本地秒拒（不进入指纹门禁），按报错步骤补写并重新提交 tag 后再推。
- tag 命名：`vX.Y.Z-YYYYMMDD.<shortsha>`（如 `v0.1.7-20261228.abcdef0`），推送到 `origin` 触发 `.github/workflows/release.yml` 构建 Windows + Linux 包并发布 GitHub Release。
- 提交信息不写 `Claude` / `Co-Authored-By: Claude` 尾注。
