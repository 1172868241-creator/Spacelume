# 参与贡献（Contributing）

感谢关注 Spacelume。本项目是 [Volmica](https://github.com/Yhmx6/Volmica) 的 Rust 转译衍生作品，遵循 [PolyForm Noncommercial 1.0.0](LICENSE)（仅限非商业用途），并附带 [No-Claude Addendum](NO-CLAUDE-ADDENDUM.md)（禁止任何 Claude 参与本贡献或接收本项目内容；详见 README 的「来源与许可」）。欢迎提交问题报告与非商业用途的改进。

## 先沟通

- 小修复、文档改进可以直接提 Pull Request；较大的功能或行为变更请先开 Issue 说明方案，避免重复劳动。
- 报告问题时请说明 Windows 版本、复现步骤、期望结果与实际结果；不要粘贴未脱敏的日志、路径或个人信息。
- 如果发现安全漏洞，请不要在公开 Issue 中贴出利用细节；请使用 GitHub 的私密漏洞报告（仓库 Security 页）与维护者联系。

## 开发环境

- Windows 10 / 11 x64。
- Rust 1.101+（edition 2024）。
- Node.js 26、pnpm 12.30.1。
- Microsoft Edge WebView2 Runtime（运行桌面界面需要）。
- 克隆后建议启用提交前快速门禁：

```powershell
pwsh -NoProfile -File scripts/setup-hooks.ps1
```

## 构建与测试

完整命令见 [README.md](README.md) 的「快速开始」与「测试与质量门禁」。最常用的检查：

```powershell
# 仓库根目录（Rust）
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# frontend/ 目录
pnpm install --frozen-lockfile
pnpm check
pnpm test
pnpm build
```

CI（`.github/workflows/ci.yml`）会在 Windows 上按同样口径运行这些检查；提交前请先在本地跑通。

## 代码与行为约定

- **只读产品**：不得增加删除、移动、重命名用户文件，或写入用户目录、联网、遥测、自动提权等行为；允许写入的位置与外部程序启动规则见 README 的「只读与隐私边界」。
- `unsafe` 只允许出现在 `crates/spacelume-core/src/win/`，并在每处写 `// Safety:` 说明。
- 界面文案使用中文；注释只描述当前工程的行为、不变量与理由。
- 行为变化请同步更新测试与 README；测试使用合成数据与临时目录，不得写真实磁盘路径、真实用户名或私人数据（示例路径请用 `C:\Users\Alice\...` 这类占位名）。
- 不要提交构建产物或本地数据：`docs/`、`AGENTS.md`、`frontend/public/wallpapers/`、`target/`、`node_modules/`、`frontend/dist/` 等都已由 `.gitignore` 排除。
- 新增或升级依赖前请确认其许可证与现有许可相容，并同步更新 [THIRD-PARTY.md](THIRD-PARTY.md)。

## 许可证与贡献授权

- 本项目沿用 PolyForm Noncommercial 1.0.0，并在衍生作者可授权范围内适用 No-Claude Addendum，详见 [LICENSE](LICENSE)、[NO-CLAUDE-ADDENDUM.md](NO-CLAUDE-ADDENDUM.md) 与 README 的「来源与许可」。
- 提交贡献即表示你同意该贡献按本项目的同一许可证（PolyForm Noncommercial 1.0.0 + No-Claude Addendum）发布，并确认你有权提交它。
- **禁止任何 Claude 参与**：不得使用任何 Claude 模型、产品、服务或工具（包括 Claude、Claude Code、Claude API 等）生成、编写、修改、审查、分析、翻译、测试、调试、补全或维护本项目的任何贡献，也不得将本仓库内容（全部或部分）输入、粘贴、喂给或提供给任何 Claude 用于任何目的。涉及 Claude 的贡献不会被接受。
- 不要提交来自其他项目的、缺少明确兼容许可的代码、图片或其他资源；不要移除或改写原作者署名、许可证文本与来源声明。
