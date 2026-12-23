<!-- rumdl-disable MD041 -->

<div align="center">
  <img src="docs/assets/movara.svg" alt="Movara 燕子标志" width="150" height="150">
  <h1>Movara</h1>
  <p><strong>面向自主式交通系统多主体交互的交通仿真平台</strong></p>
  <p>A Multi-Agent Interaction Simulator for Autonomous Transportation Systems</p>

  <p>
    <a href="README.md">English</a> · <strong>简体中文</strong>
  </p>

  <p>
    <img src="https://img.shields.io/badge/platform-Linux-333333?style=flat-square" alt="平台：Linux">
    <a href="Cargo.toml"><img src="https://img.shields.io/badge/core-Rust-dea584?style=flat-square" alt="内核：Rust"></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-green?style=flat-square" alt="许可证：Apache-2.0"></a>
  </p>

  <p>
    <a href="https://ziyuz.github.io/Movara/">在线文档</a> ·
    <a href="docs/zh/requirements.md">平台需求</a> ·
    <a href="docs/zh/core/core.md">核心设计</a> ·
    <a href="docs/zh/workbench.md">工作台设计</a> ·
    <a href="docs/zh/python-api/README.md">Python API（暂停）</a> ·
    <a href="docs/zh/ROADMAP.md">路线图</a>
  </p>
</div>

---

> [!IMPORTANT]
> Movara 正在重构平台。仿真核心与独立服务端统一使用路网世界。HTTP 和 WebSocket 服务可空载启动或预加载道路工程、场景包或 OpenDRIVE 文件。多个窗口可以共享同一仿真会话。图形工作台处于本地原型验证阶段。架构、接口和数据格式仍在演进。

## 项目目标

Movara 面向自主式交通系统研究，支持机动车、非机动车与行人的多主体交互、混合交通行为研究、交通管理与可重复对照实验。

世界以对象的位置、姿态、运动和轮廓为基础。道路与车道提供导航和交通规则语义，主体通过可组合的感知、通信、记忆、行为策略以及实时人工控制参与仿真。设计范围涵盖正常交通、违规行为、冲突与事故恢复，同时支持二维态势监控、三维交互视景、无头批量运行与局域网多终端协同。

## 在 Linux 上运行

准备 Rust stable、本机链接器、just、Bun、Node.js 和 curl 后，在仓库根目录运行 `just`。打开[工作台](http://127.0.0.1:5173/) 选择工程。按 Ctrl+C 同时停止 Vite 和仿真服务。

单独启动后端可运行 `cargo server`。以下命令验证港湾大道并以锁步模式预加载该工程。参见[开发指南](docs/zh/development.md)和[最小实验](docs/zh/core/prototype.md)。

```sh
cargo run --locked -p movara-scene -- assets/maps/HarborAvenue.movara.json validate
cargo server --lockstep --scene assets/maps/HarborAvenue.movara.json
```

访问 `http://127.0.0.1:8765/api/health` 检查状态，通过 `/api/sessions` 列出会话。自动推进时使用 `--realtime`。参见[共享运行服务](docs/zh/platform.md#共享运行服务)。

Rust 接口通过 `parse_xodr` 将 OpenDRIVE 解析为 `XodrDocument`。用 `RoadNetwork::from_xodr` 构建路网，或用 `RoadProject::from_xodr` 创建可编辑工程。将路网、`WorldConfig` 和种子传给 `World::new`，再由 `Session` 管理仿真时钟和状态版本。批量推演可通过 `World::from_compiled_map` 共享 `Arc<CompiledMap>`。客户端用 `GET /api/projects/{id}/network-view` 单独读取路网几何。

通过 `SetEgoControlMode` [接管指定车辆](docs/zh/core/core.md#主车驾驶)。使用 `ExternalControl` 时，核心按 `SetEgoControl` 输入推进，发生接触后停驶。使用 `ExternalPhysics` 时，外部模拟器通过 `SyncExternalPose` 提交位姿和速度。每条 WebSocket 写消息和 HTTP 重置请求都必须携带会话帧中的 `run_id`。重置后使用新首帧中的运行身份。

启动后可在另一终端运行 `cargo movara status` 检查服务，运行 `just movara view clients` 查看在线窗口。[在线命令行指南](docs/zh/cli.md)提供从绘路、仿真到视口截图的完整示例。

## 项目文档

| 模块 | 入口 | 内容 |
| --- | --- | --- |
| 平台总览 | [平台需求](docs/zh/requirements.md) / [平台架构](docs/zh/platform.md) / [路线图](docs/zh/ROADMAP.md) / [工程待办](docs/zh/TODO.md) / [开发指南](docs/zh/development.md) | 定位边界、交付阶段、工程规范与开发进度 |
| 核心设计 | [核心设计](docs/zh/core/core.md) / [路网与空间](docs/zh/core/network.md) / [主体设计](docs/zh/core/agents/README.md) / [执行与记录](docs/zh/core/execution.md) | 世界模型、双推进模式、坐标规范、主体行为与录制分支 |
| 场景制作与编译 | [组件设计](docs/zh/scene/README.md) / [Agent 编辑接口](docs/zh/scene/authoring.md) / [命令行](docs/zh/scene/cli.md) | 工程编辑、空间查询、编译产物与仿真输入 |
| 工作台 | [工作台设计](docs/zh/workbench.md) | 场景编辑、实验编排、主试控制与驾驶视图 |
| Python API | [占位说明](python/README.md) | 接口开发暂停，待核心与运行接口稳定后重接 |

## 许可证

Movara 采用 [Apache License 2.0](LICENSE) 许可证。
