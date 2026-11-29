<!-- rumdl-disable MD041 -->

<div align="center">
  <img src="docs/assets/movara.svg" alt="Movara 燕子标志" width="150" height="150">
  <h1>Movara</h1>
  <p><strong>融合微观多主体交通仿真与 3D 人在环驾驶/行人仿真的开源平台</strong></p>

  <p>
    <a href="README.md">English</a> · <strong>简体中文</strong>
  </p>

  <p>
    <img src="https://img.shields.io/badge/platform-Windows-0078D4?style=flat-square" alt="平台：Windows">
    <a href="Cargo.toml"><img src="https://img.shields.io/badge/core-Rust-dea584?style=flat-square" alt="内核：Rust"></a>
    <a href="client/docs/zh/README.md"><img src="https://img.shields.io/badge/client-Godot%204-478CBF?style=flat-square" alt="客户端：Godot 4"></a>
    <a href="python/pyproject.toml"><img src="https://img.shields.io/badge/API-Python%20(PyO3)-3776AB?style=flat-square" alt="API：Python"></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-green?style=flat-square" alt="许可证：Apache-2.0"></a>
  </p>

  <p>
    <a href="https://ziyuz.github.io/Movara/">在线文档</a> ·
    <a href="docs/zh/requirements.md">平台需求</a> ·
    <a href="docs/zh/core/core.md">核心设计</a> ·
    <a href="client/docs/zh/README.md">Godot 客户端</a> ·
    <a href="python/docs/zh/README.md">Python API</a> ·
    <a href="docs/zh/ROADMAP.md">路线图</a>
  </p>
</div>

---

> [!IMPORTANT]
> Movara 当前处于早期设计与工程筹备阶段，架构、接口和数据格式仍在演进。

## 平台定位

Movara 将**微观多主体交通仿真**与 **3D 人在环驾驶及行人仿真**融合为统一平台，面向自主式交通系统交互、人机共驾行为研究与交通管理实验。

- **Rust 核心（`crates/`）**：承担 OpenDRIVE 路网解析与空间查询、逻辑时钟、信号灯、微观车辆与行人决策引擎、违规与接触判定、录制/回放/检查点分叉、局域网状态同步及 Windows DirectInput 方向盘力反馈。
- **Godot 4 双视角客户端（`client/`）**：通过 `godot-rust`（`gdext`）进程内直连核心，在同一程序内切换 **2D 全局态势控制台**与 **3D 驾驶/行人/3DGS 视景**。人类驾驶主车交由 Jolt Physics 解算悬挂与轮胎响应，背景车流与行人由核心统一驱动，并支持局域网多终端同世界运行。
- **高性能 Python 接口（`python/`）**：通过 `PyO3` 提供零拷贝进程内无头批跑能力，面向强化学习、行为模型评估与批量场景实验，同时支持实时接入运行中的仿真会话。

## 项目文档

| 模块 | 入口 | 内容 |
| --- | --- | --- |
| 平台总览 | [平台需求](docs/zh/requirements.md) / [路线图](docs/zh/ROADMAP.md) / [开发指南](docs/zh/development.md) | 定位边界、交付阶段、工程规范与筹备进度 |
| Rust 核心 | [核心设计](docs/zh/core/core.md) / [路网与空间](docs/zh/core/network.md) / [主体设计](docs/zh/core/agents/README.md) / [执行与记录](docs/zh/core/execution.md) | 核心架构、双运行模式、3D 坐标规范、主体行为与录制分支 |
| Godot 客户端 | [客户端设计](client/docs/zh/README.md) | 单程序双视角、2D 态势工作区、3D 驾驶与 3DGS 视觉管线、端内标定 |
| Python API | [Python API 概览](python/docs/zh/README.md) | PyO3 进程内直连、远端会话、控制回合、事件回调与示例 |

## 许可证

Movara 采用 [Apache License 2.0](LICENSE) 许可证。
