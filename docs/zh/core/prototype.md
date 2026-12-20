# 最小可复现实验

依赖见[开发指南](../development.md)。从仓库根目录运行，分别检查工程编译与会话执行。

## 验证道路工程

```sh
cargo run --locked -p movara-scene -- assets/examples/district.movara.json validate
```

观察道路、车道和静态物件统计。使用[批量编辑](../scene/cli.md)在新工程中应用一组修改，重新编译，检查车道连通与信号。保留源输入和验证结果。

## 启动无头实验

```sh
cargo run --locked -p movara-server -- --lockstep --bind 127.0.0.1:17890 --scene assets/examples/district.movara.json
```

服务端默认锁步，读取快照时逻辑时间保持不变。`--scene` 与 `--opendrive` 均接受路网输入路径。可另用 `--scenario` 指定[实验初态](scenario_events.md#scenariojson-场景文件集成)。

独立的[路网会话测试](../../../crates/movara-server/tests/road_session.rs)会创建临时端口和一条带有信号与人行道的道路，用本地会话与 TCP 客户端对照步进、重连、故障和重置。

```sh
cargo test --locked -p movara-server --test road_session
```

## 验收标准

测试路网与花园街区分别核对启动、首帧、单步、重置。带实验文件启动时核对环境、路障、信号和预设事件。客户端读取路网、多人控制和实验参数归档的缺口见[待办](../TODO.md)。
