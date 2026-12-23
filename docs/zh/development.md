# 开发指南

本指南面向 Movara 贡献者。日常开发、测试和文档构建使用 Linux 工具链。

## 工程组织

| 模块 | 目录 | 职责 |
| --- | --- | --- |
| 仿真核心 | `crates/movara-core` | 地图解析、世界状态、主体行为、运动、接触、事件与快照 |
| [场景制作与编译](scene/README.md) | `crates/movara-scene` | 工程编辑命令行、道路编译、源地图与场景包路网读取 |
| 独立服务端 | `crates/movara-server` | 无界面命令行运行与局域网多终端托管 |
| [在线命令行](cli.md) | `crates/movara-cli` | 通过 `cargo movara status` 或 `just movara status` 检查运行中的服务 |
| [前端应用](workbench.md) | `app/` | 单一 Web 应用（规划实施中），统一承载道路编辑、交通、仿真与驾驶视图 |
| 辅助脚本 | `scripts/` | 路网检查、样例生成与独立单元测试 |
| Python 接口 | `python/README.md` | 暂停开发，待核心与运行接口稳定后重接 |

仓库根目录下维护唯一的 `Cargo.toml` Workspace，所有 Rust crate 共享同一份 `Cargo.lock` 与 `.cache/target` 构建目录。仿真由 `RoadNetwork` 构建[共享地图](core/core.md#共享地图与世界状态) `CompiledMap`，每个 `World` 独立推进，`Session` 管理时钟与命令。`movara-scene` 通过 `model`、`compile`、`project` 与 `exchange` 分离 v3 工程数据、编译、事务和交换。`movara-server` 使用 Tokio 和 axum 托管共享会话。核心和工程库可独立于网络和 Python 运行。

### 目录约定

| 内容 | 目录 |
| --- | --- |
| Rust 工作区 | `crates/` |
| 单一前端应用 | `app/`（Bun + Vite + React + Three.js，按 F1 起步建设） |
| 脚本及其测试 | `scripts/` |
| 可分发地图与场景样例 | `assets/maps/` |
| 构建产物与工具缓存 | `.cache/`（可随时清空重建，已忽略） |
| 本机工作笔记与临时站点工程 | `.local/`（不纳入 Git） |

## 平台与技术路线

在 Linux 原生文件系统中使用 Bash、Rust stable（2024 edition）、C 链接器、just、uv 和 Python 3.14 或更新版本。检查代码需要 rustfmt 与 Clippy。文档维护使用 rumdl 和 Bun。[工作台](workbench.md)优先在 Windows 浏览器中联调。目标模块与接口见[平台架构](platform.md)。

### 共享仿真服务

在仓库根目录运行 `cargo server` 单独启动后端。该别名执行 `cargo run --locked -p movara-server --`，`just run-server` 也调用此别名。另开终端执行 `curl http://127.0.0.1:8765/api/health` 检查状态。预加载并实时运行港湾大道可使用以下命令。

```sh
cargo server --scene assets/maps/HarborAvenue.movara.json --realtime
```

默认锁步，可显式指定 `--lockstep`。`--scenario <路径>` 提供新会话的默认[实验初态](core/scenario_events.md#scenariojson-场景文件集成)。服务启动前校验默认初态，创建会话时校验提交的自定义初态。单步 `dt` 取值为 `0 < dt <= 1` 秒，转换为时钟周期后须大于零。

通过 `GET /api/sessions` 获取会话身份和当前 `run_id`，或从 WebSocket 首帧读取。所有 WebSocket 写消息和 `POST /api/sessions/{id}/reset` 的 JSON 请求体都要带当前 `run_id`。重置后使用新首帧中的运行身份。

Windows 浏览器通过回环地址访问 WSL 中的服务。默认允许来自 `localhost`、`127.0.0.1` 和 `[::1]` 各端口的 HTTP 与 HTTPS 页面。`--allow-origin http://localhost:5173` 将浏览器来源限制为这个确切值，同时作用于 HTTP 和 WebSocket。服务端可读取本机路径，角色由连接声明，部署范围限于可信环境。见[共享运行服务](platform.md#共享运行服务)。

### 前端应用联调（`app/`）

准备好 Bun、Node.js 和 curl 后，在仓库根目录运行 `just`（等同于 `just dev`）。Bun 按锁文件安装依赖，Cargo 构建并启动仿真服务。健康检查通过后，Vite 在 <http://127.0.0.1:5173/> 提供工作台，将 HTTP 与 WebSocket 请求转发到本机 8765 端口。按 Ctrl+C 同时停止前后端。连接已有服务时，可单独运行 `just dev-app`，通过 `VITE_SERVER_URL` 指定服务地址。

Vite 处理前端热更新。资产清单按请求扫描。后端由 Bun 脚本 `scripts/dev-server.ts` 托管，复用前端已有的 Bun 运行时。单独运行 `just run-server-watch` 可透传服务参数。脚本监测 `crates/` 中的 Rust 源码和 Cargo 配置，以及根目录的 `Cargo.toml` 与 `Cargo.lock`。最后一次变更 350 ms 后执行编译。失败时原服务保持运行，成功后切换到新二进制。

Linux 调试构建通过临时文件移交工程文档和会话配置。工作台按原地址重连，匹配当前道路修订的会话获得新 `run_id`，按初始配置重新开始。仿真步号与驾驶输入随运行重置。工程已删除或道路修订已过期的会话需要重新创建。停止开发进程后临时文件随之清理，请及时导出需要保留的工程。

正式前端位于根目录 `app/`，采用单一页面应用架构，使用 Bun 管理依赖与 Vite 开发服务器。详见[前端应用架构](workbench.md)。

- 浏览器优先在 Windows 宿主机访问 WSL 内的开发服务与 `movara-server`（默认回环端口 `8765`）。
- 全部几何编译、事务校验与仿真推进由 Rust 侧承担，前端只负责统一 Three.js 视口（支持滚轮平滑过渡 3D 街景与 2D 卫星俯视图）、交互手势和绕开 React 的高频插值渲染。
- 基础 UI 控件、布局分割、虚拟列表、状态与 3D 工具链一律采用成熟第三方库，通过 `ts-rs` 与 Rust 公开 DTO 保持类型同步，不重复手写基础设施。
- 桌面封装阶段启用 [WSL 互操作](https://learn.microsoft.com/windows/wsl/filesystems)，按需引入 Tauri 负责服务生命周期、文件选择和[原生窗口控制](https://v2.tauri.app/learn/window-customization/)。

### 测试规模控制原则

保持测试精干、结果导向、低维护成本。

- 优先维护覆盖主链路与物理不变量的端到端验收测试（当前 `crates/*/tests` 维持在约 5.3 千行）。
- 不新增绑定内部实现细节的细碎单元测试或重复白盒断言。
- 开发验证新能力或排查边界缺陷时，可编写临时测试或临时脚本验证，确认无误后及时删除，避免测试无限膨胀。

## 开发命令

在仓库根目录执行以下命令。

```sh
just build
just check
just test
just test-scripts
```

`just build` 构建四个 Rust 包。`just test` 执行 Rust 单元、集成及文档测试。`just test-scripts` 执行 `python3 -m unittest discover -s scripts`，使用系统 Python 运行辅助脚本的独立测试。

| 命令 | 用途 |
| --- | --- |
| `just fmt` | 格式化 Rust 代码 |
| `just check` | 检查 Rust 格式、全部目标与 Clippy 诊断 |
| `just verify-traffic` | 检查场景编译等价性、参考模型对照、感知、换道与制动 |
| `just run-server` | 默认空载启动。传入 `--scene <路径>` 可预加载一个工程和会话 |
| `cargo test -p movara-scene` | 检查道路编译、场景包和[命令行编辑](scene/cli.md) |
| `just check-wasm` | 构建核心和场景库，先执行 `rustup target add wasm32-unknown-unknown` |
| `just diagrams` | 用 Bun 生成设计图 |
| `just rumdl` | 格式化并检查正式 Markdown 文档 |

`.cache/target` 是工作区共享的构建目录。可用 `cargo test -p movara-core` 等命令缩小范围。默认测试使用随仓库分发的输入和用例构造的路网。私有地图可放在 `.local/maps/`，单独记录文件版本与实验配置。

## 依赖选型与边界

有合适的第三方库时直接采用，避免重复实现已有能力。核心依赖以可分发的开源组件为主。OpenDRIVE 解析使用 `roxmltree`，交通接触使用核心轮廓检测。场景工程可以通过命令行独立修改，图形视图和硬件接入属于宿主。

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
| 坐标对齐 | 核心公制 Z-up 坐标、模型资源和碰撞代理的方向与位置一致 |

### 批量复核 OpenDRIVE

在本地解压 ASAM OpenDRIVE 1.9 的 XSD 包和样例包。将 `ODR` 设为包含以下两个目录的路径。脚本使用项目 CLI 和独立的 XSD 1.1 读取器，临时工程放在 `.cache/`。

```sh
cargo build --locked -p movara-scene --bin movara-scene
uv run scripts/audit_opendrive.py --strict-semantics --schema "$ODR/xsd_schema_files/OpenDRIVE_Core.xsd" \
  "$ODR/examples_and_use-cases" assets/maps/Town10HD_Opt/Town10HD_Opt.xodr \
  assets/maps/RoadLab.movara.json assets/maps/Interchanges.xodr \
  crates/movara-scene/tests/fixtures/{signals,walking,direct_fork,structures}.xodr \
  > .cache/opendrive-audit.json
```

三互通环线的路网由 `uv run --no-project python scripts/generate_interchanges.py` 生成。该命令会覆盖 `assets/maps/Interchanges.xodr`。修改生成器后运行 `cargo test --locked -p movara-scene --test traffic_scene_acceptance`，核对接缝、路线、桥面高差与交通试跑。再用上面的命令检查交换结果。

`stage` 指出失败阶段。导入时也会编译工程。`passed` 表示工程通过校验、导出、同库回读和输出 XSD 检查。原始文件的 `input_xsd_errors` 单独列出，旧版本输入可能不符合 1.9 结构。施工层校验失败单独计入 `roadworks_errors`。主流程或施工校验失败时进程退出码为 1。

`input_semantic_issues` 和 `output_semantic_issues` 由独立脚本直接读取 XML 产生。检查车道编号及相邻段双向接缝、对象与设备引用、过街落点的里程与车道类型、施工层接缝和宽度包络。比较桥隧、重复对象、路面文件、信号安装位置和板面等记录数量，避免部分实例丢失。每项给出位置或对象标识及处理建议。`--strict-semantics` 在输出存在这些问题时返回 1。输入问题单独报告，便于复核导入修正。

结合 `source_only`、`import_warnings` 和 `paths_absent_from_export` 复核缺失与规范化转换。路径比较无法证明数值、通行权限或仿真行为一致。

## 文档站与双语维护

### 文档目录布局

正式文档全部统一归口在根 `docs/` 下，按 `zh/` 与 `en/` 平级组织：

- `docs/diagrams/` 保存图表渲染器与源码。
- `docs/zh/` 与 `docs/en/` 组织平台、核心、场景、工作台、Python 接口规划与图示。

仓库根目录维护英文主入口 `README.md` 与中文入口 `README.zh-CN.md`。开发期以 `zh/` 中文文档为主维护，在 `en/` 保留占位说明，并于首个正式 Release 前同步生成完整英文文档。

### VitePress 构建流程

文档站配置、构建脚本与依赖集中在 `.github/docs-site/`，由 Bun 管理。`.github/docs-site/prepare.mjs` 仅需将 `docs/` 汇集到 `.local/docs-site/project/content/` 后执行构建，跨模块链接与 SVG 引用保持仓库相对路径有效。新增页面或调整目录时，同步更新 `.github/docs-site/.vitepress/config.mjs` 的导航配置。

### 文档维护

- 正式文档面向第三方读者，维护稳定的设计、接口与规范。任务进度集中在[工程待办](TODO.md)，详细调研与工作记录放在已忽略的 `.local/notes/`。
- 正文采用正面陈述，行文平实克制。避免使用比喻，避免堆砌无实质信息量的修饰词。
- 中文正文尽量不使用分号，改用短句或列表组织并列关系。概念对照与范围限制独立成句。
- 图示分为架构/流程图（由 `docs/diagrams/` 渲染生成）与手写几何 SVG 两类。所有图表遵循仓库内的 `docs/diagrams/README.md` 规范，只表达结构与数据流，不在图内塞入正文说明、效果口号或无关备注。修改正文或图表后，同步检查跨文档相对链接并执行 `just diagrams` 与 `just rumdl`。
