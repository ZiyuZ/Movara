# 开发指南

本指南面向 Movara 贡献者，说明仓库组织、技术栈选型、构建优化、代码规范与文档维护要求。

## 工程组织

| 模块 | 目录 | 职责 |
| --- | --- | --- |
| 仿真核心 | `crates/movara-core` | 地图解析、世界状态、主体行为、运动、接触、录制与检查点 |
| [场景制作与编译](scene/README.md) | `crates/movara-scene` | 工程编辑命令行、道路编译、源地图与场景包路网读取 |
| 独立服务端 | `crates/movara-server` | 无界面命令行运行与局域网多终端托管 |
| Godot 绑定 | `crates/movara-gdext` | 通过 `godot-rust`（`gdext`）导出核心接口 |
| Python 绑定 | `crates/movara-py` | 通过 `PyO3` 导出进程内 Python 扩展模块 |
| Godot 客户端 | `client/` | Godot 4 双视角统一客户端与界面设计文档 |
| Python 接口 | `python/` | Python 高层封装、类型存根、测试、示例与 API 文档 |

仓库根目录下维护唯一的 `Cargo.toml` Workspace，所有 Rust crate 共享同一份 `Cargo.lock` 与 `.cache/target` 构建目录。Python 包在 `python/pyproject.toml` 下由 `uv` 管理。

### 目录约定

| 内容 | 目录 |
| --- | --- |
| Rust 核心与绑定 | `crates/` |
| Godot 4 客户端工程与文档 | `client/`、`docs/zh/client/` |
| Python 源码、测试与文档 | `python/src/`、`python/tests/`、`docs/zh/python-api/` |
| 可分发地图与场景样例 | `assets/maps/`、`assets/examples/` |
| 构建产物与工具缓存 | `.cache/`（可随时清空重建，已忽略） |
| 本机工作笔记与临时站点工程 | `.local/`（不纳入 Git） |

## 平台与技术路线

Windows 原生环境为主开发与优先验收平台，保留跨平台目标。日常开发优先使用 Git Bash（`gbash`）、Python 或 `xonsh`，配合本机已安装的 Rust 版 `coreutils`，仅在需要特定 Windows Shell 能力时再使用 PowerShell。Rust 编译与检查统一调用 `cargo.exe`（MSVC 工具链）。

平台严格采用三种语言分工：

- **Rust**：承担全部核心算法、OpenDRIVE 解析、局域网同步协议、Windows 方向盘力反馈，以及 `gdext` 与 `PyO3` 薄绑定层。
- **GDScript**：承担 Godot 4 客户端的 3D 场景装配、镜头与后视镜、骨骼动画混合、3DGS 插件接入、端内标定、多窗口 HUD 与 2D 态势控制台界面。重型交通仿真算法不写在 GDScript 中。
- **Python**：面向研究者提供实验控制接口、批量场景脚本、强化学习策略接入与数据分析。

原生底层能力（OpenDRIVE 解析、Windows DirectInput 方向盘力反馈）优先采用纯 Rust 实现。仅在确无纯 Rust 替代方案（如厂商闭源硬件 SDK）时，才以独立动态链接库隔离引入，不污染主构建链。

## 依赖选型与边界

| 领域 | 选型方向 | 说明 |
| --- | --- | --- |
| Godot 绑定 | `godot-rust`（`gdext`） | 进程内直连 `movara-core`，封装唯一 `CoordTransform`（Z-up 与 Y-up 互转） |
| Python 绑定 | `PyO3` + `maturin` | 无头零拷贝进程内批跑 |
| 3D 引擎与主车物理 | Godot 4.4+（Forward+ / Vulkan + Jolt Physics） | 承载 2D/3D 双视角、主车四轮悬挂物理与 3DGS 插件 |
| OpenDRIVE 解析 | 纯 Rust（`roxmltree` / `quick-xml` 自研解析器） | 覆盖 RoadRunner 导出子集，便于扩展人行道与过街语义 |
| 几何与接触 | `parry` / 自研扫掠检测 | 完整轮廓区间接触与空间查询 |
| CPU 并行 | `rayon` | 配合主体独立随机源保证确定性 |
| Windows 方向盘 FFB | `windows` crate（DirectInput 8） | 直接调用系统 `dinput8.dll` 实现恒力、弹簧回正、阻尼与震动 |

核心依赖要求免费开源，需商业授权的库不进入核心依赖。外部模型训练与道路制作位于外部工具链（如 PyTorch、RoadRunner、Blender），内核不内置自动微分、训练框架或道路编辑器。

## Rust 编译速度与磁盘占用优化

为控制增量编译耗时与 `target/` 体积，仓库遵循以下工程配置：

1. **独立绑定 crate 隔离过程宏**：核心业务逻辑全部保留在纯 Rust 的 `movara-core` 中。日常开发与单元测试优先执行 `cargo.exe test -p movara-core`，仅在跨语言接口变更时重新编译 `movara-gdext` 或 `movara-py`。
2. **单一 Workspace 共享缓存**：所有 crate 共用 `.cache/target`，避免 `gdext` 与 `PyO3` 重复编译相同依赖。
3. **开发期调试信息分级**：根目录 `Cargo.toml` 在 `[profile.dev]` 中设置 `debug = "line-tables-only"`，在 `[profile.dev.package."*"]` 中设置 `debug = 0` 与 `opt-level = 1`，减小 PDB 体积并保持调试期运行流畅。
4. **快速链接器**：进入实现阶段后，在 `.cargo/config.toml` 中配置 Windows `lld-link`（或 `rust-lld`），缩短动态库（`.dll` / `.pyd`）链接耗时。

## 开发命令

根目录通过 `justfile` 提供统一入口：

| 命令 | 用途 |
| --- | --- |
| `just fmt` | 格式化 Rust 代码 |
| `just build` | 构建 Cargo Workspace |
| `just check` | 检查 Rust 格式、编译与 Clippy 诊断 |
| `just test` | 执行 Rust 单元、集成与文档测试 |
| `just verify-traffic` | 检查场景导入前后的决策一致性、参考模型对照、原生感知、换道与制动 |
| `just verify-godot` | 构建 Godot 扩展，验证会话回放、视图切换、场景库、编辑试跑、信号灯和程序化场景碰撞 |
| `godot --headless --path client -s tools/verify_scene_home.gd -- --run-maps` | 在临时库导入本地样图，验证三维挂载、道路碰撞、50 步仿真和编辑副本。只检查导入与副本时使用 `--existing` |
| `cargo.exe test -p movara-scene` | 检查道路编译、场景包和[原生命令行编辑](scene/cli.md) |
| `just rumdl` | 格式化并检查全部 Markdown 文档 |

Python 侧使用 `uv` 管理虚拟环境，使用 `ruff` 负责检查与格式化，`ty` 负责类型检查。相关命令在进入实现阶段后接入 `justfile`。

## 代码与语言规范

### 英文优先约定

- 代码标识符、文件名、配置字段、公开 API、命令行参数、日志与错误消息均采用英文。
- 面向用户的界面默认文本采用英文，后续按需提供本地化翻译。
- 中文文档中的标准术语与外部接口名称保持原有英文拼写。

### 错误处理与实现原则

- 可预期失败通过明确错误类型返回，包含对象、操作与具体原因。`panic` 与 `unwrap` 不用于处理外部输入错误。
- 优先采用普通结构体、枚举、连续集合与稳定 ID，避免过早抽象。
- 实际错误直接暴露并修复，不以兼容层、静默降级、无限重试或多层恢复掩盖问题。
- 文本统一使用 UTF-8 与 LF。每次 Git 提交围绕单一完整目的，提交信息采用 `类型: 中文说明`（如 `docs: 重写核心执行设计`）。

## 地图导入验收标准

| 层次 | 验收内容 |
| --- | --- |
| 结构 | OpenDRIVE 版本与字段读取，不支持元素明确报错或告警 |
| 几何 | 直线、圆弧、缓和曲线、`paramPoly3`、车道宽度、偏移与高程 |
| 拓扑 | 行驶方向、道路与路口连接、分合流与信号关联 |
| 混合交通 | 人行道、斑马线、等待区、自由共享空间与 `.geojson` 补充语义 |
| 地图包热加载 | RoadRunner 导出的 glTF 2.0 + `.xodr` + `.geojson` 运行期动态导入与代理碰撞生成 |
| 坐标对齐 | Z-up 逻辑路网与 Godot Y-up 3D 网格及 3DGS 场景空间一致 |

## 文档站与双语维护

### 文档目录布局

正式文档全部统一归口在根 `docs/` 下，按 `zh/` 与 `en/` 平级组织：

- `docs/zh/` 与 `docs/en/`：包含平台顶层文档、仿真核心设计（`core/`）、场景制作与编译（`scene/`）、Godot 客户端设计（`client/`）、Python API 文档（`python-api/`）及按专题分组的图示目录（`figures/{core,network,agents,client,python}/`）。
- `docs/diagrams/`：轻量 TypeScript SVG 渲染器与按同专题分组的图表源码。

仓库根目录维护英文主入口 `README.md` 与中文入口 `README.zh-CN.md`。开发期以 `zh/` 中文文档为主维护，在 `en/` 保留占位说明，并于首个正式 Release 前同步生成完整英文文档。

### VitePress 构建流程

文档站配置、构建脚本与依赖集中在 `.github/docs-site/`，由 Bun 管理。`.github/docs-site/prepare.mjs` 仅需将 `docs/` 汇集到 `.local/docs-site/project/content/` 后执行构建，跨模块链接与 SVG 引用保持仓库相对路径有效。新增页面或调整目录时，同步更新 `.github/docs-site/.vitepress/config.mjs` 的导航配置。

### 文档维护

- 正式文档面向第三方读者，维护稳定的设计、接口与规范。任务进度集中在[工程筹备计划](TODO.md)，详细调研与工作记录放在已忽略的 `.local/notes/`。
- 正文采用正面陈述，行文平实克制。避免使用比喻，避免堆砌无实质信息量的修饰词。
- 中文正文尽量不使用分号，改用短句或列表组织并列关系。概念对照与范围限制独立成句。
- 图示分为架构/流程图（由 `docs/diagrams/` 渲染生成）与手写几何 SVG 两类。所有图表遵循仓库内的 `docs/diagrams/README.md` 规范，只表达结构与数据流，不在图内塞入正文说明、效果口号或无关备注。修改正文或图表后，同步检查跨文档相对链接并执行 `just diagrams` 与 `just rumdl`。
