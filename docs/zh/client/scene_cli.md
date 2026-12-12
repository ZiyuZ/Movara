# 从命令行编辑街区

[`scripts/scene.py`](../../../scripts/scene.py) 用 Python 标准库编辑 v1 网格工程。Agent 可以通过标准输入提交多项修改。道路保存在 `*.movara.json`，广场、建筑和树木保存在同目录的 `*.scene.json`。所有坐标和尺寸均以米为单位。

## 新建与检查

在仓库根目录执行以下命令。第一条检查随附的[示例工程](../../../assets/examples/district.movara.json)和[外观配置](../../../assets/examples/district.scene.json)。第二条在本机新建相同的街区。两个目标文件中有任意一个已存在时，`init` 会报错。

```sh
uv run --no-project python scripts/scene.py assets/examples/district.movara.json validate
uv run --no-project python scripts/scene.py .local/demo.movara.json init --seed 7
```

示例由两横两纵四条双向街道构成，外缘另有一座高架桥和一段独立圆弧路。每条路每方向一条车道。两处广场通向人行道，两侧各有一排行道树。命令成功时输出 JSON 计数。

```json
{"roads": 6, "plazas": 2, "buildings": 65, "trees": 139}
```

## 批量编辑

先读两个 JSON 文件，按 ID 选取道路或物件。以下 Git Bash 示例将道路 1 向北移动 3 米，固定一栋楼的高度，删除一棵行道树，并在街区中心种一棵树。

```sh
uv run --no-project python scripts/scene.py .local/demo.movara.json apply <<'JSON'
[
  {"kind":"roads","id":1,"move":[0,3]},
  {"kind":"buildings","id":"r1-0-minus-b0","set":{"height":12}},
  {"kind":"trees","id":"r1-0-minus-t0","delete":true},
  {"kind":"trees","id":"linden","add":{"position":[0,0,0],"height":8,"crown_diameter":5}}
]
JSON
uv run --no-project python scripts/scene.py .local/demo.movara.json validate
```

也可以把数组保存为 UTF-8 文件，用 `apply edits.json` 读取。每项指定 `kind`、`id` 和一个操作。操作按顺序执行，整批通过检查后才写文件。输入或几何错误会在标准错误中给出原因，退出码为 2。

| 操作 | 参数与效果 |
| --- | --- |
| `add` | 填写除 ID 外的完整记录。道路使用正整数 ID，三类物件共用唯一字符串 ID。 |
| `set` | 按字段修改已有记录，保留 ID。坐标数组和轮廓按整个字段替换。 |
| `move` | 按 `[dx, dy]` 平移道路两端、树根或轮廓的所有顶点。 |
| `delete` | 取值为 `true`，移除对应记录。 |

`roads` 使用 `start`、`end`、`forward`、`reverse`。可选的 `bend` 是以参考线左侧为正的弓高，绝对值上限为弦长的 35%。`elevation` 为 0 或 5 至 50 米。地面直路交叉时自动切分。高架桥和弯道保持独立。

`buildings` 使用 `footprint`、`elevation` 和 `height`。`plazas` 使用 `footprint` 和 `elevation`。轮廓按边界顺序列出 XY 顶点，末尾省略首点。`trees` 使用 XYZ 根部 `position`、`height` 和 `crown_diameter`。

## 生成与保留手工调整

对已有 `grid: true` 工程执行 `generate` 时，脚本按道路 ID 和交点顺序布置地面直路两侧的建筑和树木。在横向道路的相邻交点之间，扣除路口后长度至少 85 米时，北侧预留广场。种子与物件 ID 一起决定建筑和树木的尺寸。缺少外观文件时使用种子 7。

`generate` 保留已有记录，补齐可用空位，包括之前删除的候选物件。`apply` 则用修改前的道路和种子重算原始布局。与原布局完全一致的物件随道路更新。手工改过的记录和本批编辑的物件优先保留，原布局中已删除的 ID 继续跳过。移动道路后若与保留的物件冲突，可在同一批次一起移动这些物件。

`validate` 只读检查 ID、几何、路口间距和占地。脚本支持与坐标轴平行的直路和弦，按较宽一侧的车道总宽向两侧预留路幅，另留 3 米人行道。高架桥保留地面投影，圆弧按弓高向外扩展检查范围。物件采用轴对齐包围盒，树木按冠幅计算，部分实际可用的空隙会被跳过。正式路网以[道路工程](road_editor.md)编译结果为准。静态模型占地、路口视距和车辆碰撞需另行核对。
