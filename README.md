# Spacelume

**Spacelume** 是一个本地优先、只读的 **Windows 磁盘空间分析器**：把散落在多块磁盘上的文件按固定分类、应用与游戏归并，生成空间总览、逐盘对比与清理候选清单，让你先看清空间去了哪里，再由自己决定怎么处理。

> **来源与许可**：Spacelume 是基于 [Volmica](https://github.com/Yhmx6/Volmica)（原作者 [Yhmx6](https://github.com/Yhmx6)）的 Rust 转译与扩展实现，由 **DeepSeek Harness（DSH）的 DeepSeek** 转译，沿用 [PolyForm Noncommercial 1.0.0](LICENSE)（仅限非商业用途），并对衍生作者有权授权的贡献附加 [No-Claude Addendum](NO-CLAUDE-ADDENDUM.md)（禁止任何 Claude 参与本项目贡献或接收本项目内容）。详见文末「来源与许可」。

- **只读**：不删除、不移动、不重命名任何用户文件；清理只生成清单与导出 CSV。
- **离线**：运行时不发起任何网络请求，无遥测、无自动更新、无 AI 分类，不自动提权。
- **本地索引**：SQLite 保存扫描快照，首次全量后按卷增量刷新；启动先显示上次结果，后台刷新不阻塞首屏。
- **桌面 + 自动化**：Tauri 2 + React 19 桌面应用，附带 `spacelume-cli`（命令行与 stdio MCP）。

## 功能特性

- **总览**：汇总在线磁盘的已用与剩余容量、13 个固定分类的占用占比（照片、视频、音乐、其他已用、游戏、项目、文档、应用、Windows 系统、AI 模型、数据文件、备份与归档、下载）、占用最多的应用与游戏，以及每块磁盘的摘要。
- **应用与游戏**：跨盘合并同一产品的位置与大小，区分应用与游戏；识别来源包含 Steam 库、注册表卸载项、商店包与已知目录；支持搜索、类型筛选与按名称或大小排序。图标只从本机资源读取（MSIX 清单资产、Steam 本地缓存、登记 exe、安装目录中的可执行文件与直接图标文件），没有可用来源时回退为字形徽章。已安装应用的数据目录会按安装身份（名称、可执行文件、安装目录等）归并到对应应用，例如 `WeChat Files` 归微信、`Tencent Files` 归 QQ，Trae CN、UGREEN NAS、Comfy Desktop、Steam 本地缓存、Readest、迅雷、LX Music、Clash Verge、网易 UU 加速器等 AppData 目录，以及华硕奥创（Armoury Crate）、EA app 与 Rockstar Games 客户端组件目录；Steam 自选库 `steamapps\common` 下缺少本地清单的游戏文件夹、Hikari Field 客户端游戏库与 QMT 量化交易终端目录也按归属识别；只调整归属统计，不动用户文件。
- **分类与磁盘**：按分类查看总占用，逐盘查看容量、占用比例与分类拆分，可随意切换磁盘。
- **手动改分类**：把在线卷盘符根下第 1 至第 5 级目录、或某个应用手动归入指定分类，可随时改标或恢复为自动分类。目录初始只列一、二级，更深层级按需逐级展开（例如 `E:\SteamLibrary\steamapps\common\<游戏>` 为第 4 级，默认 Steam 库 `C:\Program Files (x86)\Steam\steamapps\common\<游戏>` 为第 5 级）。规则优先级为更深的目录规则 > 更浅的目录规则 > 应用 > 自动，只影响分类统计，不改动索引、应用归并或任何文件。
- **变化（使用历史）**：每次成功扫描后自动记录一份空间占用聚合快照（13 个分类、在线已索引卷的一级目录、应用），在「变化」页按近 7 / 30 / 90 天对比基线与最新的增减；同一 UTC 日只保留一份，数据无变化不新增，超过 90 天的快照按月只保留每月最后一份。历史按记录当时的分类口径保存，之后手动改分类不回改旧快照；只存聚合数字，不存文件名与文件列表。
- **清理名单**：按公开规则（临时或缓存目录、旧安装包、下载大文件、其它大文件）列出候选，支持导出 CSV；候选行可按需预览本机图片、视频缩略图与音频封面。清理名单页另有「纯缓存文件夹」标签，按目录名与位置只读检测 ≥ 20 MiB 的缓存文件夹（列出大小、文件数、类型与提示，可一键在资源管理器中打开位置，由用户自行决定如何处理）。不提供删除或移入回收站功能。
- **合集**：把分散在不同磁盘上的文件与目录收进同一清单，只记录索引身份，不复制、不移动原文件；支持新建、重命名、解散、搜索并添加、移出成员以及核对成员当前位置状态。
- **引用解析与关联画板**：基于本机结构化引用文档（XMP、FCPXML、Kdenlive/MLT、OTIO、glTF 2.0、OBJ/MTL、USDA、`.csproj`/`.sln`、`.code-workspace`、`package.json` 本地依赖等）展示一层本地关联；支持人工添加带依据的关联、确认或排除、撤销人工记录，也可将选中的就绪节点加入合集。
- **全局搜索**：按中文名、英文文件夹名与位置路径匹配应用与游戏。
- **外观**：深色与浅色主题、无边框自绘窗口、玻璃质感与可换壁纸。壁纸设置（顶栏壁纸按钮）除内置/用户壁纸、纯色与本地图片外，还提供背景模糊、磨砂强度、玻璃透明度、色彩浓度、边缘高光五项参数：拖动即时预览，点「应用」后写入设置，支持取消回滚与恢复默认。
- **命令行与 MCP**：`overview`、`disks`、`disk`、`categories`、`apps`、`app`、`files`、`clean`、`history`、`scan`、`mcp` 子命令；`mcp` 为 stdio 服务器，提供 9 个只读查询工具与唯一会写自有索引库的 `rescan`（共 10 个工具）。

## 只读与隐私边界

- **用户磁盘文件只读**：扫描只读取目录与文件元数据（必要时读取小文件头作识别）；缩略图与音频封面只在内存中读取，不写缓存，不修改、不删除、不移动、不重命名任何文件。
- **允许写入的位置**：仅项目根目录下的 `date\` 自有数据目录（索引数据库、设置、日志、用户壁纸目录与 WebView2 缓存；已被 `.gitignore` 排除，不入库），以及用户主动导出的 CSV 和主动导入的壁纸副本。
- **不联网**：运行时不发起网络请求，无 HTTP 客户端依赖，无遥测、无自动更新、无 AI 分类；不下载图标、壁纸或字体。
- **不提升权限**：以普通用户权限运行；USN 变更日志不可读时自动回退到目录元数据方式做增量。
- **日志脱敏**：只记录卷、数量、耗时、错误码与固定事件标签，不写用户文件路径或文件名。
- **清理只出清单**：不删除、不移动、不进回收站；硬链接只按主记账行计一次。
- **打开位置**：仅在用户点击「打开位置」或「打开所在位置」时调用系统文件管理器打开或定位，不经过 shell，不执行被选文件；若系统已接管文件夹打开则交给系统处理。
- **数据只写自有库**：合集、成员、人工关联与手动分类规则只写入自有索引库；解散、移出、撤销只删除自家记录。
- **引用解析安全只读**：经只读句柄限量解析结构化引用字段，不执行工程脚本、不调用工程程序、不联网、不按引用自动打开或修改文件；不落盘缓存，解析结果仅在进程内存中有界缓存。
- **MCP 查询只读**：所有查询工具以只读连接打开索引库；唯一写工具 `rescan` 使用独立读写连接刷新自有索引库，不触碰用户文件。

## 系统要求

- Windows 10 / 11（x64）。
- Microsoft Edge WebView2 Runtime（Windows 11 通常自带，Windows 10 视系统更新情况而定）。
- 文件系统：NTFS 卷会建立并更新文件索引；其它文件系统（如 exFAT、FAT32）仅显示容量等卷信息，不建立文件索引。
- 构建需要 Rust 1.101+（edition 2024）、Node.js 26、pnpm 12.30.1。运行预编译的可执行文件不需要 Node 与 Rust。

## 快速开始

以下命令在仓库根目录执行，前端命令在 `frontend/` 子目录执行。

```powershell
# 1) 构建前端（类型检查 + Vite 打包到 frontend/dist）
cd frontend
pnpm install --frozen-lockfile
pnpm build
cd ..

# 2) 构建 release 桌面程序（单 exe，内嵌前端 dist）
cargo build -p spacelume --release --features custom-protocol
# 产物：target\release\spacelume.exe

# 3) 构建命令行
cargo build -p spacelume-cli --release
# 产物：target\release\spacelume-cli.exe
```

也可以使用官方 Tauri CLI 一次完成前端构建与桌面程序构建：

```powershell
pnpm dlx @tauri-apps/cli@2.13.1 build
```

当前配置下只产出单 exe（`bundle.active = false`），不生成 MSI 或 NSIS 安装器；如需安装器，请开启 bundle 并准备 WiX 或 NSIS 打包工具链。

### 运行说明

- 首次启动会对本机磁盘做全量扫描，数据量大时需要数分钟；之后启动直接显示上次快照，并在后台做增量刷新。
- 手动刷新：点击顶栏的「重新扫描」；扫描期间保留旧数据，完成后切换。
- 同盘符多块移动盘（例如不同磁盘轮流占用同一个盘符）：按卷 GUID 与序列号分别缓存索引，每块盘首次需要全量扫描一次，之后重新插入走增量。换盘或拔盘后需要手动重新扫描或重启触发，本程序不监听热插拔。
- 数据目录：默认是项目根目录下的 `date\`（含索引数据库、设置、日志、用户壁纸与 WebView2 缓存）；本地运行数据，不入库。可用环境变量 `SPACELUME_DATA_DIR` 指定其它位置。删除该目录即可重置本程序自己的数据，不影响用户文件。

### 壁纸图片不随仓库分发

内置 4 张壁纸在代码中只保留文件名约定，图片文件不入库（`frontend/public/wallpapers/` 已被 `.gitignore` 排除）：

| 顺序 | 名称 | 文件名 | 背景位置 |
|---|---|---|---|
| 0（默认） | 星空之城 4K | `star-city.jpg` | `50% 42%` |
| 1 | Sunset Cityscape | `sunset-cityscape.jpg` | `32% 50%` |
| 2 | 你的名字 | `your-name.jpg` | `50% 35%` |
| 3 | Walk in the rain | `walk-in-rain.jpg` | `50% 55%` |

把自备的 JPG 以同名放入 `frontend/public/wallpapers/` 并重新构建前端即可，之后也可以直接替换同名文件。不放入图片时，界面仍可选择纯色背景、使用用户壁纸目录（项目数据目录下的 `date\wallpapers\`），或通过「壁纸设置」面板的「选择本地图片…」导入本机图片（支持 jpg、jpeg、png、webp、bmp、gif）。

## 命令行与 MCP

```powershell
cargo run -p spacelume-cli -- --help
cargo run -p spacelume-cli -- overview --json
cargo run -p spacelume-cli -- disks
cargo run -p spacelume-cli -- apps --kind 游戏 --limit 10
cargo run -p spacelume-cli -- clean --json
cargo run -p spacelume-cli -- history --days 30 --json   # 空间占用历史变化（7/30/90 天）
cargo run -p spacelume-cli -- scan --full        # 写自有索引库；默认增量
cargo run -p spacelume-cli -- mcp                # stdio MCP 服务器
```

查询子命令以只读方式打开项目根下的 `date\spacelume.db`，缺库或空库时返回「尚未扫描」。MCP 工具中 `rescan` 是唯一的写操作，只刷新自有索引库。

## 测试与质量门禁

```powershell
# Rust（仓库根目录）
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# 前端（在 frontend/ 下）
pnpm check      # 设计 token 一致性 + Prettier + 类型检查 + ESLint
pnpm test       # Vitest
pnpm build
```

- 设计 token 的唯一真源是 `frontend/src/theme/tokens.ts`，由 `pnpm gen:tokens` 生成 `frontend/src/styles/tokens.css`（生成物已提交，请勿手改）。
- 前后端 DTO 契约由 Rust DTO 生成到 `frontend/src/lib/bindings/`，可用 `pnpm gen:contract` 重新生成（需要能编译 core crate）。
- 仓库提供提交前快速门禁钩子：执行 `pwsh -NoProfile -File scripts/setup-hooks.ps1` 启用（钩子脚本在 `.githooks/`）；它只是快速检查，合并前仍应跑完上面的全部门禁。

## 项目结构

| 路径 | 内容 |
|---|---|
| `crates/spacelume-core` | 核心库：`model/`（模型与 DTO）、`classify/`（分类、归属、产品目录、Steam）、`win/`（Windows 平台层，`unsafe` 仅在此模块）、`store/`（SQLite 索引与快照）、`scan/`（扫描编排、发现、清理名单）、`query.rs`（查询门面）、`history.rs`（使用历史快照）、`wallpapers.rs`（壁纸） |
| `crates/spacelume-cli` | 命令行子命令与 stdio MCP 服务器 |
| `src-tauri` | Tauri 2 桌面壳：窗口与无边框控制、命令接线、设置与日志 |
| `frontend` | React 19 + TypeScript + Vite 前端 |
| `scripts` | 辅助脚本（如启用提交钩子） |
| `.githooks` | 提交前快速门禁钩子 |
| `date/` | 本地运行数据（数据库、设置、日志、用户壁纸、WebView2 缓存；由程序自动创建，已被 `.gitignore` 排除，不入库） |
| `.github/workflows` | GitHub Actions CI（Windows：前端检查、测试、构建 + Rust 格式、Clippy、测试） |
| `CONTRIBUTING.md` | 贡献指南与开发约定 |
| `NO-CLAUDE-ADDENDUM.md` | 许可证附加条款（禁止任何 Claude 参与或喂入；主许可仍为 PolyForm NC 1.0.0） |
| `THIRD-PARTY.md` | 第三方依赖与许可证清单 |

## 已知限制

- 不监听热插拔；换盘、拔盘或新盘接入后需要重新扫描或重启触发刷新，新盘首次扫描完成前界面仍显示上次快照。
- 只有 NTFS 卷建立文件索引；其它文件系统只能查看卷容量。
- 文件缩略图覆盖本机图片（PNG/JPG/JPEG/BMP/GIF/WEBP/ICO 等）、MP3（ID3v2 内嵌封面）与 FLAC（内嵌封面），以及 Windows Shell 能生成缩略图的视频；Office 与 PDF 文档缩略图、HEIC/AVIF/TIFF 以及 EXIF 方向修正暂不支持，部分视频（如部分 MKV）可能因系统解码器缺失而没有缩略图。
- 不在应用内实现文件浏览器：打开与定位交由系统文件管理器处理。
- 引用解析只处理结构化字段；脚本、远程 URL、通配符与二进制工程文件不解析，损坏或超出大小限制的文件会给出提示。
- 关联画板的自动关联只展开一层，不递归；反向扫描最多处理 200 个候选文档与 400 条线索，超出时在画板头部显示「部分结果」。
- 手动改分类只支持盘符根下第 1 至第 5 级目录（如 `D:\data`、`D:\data\sub`、`E:\SteamLibrary\steamapps\common\<游戏>`）与应用，不支持盘符根和第 6 级及更深目录；不能新建自定义分类，也不能按单个文件改分类；「其他已用」是兜底分类，不能手动指定。规则只写入自有索引库，可随时恢复为自动分类。
- 使用历史只在成功扫描后记录快照：同一 UTC 日多次扫描有变化时覆盖当天那一份；记录不自动回算，首次启用后的第一份快照要等下一次扫描完成才产生；不足所选窗口时以最早一份快照为基线；90 天以前的快照按月只保留最后一份。
- 默认构建只产出可执行文件，不生成安装器。
- 应用界面目前只有中文。

## 参与贡献

欢迎提交 Issue 与 Pull Request。开始前请阅读 [CONTRIBUTING.md](CONTRIBUTING.md)；CI 会在 Windows 上自动执行格式检查、lint、Rust 测试以及前端检查、测试与构建。

## 来源与许可

- **原项目**：[Volmica](https://github.com/Yhmx6/Volmica)（`v1.3.0-rc.3`），原作者 **Yhmx6**，原许可证为 PolyForm Noncommercial 1.0.0。
- **本衍生作品**：Spacelume 基于 Volmica 的 C# 源码，由 **DeepSeek Harness（DSH）的 DeepSeek** 转译并重构为 Rust + Tauri + React，此后继续进行功能恢复与扩展；衍生部分 © 2026 [1172868241-creator](https://github.com/1172868241-creator)。
- **许可证**：本项目沿用 [PolyForm Noncommercial License 1.0.0](LICENSE)（SPDX：`PolyForm-Noncommercial-1.0.0`），使用原许可证的同一份文本。仅限非商业用途；可按许可证条款使用、修改与分发，但必须保留版权、许可与来源声明。该许可证不是 OSI 认可的开源许可证。
- **附加条款**：衍生作者 1172868241-creator 对其有权授权的 Spacelume 贡献（翻译、修改、源码、文档、测试与配置等）另行附加 [No-Claude Addendum](NO-CLAUDE-ADDENDUM.md)：排除 Anthropic, PBC 及其关联方、代表其行事者及其系统，并且**不论使用者是谁、目的为何，禁止任何 Claude 参与 Spacelume 贡献（生成、编写、修改、审查、分析、测试、调试、补全、维护等），也禁止将 Spacelume 贡献的全部或部分喂给、输入或提供给任何 Claude 模型、产品、服务或工具**（Claude 的范围包括 Claude、Claude Code、Claude API 等由 Anthropic 提供或以其技术衍生/驱动的产品）。该条比 MITNC-1.0 更严格，不含「独立第三方可用自有工具」的例外。具体范围、终止与免责以该文件的英文条款为准；该附加条款不适用于、也不改变 Volmica 原作品及其原始材料的许可，原作品部分仍只受 PolyForm NC 1.0.0 约束。PolyForm NC 1.0.0 与该附加条款的组合同样不是 OSI 认可的开源许可证；包元数据中的 SPDX 字段只标识主许可。
- **其它用途**：如需商业使用，或希望以 MIT / Apache-2.0 等宽松许可证再发布，请先联系原作者取得授权；附加条款不授予任何额外权利。
- **第三方依赖**：本项目使用的第三方软件包及各自许可证见 [THIRD-PARTY.md](THIRD-PARTY.md)。
