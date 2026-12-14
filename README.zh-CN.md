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
    <a href="python/pyproject.toml"><img src="https://img.shields.io/badge/API-Python-3776AB?style=flat-square" alt="API：Python"></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-green?style=flat-square" alt="许可证：Apache-2.0"></a>
  </p>

  <p>
    <a href="https://ziyuz.github.io/Movara/">在线文档</a> ·
    <a href="docs/zh/requirements.md">平台需求</a> ·
    <a href="docs/zh/core/core.md">核心设计</a> ·
    <a href="docs/zh/web-client-proposal.md">Web 工作台提案</a> ·
    <a href="docs/zh/python-api/README.md">Python API</a> ·
    <a href="docs/zh/ROADMAP.md">路线图</a>
  </p>
</div>

---

> [!IMPORTANT]
> Movara 当前处于平台重构阶段，当前主线提供无头工具，Web 工作台尚在规划中，架构、接口和数据格式仍在演进。

## 项目目标

Movara 面向自主式交通系统研究，支持机动车、非机动车与行人的多主体交互、混合交通行为研究、交通管理与可重复对照实验。

世界以对象的位置、姿态、运动和轮廓为基础。道路与车道提供导航和交通规则语义，主体通过可组合的感知、通信、记忆、行为策略以及实时人工控制参与仿真。设计范围涵盖正常交通、违规行为、冲突与事故恢复，同时支持二维态势监控、三维交互视景、无头批量运行与局域网多终端协同。

## 在 Linux 上运行

准备 Rust stable 和本机链接器后，运行以下命令验证花园街区并启动锁步服务器。参见[开发指南](docs/zh/development.md)和[最小实验](docs/zh/core/prototype.md)。

```sh
cargo run --locked -p movara-scene -- assets/examples/district.movara.json validate
cargo run --locked -p movara-server -- --lockstep --scene assets/examples/district.movara.json
```

## 项目文档

| 模块 | 入口 | 内容 |
| --- | --- | --- |
| 平台总览 | [平台需求](docs/zh/requirements.md) / [路线图](docs/zh/ROADMAP.md) / [工程待办](docs/zh/TODO.md) / [开发指南](docs/zh/development.md) | 定位边界、交付阶段、工程规范与开发进度 |
| 核心设计 | [核心设计](docs/zh/core/core.md) / [路网与空间](docs/zh/core/network.md) / [主体设计](docs/zh/core/agents/README.md) / [执行与记录](docs/zh/core/execution.md) | 世界模型、双推进模式、坐标规范、主体行为与录制分支 |
| 场景制作与编译 | [组件设计](docs/zh/scene/README.md) / [Agent 编辑接口](docs/zh/scene/authoring.md) / [命令行](docs/zh/scene/cli.md) | 工程编辑、空间查询、编译产物与仿真输入 |
| Web 工作台提案 | [Web 工作台提案](docs/zh/web-client-proposal.md) | 浏览器、桌面、工程编辑和驾驶的验收目标 |
| Python API | [Python API 概览](docs/zh/python-api/README.md) | 进程内直连、远端会话、控制回合、事件回调与示例 |

## 许可证

Movara 采用 [Apache License 2.0](LICENSE) 许可证。
