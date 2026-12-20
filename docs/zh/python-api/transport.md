# 通信与绑定

> Python API 暂停开发。本文保留[接口规划](README.md)，示例仅用于设计评审。

## 进程内绑定规划

待路网会话接口稳定后，再确定绑定方式与数据布局。批量查询需要验证单位、复制成本、状态版本和缓冲区生命周期。

## 现有服务器协议

`movara-server` 使用 TCP。每个请求和响应以四字节大端无符号数表示 JSON 字节长度，单帧上限为 16 MiB。客户端先发送 `Hello`，在 `Welcome` 后按请求读取响应。观察端可读取地图和快照。锁步控制端通过 `Step` 推进仿真。

`Welcome.protocol_version` 为 2。`GetMap` 返回 `Map.network`，其中 `view` 包含显示几何。观察端也可单独调用 `GetNetworkView`，读取 `NetworkView.view`。`GetSnapshot` 返回 `Snapshot.snapshot`，包含实体、信号、环境和事件。

控制端通过 `SubmitCommand` 提交领域命令。成功响应 `CommandAck.result` 包含生效步号 `effective_tick`、状态版本 `state_version` 和执行结果 `outcome`。命令被拒绝时返回 `CommandRejected`。会话控制使用 `Step`、`SetPaused` 和 `Reset`。观察端或普通控制端断线、发送损坏帧时，只关闭对应连接。关键驾驶端断线时会话停止推进，控制端可执行重置。

控制端调用 `SetEgoControlMode` 后，按[主车驾驶](../core/core.md#主车驾驶)所列模式发送输入。以下请求用实体 2 接管驾驶，再给出左转加速指令。每行是一帧的 JSON 载荷。

```jsonl
{"SubmitCommand":{"command":{"SetEgoControlMode":{"entity_id":2,"mode":"ExternalControl"}}}}
{"SubmitCommand":{"command":{"SetEgoControl":{"entity_id":2,"control":{"throttle":0.4,"brake":0.0,"steer":0.1,"reverse":false}}}}}
```

`Reset` 恢复服务器启动时的世界、时钟和版本，并复用已编译地图。需要重新接管时，从当前快照按 `kind` 和 `id` 确认车辆身份。

消息定义与长度检查见[协议实现](../../../crates/movara-server/src/protocol.rs)。当前服务适用于可信环境。跨端访问、认证与重连策略需要单独验证。
