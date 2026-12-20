# 通信与绑定

> Python API 暂停开发。本文保留[接口规划](README.md)，示例仅用于设计评审。

## 进程内绑定规划

待路网会话接口稳定后，再确定绑定方式与数据布局。批量查询需要验证单位、复制成本、状态版本和缓冲区生命周期。

## 现有服务器协议

`movara-server` 使用 TCP。每个请求和响应以四字节大端无符号数表示 JSON 字节长度，单帧上限为 16 MiB。客户端先发送 `Hello`，在 `Welcome` 后按请求读取响应。观察端可读取地图和快照。锁步控制端通过 `Step` 推进仿真。

`GetMap` 返回 `OpenDriveMap.network`。`GetSnapshot` 返回 `Snapshot.snapshot`，包含实体、信号、环境和事件。

消息定义与长度检查见[协议实现](../../../crates/movara-server/src/protocol.rs)。当前服务适用于可信环境。跨端访问、认证与重连策略需要单独验证。
