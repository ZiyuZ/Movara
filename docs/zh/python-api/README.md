# Python API

Movara Python API 为研究者提供场景加载、高速无头批跑、强化学习策略接入、实时会话连接与实验数据分析能力。包导入名为 `movara`，源码位于 `python/`，原生扩展绑定位于 `crates/movara-py`。

## 文档导航

| 文档 | 内容 |
| --- | --- |
| [运行模型](runtime.md) | PyO3 进程内直连与局域网远端连接双模式、锁步与实时推进语义 |
| [连接与会话](session.md) | 创建本地核心实例、连接远端运行实例与会话生命周期 |
| [数据与控制](data-and-control.md) | 状态快照、查询、批量动作与命令提交 |
| [事件与回调](events.md) | 领域事件、Python 回调、定时命令与事故处理 |
| [通信与绑定](transport.md) | PyO3 数组与 TCP 协议 |
| [使用示例](examples.md) | 无头批跑、强化学习循环与实时接入示例 |

工程制作与路网编译见[场景制作与编译](../scene/README.md)，Rust 核心架构见[核心设计](../core/core.md)，执行与记录规则见[执行与记录](../core/execution.md)。

## 双模式接入

![目标架构中的进程内调用与远端连接](../figures/python/readme-diagram-1.svg)

下文区分当前两种接入方式。统一 `Session`、回调和检查点等内容属于设计目标。实际可运行的示例见[最小实验](../core/prototype.md)。

1. **进程内调用**。使用 `LocalSession` 在进程内执行同步步进，以 NumPy 数组批量读取实体状态。
2. **连接运行实例**。通过 `RemoteSession` 接入 `movara-server`，查询状态或以控制者身份推进仿真。

## 核心约定

- 进程内直连默认运行在**确定性锁步模式**，由 Python 脚本显式控制 `step` 推进。
- 网络接入支持观察订阅与策略控制，按目标实例的推进模式（锁步或实时）协同运行。
- 同一批次提交的命令与动作统一在当前逻辑边界生效，结果直接返回 `CommandResult` 与 `StepResult`。
- 公开类、方法名、参数与异常消息均采用英文，类型标注与 docstring 随源码维护。
