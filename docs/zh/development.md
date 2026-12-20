# 开发指南

本指南面向 Movara 贡献者。日常开发、测试和文档构建使用 Linux 工具链。

## 工程组织

| 模块 | 目录 | 职责 |
| --- | --- | --- |
| 仿真核心 | `crates/movara-core` | 地图解析、世界状态、主体行为、运动、接触、事件与快照 |
| [场景制作与编译](scene/README.md) | `crates/movara-scene` | 工程编辑命令行、道路编译、源地图与场景包路网读取 |
| 独立服务端 | `crates/movara-server` | 无界面命令行运行与局域网多终端托管 |
| [本地工作台](workbench.md) | `workbench/` | 工程入口、平面地图、道路检查与交通试跑 |
| 辅助脚本 | `scripts/` | 路网检查、样例生成与独立单元测试 |
| Python 接口 | `python/README.md` | 暂停开发，待核心与运行接口稳定后重接 |

仓库根目录下维护唯一的 `Cargo.toml` Workspace，所有 Rust crate 共享同一份 `Cargo.lock` 与 `.cache/target` 构建目录。仿真由 `RoadNetwork` 构建[共享地图](core/core.md#共享地图与世界状态) `CompiledMap`，每个 `World` 独立推进，`Session` 管理时钟与命令。`movara-scene` 通过 `model`、`compile`、`project` 与 `exchange` 分离 v3 工程数据、编译、事务和交换。`movara-server` 使用 Tokio 和 axum 托管共享会话。核心和工程库可独立于网络和 Python 运行。

### 目录约定

| 内容 | 目录 |
| --- | --- |
| Rust 工作区 | `crates/` |
| 脚本及其测试 | `scripts/` |
| 可分发地图与场景样例 | `assets/maps/` |
| 构建产物与工具缓存 | `.cache/`（可随时清空重建，已忽略） |
| 本机工作笔记与临时站点工程 | `.local/`（不纳入 Git） |

## 平台与技术路线

在 Linux 原生文件系统中使用 Bash、Rust stable（2024 edition）、C 链接器、just、uv 和 Python 3.14 或更新版本。检查代码需要 rustfmt 与 Clippy。文档维护使用 rumdl 和 Bun。[工作台](workbench.md)优先在 Windows 浏览器中联调。目标模块与接口见[平台架构](platform.md)。

### 共享仿真服务

在仓库根目录运行 `just run-server`。在另一个终端执行 `curl http://127.0.0.1:8765/api/health`。预加载并实时运行港湾大道可使用以下命令。

```sh
just run-server --listen 127.0.0.1:8765 --scene assets/maps/HarborAvenue.movara.json --realtime --dt 0.02
```

默认锁步，可显式指定 `--lockstep`。`--scenario <路径>` 提供新会话的默认[实验初态](core/scenario_events.md#scenariojson-场景文件集成)。服务启动前校验默认初态，创建会话时校验提交的自定义初态。单步 `dt` 取值为 `0 < dt <= 1` 秒，转换为时钟周期后须大于零。

通过 `GET /api/sessions` 获取会话身份和当前 `run_id`，或从 WebSocket 首帧读取。所有 WebSocket 写消息和 `POST /api/sessions/{id}/reset` 的 JSON 请求体都要带当前 `run_id`。重置后使用新首帧中的运行身份。

Windows 浏览器通过回环地址访问 WSL 中的服务。默认允许来自 `localhost`、`127.0.0.1` 和 `[::1]` 各端口的 HTTP 与 HTTPS 页面。`--allow-origin http://localhost:5173` 将浏览器来源限制为这个确切值，同时作用于 HTTP 和 WebSocket。服务端可读取本机路径，角色由连接声明，部署范围限于可信环境。见[共享运行服务](platform.md#共享运行服务)。

### 工作台开发与桌面联调

工作台原型位于本地忽略目录 `workbench/`。原型的构建与回归入口独立于主工作区。以下命令适用于已有原型的开发环境。

在 WSL 的 Linux 文件系统中安装 Rust、Bun、Node.js 和 just，通过本地原型的命令文件启动开发服务。Windows 浏览器打开 `http://localhost:4173/`。Vite 在同一端口提供界面和热更新，通过 `/session` 转发到本机回环地址上端口为 4174 的 Rust 服务。

- 样式和支持 Fast Refresh 的 React 组件原位更新。重新创建画布时恢复当前工程的平移、缩放和绘制草稿。
- 修改 Core、Scene 或原型宿主的 Rust 源码后自动构建。成功后，活动标签页在内存中暂存工程和撤销历史。宿主重启后自动重新连接，恢复工程、选中项、编辑视图和图层。交通试跑结束，返回 Scene。构建失败时保留运行中的宿主，在终端显示 Cargo 诊断。
- 每条连接独立持有一个工程和一次试跑。开发热更新只在当前页面内交接状态。手动刷新、整页重载和普通断线会释放会话。挂起的标签页可能错过交接。

工作台入口负责组装标题栏、工作区、状态栏与浮层。会话、选择、绘制和仿真时钟各自管理状态。命令层负责把菜单、快捷键和面板操作交给同一组工程动作。资源树按场景建立索引，属性面板按所选对象分派检查器。平面视口独立处理相机、指针手势、命中与绘制，工具预览和提交共享几何计算。涉及通行与几何约束的操作由 Rust 校验。

工作台表单使用共享控件。两到三个固定的互斥选项优先使用 `ChoiceField`，直接显示选项和当前选择。较长或随工程变化的列表使用 `SelectField`。可拖动的数值使用 `NumberField`，复选框使用 `CheckField`，仿真时刻使用 24 小时制的 `TimeField`。悬停提示使用工作台的 `data-tooltip` 或 `iconTip`。面板通过 `PanelScroll` 统一滚动。工程对话框与命令面板使用 `Modal` 管理焦点。输入法组字时保留键盘事件，按 `Esc` 依次处理当前编辑、弹层、临时平移与绘制工具。新增控件时在 `workbench/tests/fields.spec.ts` 验证中英文、主题、窄窗口、键盘操作和取消后的工程状态。

圆形道路、分隔式道路和手动匝道共用 `useRoadPlacement`，以工程坐标保存起点。修改环道、路口和端部匝道的几何时，宿主通过 `preview_edit` 在当前工程的副本上执行编辑，返回相对当前修订的地图变化。视口合并预览，工程保留原来的修订和撤销历史。切换对象、取消输入或收到新修订后丢弃过期响应。

浏览器回归测试需要已启动的工作台。在 `workbench/` 执行以下命令。若已安装兼容的 Chromium，可设置 `PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH` 指向可执行文件，跳过安装。通过 `MOVARA_WORKBENCH_URL` 选择测试入口。

```sh
./node_modules/.bin/playwright install chromium
bun run test
```

在仓库根目录复测港湾大道的持续发车负载。以下命令使用 120 名行人、18 辆背景车和固定种子生成的车流，每 25 个仿真秒报告一次在场车数、平均单步耗时和实际倍速。计时包含仿真与快照序列化。浏览器端另测快照到达间隔与绘制间隔。

```bash
RAYON_NUM_THREADS=8 cargo test --locked --manifest-path workbench/host/Cargo.toml --bin movara-workbench harbor_playback_budget -- --ignored --nocapture
```

React 负责面板与交互。高频帧直接更新渲染缓冲。平面地图独立绘制，透视与驾驶视图共用一个三维引擎。优先验证 WebGPU，WebGL2 按支持范围验收功能，单独报告性能。页面内独立运行的示例另行验证 WASM。

桌面封装阶段启用 [WSL 互操作](https://learn.microsoft.com/windows/wsl/filesystems)，在 Bash 中调用 Windows 的 `cargo.exe`，使用 MSVC 工具链构建原生程序。通过 `--target-dir` 指定独立的 Windows 本地缓存。Tauri 负责服务生命周期、文件选择和[原生窗口控制](https://v2.tauri.app/learn/window-customization/)。浏览器直接连接服务即可开发和使用工作台。

## 开发命令

在仓库根目录执行以下命令。

```sh
just build
just check
just test
just test-scripts
```

`just build` 构建三个 Rust 包。`just test` 执行 Rust 单元、集成及文档测试。`just test-scripts` 执行 `python3 -m unittest discover -s scripts`，使用系统 Python 运行辅助脚本的独立测试。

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

[三互通环线](workbench.md#三互通环线)的路网由 `uv run --no-project python scripts/generate_interchanges.py` 生成。该命令会覆盖 `assets/maps/Interchanges.xodr`。修改生成器后运行 `cargo test --locked -p movara-scene --test interchanges`，核对接缝、路线、桥面高差与交通试跑。再用上面的命令检查交换结果。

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
