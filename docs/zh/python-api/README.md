# Python API 规划

Python API 当前处于暂停状态。旧 PyO3 绑定与软件包已清理，根目录 `python/` 仅保留占位说明。待 Rust 核心、服务端协议与前端应用接口完全稳定后，再按统一架构重新接入。

## 后续接入原则

- **两种运行模式对齐**：进程内高速无头批跑（面向强化学习与大规模参数扫描）与连接 `movara-server` 共享运行服务（面向远程观察、主试干预脚本与多端协同实验）共用同一套配置 Schema、命令与状态语义。
- **不引入重复契约**：直接复用 `movara-core` 的 `WorldConfig`、`EnvironmentState`、`Command` 与 `WorldSnapshot` 定义，不在 Python 侧维护分叉的配置格式。

## 当前可用入口

- 场景验证与编译命令行见[命令行工具](../scene/cli.md)。
- 独立共享 HTTP/WebSocket 运行服务见[平台架构](../platform.md#共享运行服务)与[最小可复现实验](../core/prototype.md)。
- 核心仿真模型与执行语义见[核心设计](../core/core.md)与[执行与记录](../core/execution.md)。

![进程内调用与远程会话规划](../figures/python/readme-diagram-1.svg)
