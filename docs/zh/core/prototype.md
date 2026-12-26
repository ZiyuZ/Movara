# 最小可复现实验

依赖见[开发指南](../development.md)。从仓库根目录运行，分别检查工程编译与会话执行。

## 启动无头实验

```sh
cargo run --locked -p movara-server -- --lockstep --listen 127.0.0.1:8765 --scene assets/maps/HarborAvenue.movara.json
```

服务端默认锁步，读取快照时逻辑时间保持不变。`--scene` 接受道路工程（`.movara.json`）或 OpenDRIVE（`.xodr`）路径。可另用 `--scenario` 指定[实验初态](scenario_events.md#实验初态)，并用[在线命令行](../cli.md)查询与编辑。

独立的[路网会话测试](../../../crates/movara-server/tests/road_session.rs)会创建临时端口和一条带有信号与人行道的道路，用本地会话与 WebSocket 客户端对照步进和重置，检查并发控制与断线隔离。

```sh
cargo test --locked -p movara-server --test road_session
```

## 验收标准

在测试路网核对独立会话和重置后的逐步快照、并发控制、观察端只读权限和关键驾驶端断线行为。用港湾大道核对工程编译和服务器启动。带实验文件启动时核对环境、路障、信号和预设事件。
