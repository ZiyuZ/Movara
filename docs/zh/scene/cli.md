# 从命令行编辑街区

原生命令 `movara-scene` 读取 v1 道路工程和同目录的外观配置。Agent 可通过标准输入提交一批修改，先预览结果，再将通过检查的工程另存为新文件。运行时无需启动 Godot 或安装 Python。所有坐标和尺寸均以米为单位。

## 原生命令

在仓库根目录用 Git Bash 检查[示例工程](../../../assets/examples/district.movara.json)和[外观配置](../../../assets/examples/district.scene.json)。`inspect` 以 JSON 返回 `project` 和 `scene` 的完整内容，便于按 ID 选择记录。缺少同名外观配置时，`scene` 为空对象。

```sh
cargo.exe build -p movara-scene --bin movara-scene
cli=.cache/target/debug/movara-scene.exe
project=assets/examples/district.movara.json
"$cli" "$project" inspect
"$cli" "$project" validate
"$cli" "$project" station 5 57.5
"$cli" "$project" junctions
```

`validate` 使用与试跑相同的[道路编译器](../client/road_editor.md)，同时检查外观选项、物件 ID、尺寸、坐标和轮廓。成功时输出道路、编译后的行车道、广场、建筑和树木数量。道路与物件之间的占地冲突、模型资源、视距和碰撞需另行核对。

新建工程时，`init` 从空的 `grid: true` 工程开始，读取标准输入的编辑数组。与画布相同，地面直路可用端点垂直接入另一条路，也可垂直贯穿。同一路段上可布置多个丁字和十字路口。同向共线且各方向车道数一致的直路可以首尾连接。整批操作完成后需至少有一条可编译的道路。道路工程和外观配置均使用新文件名。

```sh
"$cli" .local/street.movara.json init <<'JSON'
[
  {"kind":"roads","id":1,"add":{"start":[-60,0],"end":[60,0],"forward":1,"reverse":1}},
  {"kind":"trees","id":"oak","add":{"position":[0,15,0],"height":8,"crown_diameter":5}}
]
JSON
```

`station ROAD_ID METRES` 读取源道路参考线，里程从起点沿平面弧长计算。结果包括长度、三维位置、平面切向、从 X 正向逆时针计算的弧度角、纵坡和左右行车道外缘。示例桥在 57.5 米处高 3.5 米。查询仅针对选定参考线，完整路网仍需单独校验。

## 从空工程制作市集街区

[市集命令](../../../assets/examples/crossroads.edits.json)可以直接在[编辑器](../client/road_editor.md#预览与应用编辑命令)中应用，也可以交给原生命令行。以下操作需使用新的目标文件名。

```sh
market=.local/market.movara.json
"$cli" "$market" init < assets/examples/crossroads.edits.json
"$cli" "$market" validate --svg .local/market.svg
"$cli" "$market" sight 0 25 1.6 0 60 1.6
```

`validate --svg NEW.svg` 与 `apply --dry-run --svg NEW.svg` 将已编译的当前或候选道路绘制成俯视图。图上包含车道、广场、建筑、树木和自定义转向清单。图中省略外部模型。已有文件保留原样，目标目录须存在。

`sight X1 Y1 Z1 X2 Y2 Z2` 在地图坐标系中检查三维线段，返回 `distance_m`、`visible` 和最近的 `occluder`。命中记录包含类型、对象 ID、距离和坐标。上例在 23 米处命中 `hall`。将两端高度改为 20 米可越过会堂。检测范围见[程序化场景](../client/procedural_scene.md)。

## 批量预览与提交

以下命令把示例工程中道路 5 两端的坡道各改为 110 米，调整一栋楼的高度并移动一棵树。两次调用复用同一份 JSON 数组。

```sh
edits='[
  {"kind":"roads","id":5,"set":{"ramp_length":110}},
  {"kind":"buildings","id":"r1-0-minus-b0","set":{"height":12}},
  {"kind":"trees","id":"r1-0-minus-t0","move":[1,0]}
]'
"$cli" "$project" apply --dry-run <<< "$edits"
"$cli" "$project" apply --output .local/edited.movara.json <<< "$edits"
```

`apply` 按数组顺序执行下表中的操作，最后检查整批结果。移动道路时，周围建筑和树木保留原位。`changes` 列出净变化，每项包含对象类型、ID 和动作。更新项的 `fields` 列出字段名，`values` 给出各字段的 `before` 和 `after`，缺失值显示为 `null`。`--dry-run` 输出计数、修改后的 `project` 和 `scene` 以及 `preview` 摘要。`--output` 写出新的 `*.movara.json` 和 `*.scene.json`，任一目标已存在时拒绝写入。原生命令出错时在标准错误中输出带 `error` 字段的 JSON，退出码为 2。

需要确认预览与实际写出一致时，先审查候选结果，再将返回的 `preview` 值传给 `apply --output NEW.movara.json --expect-preview TOKEN`。摘要覆盖读入的工程和外观 JSON、按序操作及修改结果。任一内容不匹配时拒绝写出。摘要不包含 GLB 文件内容，也不替代文件锁。

带有静态模型的工程只可另存到原目录。客户端从工程目录下的 `models/` 读取模型，原生命令检查实例字段和引用范围，模型文件内容与摘要由客户端验证。

## 编辑格式

每项指定 `kind`、`id` 和一个操作。

| 操作 | 参数与效果 |
| --- | --- |
| `add` | 填写除 ID 外的完整记录。道路和模型分别使用正整数 ID。建筑、广场和树木共用唯一字符串 ID。 |
| `set` | 按字段修改已有记录，保留 ID。坐标数组和轮廓按整个字段替换。 |
| `move` | 按 `[dx, dy]` 平移道路两端、树根、模型原点或轮廓的所有顶点。 |
| `place` | 按源道路、平面里程、左右侧及退距摆放已有树木或模型。 |
| `fill` | 使用 `kind: "scene"` 与 `id: 0`，按当前道路和已有占地补充街景。 |
| `delete` | 取值为 `true`，移除对应记录。删除主路会同时删除其支路。 |

工程与场景设置使用 `id: 0` 和 `set`。`project` 可修改 `grid`，`scene` 可修改 `seed`、`asphalt`、`streetscape` 和 `bridges`。

`fill: {}` 补齐所有地面道路两侧的树木和建筑，并启用 `streetscape`。使用 `{"road":4,"buildings":false}` 只在道路 4 补树。`trees` 和 `buildings` 默认均为 `true`。选址按道路 ID 排序，沿直线或弧线按两侧实际路幅计算，避让全网道路及现有广场、树木、建筑。静态模型缺少占地数据，需单独核对。已放置对象保持原位。

`junctions` 返回正交地面路口的位置、两条道路 ID 和各入口车道的可选方向。`roads.turns` 中每项指定另一条道路 `cross`、带符号车道 `lane` 和允许方向 `allowed`。车道编号从内侧 1 开始，负数沿参考线，正数沿反向。省略的车道采用默认规则。`set` 会替换该道路的完整规则数组，传空数组可清空。以下命令将花园街区道路 1 在道路 3 交点的正向入口改为直行专用。

```json
[{"kind":"roads","id":1,"set":{"turns":[{"cross":3,"lane":-1,"allowed":["straight"]}]}}]
```

以下操作将一棵树放在道路 1 起点向前 40 米、右侧行车道外缘以外 5 米的位置。

```json
[{"kind":"trees","id":"r1-0-minus-t2","place":{"road":1,"station":40,"side":"right","setback":5}}]
```

`side` 可取 `left` 或 `right`，以里程增长方向为准。`setback` 为非负水平距离。默认采用该里程的道路高程，可用 `elevation` 指定绝对高程。操作按当前批次中此前修改后的道路求值，只写入坐标。放置前需另行核对地面、净空和占地，尤其是桥侧。

`roads` 使用 `start`、`end`、`forward`、`reverse`。可选的 `bend` 是以参考线左侧为正的弓高，绝对值上限为弦长的 35%。`elevation` 为 0 或 5 至 50 米。`ramp_length` 指每端坡道的长度，默认 0 表示全程等高。设置坡道时，单端长度至少为桥高的 15 倍，至多为参考线长度的一半。

`buildings` 使用 `footprint`、`elevation` 和 `height`。`plazas` 使用 `footprint` 和 `elevation`。轮廓按边界顺序列出 XY 顶点，末尾省略首点。`trees` 使用 XYZ 根部 `position`、`height` 和 `crown_diameter`。

`models` 操作已导入的静态 GLB 实例。先用 `inspect` 读取实例编号与 `asset` 摘要。可通过 `add` 复用原工程中已有的资源，或用 `set` 修改 XYZ 坐标 `position`、以度为单位的朝向 `yaw`、统一缩放 `scale` 和六位十六进制颜色 `tint`。实例操作保留原始网格。以下编辑要求工程中已有编号为 1 的模型。

```json
[
  {"kind":"models","id":1,"move":[2,3]},
  {"kind":"models","id":1,"set":{"yaw":90,"scale":1.2,"tint":"ffdead"}}
]
```

## Python 网格生成器

[`scripts/scene.py`](../../../scripts/scene.py) 用 Python 标准库生成和更新轴对齐的 v1 网格街区。

### 新建与检查

在仓库根目录执行以下命令。第一条检查随附的[示例工程](../../../assets/examples/district.movara.json)和[外观配置](../../../assets/examples/district.scene.json)。第二条在本机新建相同的街区。两个目标文件中有任意一个已存在时，`init` 会报错。

```sh
uv run --no-project python scripts/scene.py assets/examples/district.movara.json validate
uv run --no-project python scripts/scene.py .local/demo.movara.json init --seed 7
```

示例由两横两纵四条双向街道构成，外缘另有一座高架桥和一段独立圆弧路。每条路每方向一条车道。两处广场通向人行道，两侧各有一排行道树。命令成功时输出 JSON 计数。

```json
{"roads": 6, "plazas": 2, "buildings": 65, "trees": 139}
```

### 批量编辑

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

也可以把数组保存为 UTF-8 文件，用 `apply edits.json` 读取。脚本在整批通过检查后更新原文件。输入或几何错误会在标准错误中给出原因，退出码为 2。

### 生成与保留手工调整

对已有 `grid: true` 工程执行 `generate` 时，脚本按道路 ID 和交点顺序布置地面直路两侧的建筑和树木。在横向道路的相邻交点之间，扣除路口后长度至少 85 米时，北侧预留广场。种子与物件 ID 一起决定建筑和树木的尺寸。缺少外观文件时使用种子 7。

`generate` 保留已有记录，补齐可用空位，包括之前删除的候选物件。`apply` 则用修改前的道路和种子重算原始布局。与原布局完全一致的物件随道路更新。手工改过的记录和本批编辑的物件优先保留，原布局中已删除的 ID 继续跳过。移动道路后若与保留的物件冲突，可在同一批次一起移动这些物件。

`validate` 只读检查 ID、几何、路口间距和占地。脚本支持与坐标轴平行的直路和弦，按较宽一侧的车道总宽向两侧预留路幅，另留 3 米人行道。高架桥保留地面投影，圆弧按弓高向外扩展检查范围。物件采用轴对齐包围盒，树木按冠幅计算，部分实际可用的空隙会被跳过。正式路网以[道路工程](../client/road_editor.md)编译结果为准。静态模型占地、路口视距和车辆碰撞需另行核对。
