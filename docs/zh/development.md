# 开发指南

本指南面向 Movara 贡献者。日常开发、测试和文档构建使用 Linux 工具链。

组件职责见[平台架构](platform.md#rust-组件)，道路事务见[场景制作与编译](scene/README.md)。

## 开发环境

在 Linux 原生文件系统中使用 Bash、Rust stable（2024 edition）、C 链接器、just、uv 和 Python 3.14 或更新版本。检查代码需要 rustfmt 与 Clippy。文档维护使用 rumdl 和 Bun。[工作台](workbench.md)优先在 Windows 浏览器中联调。目标模块与接口见[平台架构](platform.md)。

### 共享仿真服务

在仓库根目录运行 `cargo server`，另开终端执行 `curl http://127.0.0.1:8765/api/health`。预加载并实时运行港湾大道可使用以下命令。

```sh
cargo server --scene assets/maps/HarborAvenue.movara.json --realtime
```

默认锁步。初始条件见[实验初态](core/scenario_events.md#实验初态)，步长与运行身份见[共享运行服务](platform.md#共享运行服务)。

Windows 浏览器通过回环地址访问 WSL 中的服务。默认允许来自 `localhost`、`127.0.0.1` 和 `[::1]` 各端口的 HTTP 与 HTTPS 页面。`--allow-origin http://localhost:5173` 将浏览器来源限制为这个确切值，同时作用于 HTTP 和 WebSocket。服务端可读取本机路径，角色由连接声明，部署范围限于可信环境。见[共享运行服务](platform.md#共享运行服务)。

### 前端应用联调（`app/`）

准备好 Bun、Node.js 和 curl 后，在仓库根目录运行 `just`（等同于 `just dev`）。Bun 按锁文件安装依赖，Cargo 构建并启动仿真服务。健康检查通过后，Vite 在 <http://127.0.0.1:5173/> 提供工作台，将 HTTP 与 WebSocket 请求转发到本机 8765 端口。按 Ctrl+C 同时停止前后端。连接已有服务时，可单独运行 `just dev-app`，通过 `VITE_SERVER_URL` 指定服务地址。

Vite 处理前端热更新。资产清单按请求扫描。后端由 Bun 脚本 `scripts/dev-server.ts` 托管，复用前端已有的 Bun 运行时。单独运行 `just run-server-watch` 可透传服务参数。脚本监测 `crates/` 中的 Rust 源码和 Cargo 配置，以及根目录的 `Cargo.toml` 与 `Cargo.lock`。最后一次变更 350 ms 后执行编译。失败时原服务保持运行，成功后切换到新二进制。

Linux 调试构建通过临时文件移交工程文档和会话配置。工作台按原地址重连，匹配当前道路修订的会话获得新 `run_id`，按初始配置重新开始。仿真步号与驾驶输入随运行重置。工程已删除或道路修订已过期的会话需要重新创建。停止开发进程后临时文件随之清理，请及时导出需要保留的工程。

## 开发命令

在仓库根目录运行 `just --list` 查看入口，`just --show check` 查看具体检查。先用 `cargo test -p movara-core` 等命令验证改动涉及的模块。回归用例优先覆盖主流程和物理不变量，预期结果的依据见[技术验证计划](core/validation.md)。私有地图放在 `.local/maps/`，单独记录输入版本和实验配置。

构建浏览器目标前先执行 `rustup target add wasm32-unknown-unknown`，再运行 `just check-wasm`。

## 依赖选型与边界

优先采用可分发的成熟开源组件。图形视图和硬件接入由宿主负责。外部输入失败时，错误应指出操作、对象和原因。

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

## 文档维护

面向读者说明稳定的设计和接口。进度见[工程待办](TODO.md)，双语发布计划见[路线图](ROADMAP.md)。本机工作记录放在 `.local/notes/`。图表源码位于 `docs/diagrams/`。
