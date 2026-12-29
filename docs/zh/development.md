# 开发指南

## 在本机运行

在 Linux 上准备 Rust stable、C 链接器、just、Bun、Node.js 和 curl。在仓库根目录执行 `just`，然后打开[本地工作台](http://127.0.0.1:5173/)。从工程菜单选择港湾大道，点击播放。按 Ctrl+C 结束运行。

使用命令行控制同一次仿真时，在另一终端运行 `cargo movara status` 检查连接。详见[命令行指南](cli.md)。

组件职责见[平台架构](platform.md#rust-组件)，道路事务见[场景制作与编译](scene/README.md)。

## 开发环境

在 Linux 原生文件系统中使用 Bash、Rust stable（2024 edition）、C 链接器、just、uv 和 Python 3.14 或更新版本。检查代码需要 rustfmt 与 Clippy。文档维护使用 rumdl 和 Bun。[工作台](workbench.md)优先在 Windows 浏览器中联调。目标模块与接口见[平台架构](platform.md)。

### 单进程预览

运行 `just preview` 后打开 [本地工作台](http://127.0.0.1:8765/)。也可以用 `just preview 5299` 指定端口。构建完成后只有一个服务进程，网页、API、WebSocket 和命令行客户端共用同一端口。用 Ctrl+C 停止预览。代码修改后重新运行此命令。

已有前端产物时可直接运行 `movara-server --web-dir .cache/preview-web`。前端构建时将 `VITE_SERVER_URL` 留空，浏览器会使用当前页面的源。该目录中的文件都可以通过 HTTP 访问，请只指定用于发布的网页目录。工程和本地资源保存在该目录外。

### 控制编译缓存

在仓库根目录执行一次 `just setup-cache`，为当前工作区启用 [cargo-autoprune](https://docs.rs/crate/cargo-autoprune/0.1.2)。之后直接运行 Cargo 或使用 `just` 都会生效。工具在编译结束后按需清理过时产物，每个构建目录的容量目标为 4 GiB。本机开发、浏览器目标和发布构建分别计量。可用 `du -sh .cache/target` 查看总占用。

日常开发启用增量编译，加快修改代码后的重新构建。测试和发布构建关闭增量编译，仍会复用已编译的依赖。开发和测试默认关闭调试信息，需要源码调试时可临时运行 `CARGO_PROFILE_DEV_DEBUG=1 cargo server`。

### 构建在线 Demo

执行 `rustup target add wasm32-unknown-unknown` 和 `cargo install wasm-bindgen-cli --version '=0.2.130' --locked`。运行 `just demo-build` 将在线 Demo 生成到 `.local/docs-site/dist/demo/`，再运行 `just demo-preview`，访问 <http://127.0.0.1:5219/Movara/demo/>。预览只提供静态文件。

GitHub Actions 中的「文档站」和「在线 Demo」独立构建。只改文档时复用已有 Demo，更新应用、浏览器引擎或内置示例时复用已有文档。两边都改动时各自构建。合并发布步骤只在主分支运行，始终同时发布文档和 Demo。

构建产物保留 90 天。首次发布或任一产物过期时，合并步骤会保留线上版本并提示缺少哪一项。在 Actions 中手动运行对应工作流即可补齐并发布。

部署到其他仓库时将 `DEMO_BASE` 设为对应的 `/<仓库名>/demo/`。更新 wasm-bindgen 时同时调整 Rust 依赖、构建配方和发布工作流中的 CLI 版本。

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

### 重新生成三互通环线样例

三互通环线的路网由 `uv run --no-project python scripts/generate_interchanges.py` 生成，会覆盖 `assets/maps/Interchanges.xodr`。修改后可用 `cargo server --scene assets/maps/Interchanges.xodr` 或工作台直接加载复核。

## 文档维护

首页和 README 说明用途和入口。使用指南按操作组织，保留影响用户决策的限制和保存提示。实现细节、构建命令与验证方法归入开发参考。工程待办在仓库的 `docs/zh/TODO.md` 中维护。本机工作记录放在 `.local/notes/`。图表源码位于 `docs/diagrams/`。
