# 通信与绑定

## 进程内绑定

`crates/movara-py` 通过 PyO3 访问 Rust。maturin 在 Linux 上构建 Python 原生扩展。`LocalSession.snapshot_array()` 将实体状态从字节缓冲复制为连续的双精度 NumPy 数组，列定义见 `movara.session.ENTITY_STATE_COLUMNS`。

## 远程协议

`RemoteSession` 通过 TCP 连接 `movara-server`。每个请求和响应以四字节大端无符号数表示 JSON 字节长度，单帧上限为 16 MiB。客户端先发送 `Hello`，在 `Welcome` 后按请求读取响应。观察端可读取地图和快照。锁步控制端通过 `Step` 推进仿真。

内置路口返回 `Map.map`，开放路网返回 `OpenDriveMap.network`。当前 Python 的 `RemoteSession.map_dict()` 仅处理前者。路网实验可通过快照查询实体与信号。两类世界的操作能力和控制权问题见[工程待办](../TODO.md)。

消息定义与长度检查见[协议实现](../../../crates/movara-server/src/protocol.rs)。当前服务适用于可信环境。跨端访问、认证与重连策略需要单独验证。
