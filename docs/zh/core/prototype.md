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

在另一个终端进入仓库根目录，使用已构建的 Python 环境连接。服务端默认锁步，读取快照不推进时间。

```sh
cd python
uv run --no-sync python - <<'PY'
from movara import RemoteSession

with RemoteSession() as session:
    first = session.reset()
    assert first["tick"] == 0
    assert session.step()["to_tick"] == 1
    assert session.reset() == first
PY
```

## 验收标准

标准路口与花园街区分别核对启动、首帧、单步、重置。带实验文件启动时核对环境、路障、信号和预设事件。客户端读取路网、多人控制和实验参数归档的缺口见[待办](../TODO.md)。
