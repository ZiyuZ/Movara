# 从命令行编辑工程

原生命令 `movara-scene` 支持参数化道路工程和街区工程。两者都使用 `*.movara.json`，通过 `version` 区分。命令从标准输入读取修改，向标准输出写入 JSON。失败时向标准错误写入原因。长度以米为单位。

## 参数化道路工程

`blank` 新建 v2 空白草稿。`import` 将 OpenDRIVE 转成内部道路定义并编译检查，成功后才写入新文件。保存的是参数化定义和来源记录，打开时可重新编译。空白草稿的 `network_compiled` 为 `false`，添加道路后才能试跑。以下命令在仓库根目录执行，输出路径需尚未使用。

```sh
cargo build -p movara-scene --bin movara-scene
cli=.cache/target/debug/movara-scene
"$cli" .local/blank.movara.json blank
"$cli" .local/town.movara.json import assets/maps/Town10HD_Opt/Town10HD_Opt.xodr
"$cli" .local/town.movara.json validate
```

`inspect` 输出完整工程。内部 `layout` 保留道路、车道、路口、标线、信号、对象轮廓和横坡参数。`source` 保存原始 XML、版本与 SHA-256，编译读取 `layout` 和路口控制设置 `controls`，重开时校验原文摘要。导入报告中的 `source_only` 统计部分仅存于原文的元素，例如没有有效长度的标线和无法解释的厂商扩展。`import_warnings` 记录导入时的修正及缺少定义的控制器。横坡参与车道、路面、标线和设施定位。过街路径按步行带或横道轮廓编译，详见[路面与设施](road-model.md#路面与设施)。

`apply` 从标准输入接收操作数组。每个批次占用一个撤销步骤。预览、校验和失败的操作保留原文件及其历史。删除最后一条道路后，引用关系完整且没有路口的工程可恢复为空白草稿。

| `kind` | 参数 | 含义 |
| --- | --- | --- |
| `roads` | 字符串 `id`、`set` | 修改 `name` 或整体替换道路类型与限速分段 `types` |
| `street` | 字符串 `id`、坐标对 `start` 与 `end`、可选坐标对 `through`、可选端点数组 `extensions`、布尔值 `crossing` | 整体替换参考线和横道设置。首段有途经点时创建圆弧，省略时使用直线。后续端点依次相切连接。保留名称及限速记录 |
| `move_reference_point` | 字符串 `id`、从零开始的 `index`、米制坐标对 `offset` | 设置[导入控制点](authoring.md#导入道路的控制点)相对原始位置的 XY 偏移。`[0,0]` 恢复原位 |
| `insert_street_point` | 字符串 `id`、参考线里程 `station`（米） | 在自绘道路直段、含贝塞尔段的开放路径或导入道路的当前参考线上插入控制点 |
| `remove_reference_point` | 字符串 `id`、从零开始的 `index` | 删除导入道路的内部控制点并重新求解曲线 |
| `reset_reference_line` | 字符串 `id` | 恢复原始参考线和初始控制点 |
| `split_street` | 字符串 `id`、里程 `station`（米）、正整数字符串 `new_id` | [拆分自绘道路](authoring.md#插点拆分与合并)，终点侧使用新编号 |
| `merge_streets` | 字符串 `id`、`other` | 合并两条共享端点的道路，沿用 `id` 的方向 |
| `detach_street_end` | 字符串 `id`、布尔值 `start`、米制坐标对 `point` | 单独移动共享端点。`start` 为真时移动起点，为假时移动终点 |
| `street_profile` | 自绘道路 `id`、`points` | 用 `[里程,高程,纵坡百分比]` 数组替换[纵断面](authoring.md#纵断面与立体交叉)。首尾里程分别为 0 和道路长度，空数组恢复零高程 |
| `create_highway` | `start`、`end`、`lanes`、`width`、`median`、`shoulder` | 沿分隔带中心线创建[分隔式道路](authoring.md#分隔式道路与中段匝道)。每向 1 至 6 条机动车道，车道宽 2.5 至 5 米，中央间距 1.5 至 30 米，外侧路肩宽 0.25 至 6 米 |
| `pair_carriageways` | 字符串 `id`、`opposite` | 配对起终点对齐的对向直线车行道。传入 `opposite: null` 解除配对 |
| `place_ramp` | `id`、`station`、`merge`、`radius`、`angle` | 在指定车行道的中段里程添加匝道。布尔值 `merge` 为真时汇入，为假时分流。半径 80 至 500 米，圆心角 0.1 至 1.57 弧度，弧长应容纳导流区 |
| `create_ramp` | `id`、`merge`、`radius` | 从自由端添加 180 米直通段和匝道。汇入使用起点，分流使用终点。半径 80 至 500 米 |
| `create_circle` | `center`、`radius`、`width`、`lanes` | 创建[圆形道路](authoring.md#环岛)，圆心为平面坐标对，内缘半径 10 至 500 米，车道宽 2.5 至 8 米，车道数为正整数，默认 1。为控制生成时的内存用量，单条环道最多生成 256 条车道。后续绘制支路时将起点或终点放到内缘圆周 |
| `create_roundabout` | `center`、`radius`、`width`、`arms`、`lanes`、`rotation`、`length`、`crossing` | 批量生成带等距支路的[环岛](authoring.md#环岛)。圆心为平面坐标对，半径、车道宽和支路长以米计。支路数为 3 至 6，环道车道数与 `create_circle` 相同。自动生成的支路每方向取环道车道数，最多 4 条。首条支路方位角自 X 轴逆时针计，单位为度。布尔值控制支路横道 |
| `resize_roundabout` | 环道 `id`、`radius`、可选 `width` | 调整中心岛半径并更新支路接入端。省略 `width` 保留各车道原宽，填写后统一设置各车道宽度 |
| `street_path` | 字符串 `id`、平面坐标对数组 `points`、可选的 `radii` 和 `tangents` | 用至少两个[连续控制点](authoring.md#连续控制点与端点连接)替换该路参考线，保留横道设置。`radii` 按内部点排列，以米为单位。示例 `[12,null]` 指定第一处半径为 12 米，第二处自动倒圆。省略时全部自动计算。点列以首点结尾时闭合道路，半径数组从首角开始，重复点省略。提供 `tangents` 时每个点对应一项，首尾为 `null`。例如 `[null,[0,20,30],null]` 指定中点沿 X 轴正向，入侧手柄长 20 米，出侧长 30 米。单侧模式在三项后追加入侧、出侧引导角，单位为弧度。例如 `[0,20,30,0.2,0]` 仅改变入侧引导方向。该点对应的半径须为空 |
| `prepend_street` | 字符串 `id`、新起点 `start` | 从起点向外[相切续画](authoring.md#相切续画)。已有自动圆角控制点时在首部插入一点并重算圆角 |
| `extend_street` | 字符串 `id`、新终点 `end` | 从末端相切续画。已有自动圆角控制点时在尾部追加一点并重算圆角 |
| `street_crossing` | 字符串 `id`、布尔值 `crossing` | 单独切换自绘道路的路口横道，保持参考线参数不变 |
| `junction_approaches` | 路口 `id`、`approaches` 数组 | 替换各进口的单独设置。每项含道路 `road`、进口方向 `side`（±1）、经过次序 `visit`（从 0 起）、`geometry` 与横道宽度 `crossing`（米，`null` 关闭）。移除一项即恢复该进口默认值 |
| `junction_geometry` | 自动路口 `id`、`geometry` | 设置[路口几何](authoring.md#进口与街角)，例如 `{"clearance":8,"crossing_offset":2,"stop_gap":2.5}`，单位为米。`null` 恢复默认值 |
| `junction_control` | 自动路口 `id`、`control` | `signals` 设置信号控制，`all_stop` 设置全向停车让行，`{"yield":{"road":"2"}}` 设置道路 2 的进口减速让行，`uncontrolled` 取消控制。`{"approaches":{"signs":[{"road":"2","visit":0,"side":-1,"sign":"stop"}]}}` 按进口设置，`side` 取进口车道编号的符号，`sign` 取 `stop` 或 `yield`，未列出的进口无标志。`null` 恢复默认控制 |
| `junction_links` | 自动或导入路口 `id`、数组 `links` | 替换该路口的[手动车道连接](authoring.md#手动连接车道)，空数组移除全部手动连接 |
| `junction_turns` | 自动路口 `id`、字符串数组 `prohibited` | 替换该路口全部禁行方向，空数组恢复全部自动连接。每个进口至少保留一个方向 |
| `imported_turn` | 导入路口 `id`、车道 `from` 和 `via`、布尔值 `allowed` | 设置[导入路口的转向许可](authoring.md#导入路口的转向许可)。两条车道为相邻车道，或汇合再分流时的进口和出口，均用 `road_id`、`section_index` 和 `lane_id` 标识 |
| `street_lane_count` | 字符串 `road`、`side`、`start`、`end`、`count`、`mode` | 从起点的有效车道数逐级变为终点的目标数。里程单位为米，可反向指定。`side` 为 −1（正向）或 1（反向），`count` 为 1 至 4，贯通方式同下 |
| `street_tapers` | 字符串 `road`、带符号的 `lane`、数组 `tapers` | 按参考线顺序替换指定车道的[渐变段](authoring.md#车道渐变与分合流)。例如 `[{"wide":60,"tip":100,"mode":"shared"},{"wide":180,"tip":140,"mode":"inner"}]`。里程单位为米。`mode` 取 `shared`、`inner` 或 `outer`。空数组移除全部渐变 |
| `imported_lane_widths` | 字符串 `road`、车道段索引 `section`、带符号的 `lane`、`points` | 用 `[段内里程,目标宽度]` 数组替换[导入车道的局部宽度](authoring.md#导入车道的局部宽度)控制点。空数组清除该段的局部控制点，保留共享宽度 |
| `imported_seam_width` | 字符串 `road`、车道段索引 `section`、带符号的 `lane`、`width` | 调整该段与下一段共享的接缝宽度，按参考线顺序定位。宽度为 1 至 12 米，`null` 恢复导入值 |
| `street_lanes` | 字符串 `id`、整数 `forward` 和 `reverse` | 设置[正向和反向车道数](authoring.md#自绘道路横断面)，普通道路各为 0 至 4，合计至少 1 条，与共享端点的自绘道路联动。圆形道路的正向车道数与 `create_circle` 相同，反向为 0 |
| `street_walks` | 字符串 `id`、布尔值 `left` 和 `right` | 按参考线方向分别添加或移除两侧人行道 |
| `street_sidewalks` | 字符串 `id`、数值 `left` 和 `right` | 按参考线方向设置左右人行道宽度，单位为米，各为 1 至 12。与共享端点的自绘道路联动 |
| `lane_widths` | 字符串 `road`、带符号的 `lane`、`points` | 用 `[里程,宽度]` 数组替换自绘机动车道或人行道的[宽度曲线](authoring.md#车道变宽与横道)，单位为米 |
| `street_marking_range` | `road`、`lane`、`start`、`end`、`pattern`、`color`、`width` | 仅修改参考线起止里程之间的边界标线，起点小于终点，单位为米 |
| `street_marking` | 字符串 `road`、带符号的 `lane`、`pattern`、`color`、`width` | 设置自绘道路的[纵向标线](authoring.md#道路标线)。`lane` 为 0 时编辑中线。线型可选 `solid`、`broken`、`solid solid`，颜色可选 `white`、`yellow`，单线宽度为 0.05 至 0.5 米 |
| `street_crosswalks` | 字符串 `id`、`auto_width`、`crossings` | 设置路口自动横道宽度，`null` 关闭自动布置。`crossings` 为手动横道的 `[里程,宽度]` 数组，单位为米 |
| `signal_position` | `road`、`id`、`position` | 设置实体安装位置。指定道路或惯性坐标，传入 `null` 恢复跟随控制位置。适用车道保持原值 |
| `signal` | `road`、`id`、`set` | 修改独立信号或标志的 `s`、`t`、`z_offset`、`h_offset`（弧度）、`orientation`（`+`、`-`、`none`）。限速牌 `value` 沿用原单位。停车或让行标志可设置 `priority` 为 `stop` 或 `yield` |
| `road_object` | `road`、`id`、`set` | 修改独立矩形对象的 `s`、`t`、`z_offset`、`hdg`（弧度）、`length` 和 `width`，保留对象身份 |
| `lane_access` | `road`、`section`、`lane`、`access` | 替换该车道段的通行限制。每项含 `s_offset`、布尔值 `allow` 和类别数组 `participants`。从段首按里程严格递增，空数组清除限制 |
| `lane_speeds` | 字符串 `road`、从零开始的 `section`、带符号的 `lane`、`speeds` | 替换该车道段的限速数组。`s_offset` 沿参考线计量，`mps` 为米每秒。空数组清除车道覆盖 |
| `add_road` | `road`、可选的 `index` | 添加完整内部道路定义，字段与 `inspect` 的 `project.layout.roads` 中的记录一致。省略位置时追加到末尾 |
| `remove_road` | 字符串 `id` | 移除道路。批次结束时检查其余道路和路口的引用 |

`junction_links` 中每个元素指定进口道路 `from`、进口车道 `lane`、出口道路 `to` 和出口车道 `target`。道路使用源道路编号，车道使用带符号的整数。例如 `{"kind":"junction_links","id":"auto:1+2","links":[{"from":"1","lane":-2,"to":"1","target":-1}]}` 让道路 1 的正向第二车道也可直行到第一车道。原有自动连接继续生效。导入路口也使用源道路编号。例如在 Town10 HD 的路口 `23`，可添加 `{"from":"6","lane":-1,"to":"7","target":-2}`。自交路口还需用 `visits` 指定进口与出口各自的经过次序。例如 `[0,1]` 表示从第一次经过的进口驶向第二次经过的出口。默认值为 `[0,0]`。

`junction_turns` 使用 `道路编号:经过次序:进口车道编号:方向` 标识一次通行。方向为 `Left`、`Through` 或 `Right`。经过次序沿源参考线从 0 开始，只有自交时才有第二次经过。例如 `{"kind":"junction_turns","id":"auto:1+2","prohibited":["1:0:-1:Left"]}` 禁止道路 1 的 -1 车道在此路口左转。道路切段后仍使用源道路编号。同一进口车道转入支路的多个目标车道时，附加连接在方向前加 `toN`，其中 N 为目标车道编号的绝对值。例如 `1:0:-1:to2:Left` 表示转入支路第二车道的附加左转连接。

### 调整设备与标线

以下操作把控制位置移到 62 米处，灯头独立安装在 65 米处，并调整横道宽度。整批变化共用一次撤销。信号引用仍保留各自的位置。切换到缺少适用车道的路段会使整批操作失败。自动生成的设备通过所属路口进口修改。

```sh
"$cli" .local/signals.movara.json import crates/movara-scene/tests/fixtures/signals.xodr
"$cli" .local/signals.movara.json apply --output .local/signals-edited.movara.json <<'JSON'
[
  {"kind":"signal","road":"1","id":"44","set":{"s":62}},
  {"kind":"signal_position","road":"1","id":"44","position":{"kind":"road","road":"1","s":65,"t":-4,"z_offset":5,"h_offset":0}},
  {"kind":"road_object","road":"1","id":"walk7","set":{"width":4.5}}
]
JSON
```

`position` 也可传入 `{"kind":"inertial","x":65,"y":-4,"z":5,"hdg":0}`。两种位置均可附带 `pitch` 和 `roll`。长度单位为米，角度单位为弧度。编译时使用位置与航向，俯仰和侧倾随工程及交换文件保存。

### 核对标志生效条件

`evaluate-signs` 读取试跑条件，返回各标志对汽车和自行车的生效规则。它使用工程当前修订，保留原文件。以下示例中 46 号牌在下雨时对自行车生效，汽车享有豁免。放晴后两者均无此限制。

```sh
project=.local/signs.movara.json
"$cli" "$project" import crates/movara-scene/tests/fixtures/structures.xodr
echo '{"weather":"Rain","elapsed_s":0}' | "$cli" "$project" evaluate-signs
echo '{"weather":"Clear","elapsed_s":0}' | "$cli" "$project" evaluate-signs
```

- `weather` 使用天气预设。降雨或降雪强度大于零时满足相应条件。雾按能见距离小于 `calendar.fog_below_m` 判断，默认 100 米是试跑参数。
- `calendar.week_start_s` 是试跑起点距周一零点的秒数，默认零。加上 `elapsed_s` 得到当前实验时刻。运行结果独立于主机时区和日期。
- `calendar.windows` 以带时间条件的标志 ID 为键。例如 `{"A":[{"days":[7],"start_s":79200,"end_s":7200}]}` 表示 A 每周日 22 时起至周一 2 时前生效。日期为 1 至 7，省略或空列表表示每天。起止分别包含和排除，跨午夜按起始日判断。多个区间取并集。
- 时间附牌的单个数值无法确定完整的每周起止时段。缺少实验时段的标志返回 `needs_window: true`，对应限制保持未激活。未知标志、非法时段或对普通标志设置时段会返回错误。

### 校验施工车道层

```sh
"$cli" .local/works.movara.json validate
"$cli" .local/works.movara.json validate-roadworks
```

`validate` 按永久层编译。`temporary_layers` 统计带临时层的道路数，`direct_junctions` 统计直接路口数。`validate-roadworks` 在工程副本上启用所有施工段，返回修订标识、车道段、行驶车道、人行道和车道接缝数量。两个命令都保留工程与撤销历史。

施工范围可以在永久车道段内部起止。导入器在切换位置建立接缝，按新起点重算沿程参数。范围内部允许两层使用不同的分段和车道数量。跨层时根据目标层选择连接，并从当前里程重新计算横向偏移。没有临时层、切换位置不支持或目标车道缺失时，命令返回错误。临时层的保留和导出可独立于施工路网校验。

### 静态路网导出

```sh
"$cli" assets/maps/RoadLab.movara.json export-xodr --output .local/roadlab.xodr
"$cli" .local/town.movara.json export-xodr --output .local/town-export.xodr
```

`export-xodr` 从当前工程修订生成新的 OpenDRIVE 1.9 静态路网，目标路径必须以 `.xodr` 结尾。支持 `--expect-base`。输出已有文件时操作失败。结果列出 `base`、`profile`、`output` 和 `warnings`。先检查警告再向其他工具交付。

| 内容 | 交换范围 |
| --- | --- |
| 几何与横断面 | 直线、圆弧、缓和曲线、参数三次曲线、纵断面、横坡、横向形状与分带路面、车道偏移、宽度、方向、标线、限速、高度、材质、通行限制和车道规则。导入的车道边界转换为分段宽度 |
| 路网与设施 | 物理路段、普通路口、直接路口和带步行跨接的虚拟路口、路口组、永久与临时车道层、多前驱与多后继、坐标参考和地图偏移 |
| 信号 | 实体安装位置、逻辑位置、适用车道、标志规则、静态板与可变信息板、依赖、引用、控制器和有效的路口绑定 |
| 对象 | 重复、轮廓与边框、材质、骨架、停车位、对象引用、桥隧、道岔、站台和外部路面引用。文件资源需要单独交付 |
| 明确拒绝 | 空工程、依赖 Movara 专用路径的渐变、零宽端点上的车道连接、依赖内部封闭边的路口 |
| 仅工程保留 | 控制点、覆盖来源、修订、实验状态、未建模属性、实验配时与未识别的厂商扩展。源文件以 `source` 保存。警告列出已统计的未交换元素，未穷举全部属性 |

`validate` 分别统计 `object_repeats`、`object_references`、`road_structures`、`surface_files`、`railroad_switches` 和 `rail_stations`。`surface_files` 统计道路及路口引用次数。缺少控制器定义时工程保留绑定，导出时省略悬空引用并在 `warnings` 中标明路口与控制器。

交换文件为非数值道路、路口和连接标识分配数字，更新相互引用，工程编号保持不变。旧地图可能在路口入口中重复描述反向的人行道和路肩。仅当连接道路的物理车道已记录同一接缝时，才省略这条方向相反的入口记录。输出警告说明数量。

写入前重新导入并编译，比较行驶车道、去向、限速、铺装面、标线和人行道连接。该检查使用 Movara 自身的读取器。XSD 和第三方语义检查需单独执行。保留工程文件用于继续编辑和恢复实验配置。

### 渐变长度初筛

```sh
"$cli" assets/maps/HarborAvenue.movara.json check-tapers 5 --wuhan 60
```

参数为源道路编号和设计速度，单位为 km/h。命令只检查显式制作的渐变段。`station_span_m` 是宽窄两端的参考线里程差。`minimum_m` 和 `shortfall_m` 是[武汉地方标准](road-model.md#中国城市道路的规则依据)给出的标线长度下限和按里程估算的不足量。表中未列出的速度返回 `null`。`marking_extension_m` 是终点标线延长距离。该检查不修改工程。弯道实际标线长度和停车视距需单独复核。

### 点列导入与曲线创建

已有解析曲线的 OpenDRIVE 文件直接使用 `import`。`import-polyline POINTS.json TOLERANCE_M` 供仅有测量点的单段道路使用。输入为按行进顺序排列的米制平面 XY 坐标数组，起终点弦长为 1 至 5,000 米。误差上限由调用方按测量精度给出。

工具固定两端，先检查所有点到直线的距离。超出容差时至少需要五个点，圆心约束在弦的垂直平分线上，按最小二乘法求解。检查点序、半径与最大顶点径向误差。误差只衡量输入顶点，不承诺相邻点间的真实道路形状。无法由单条直线或劣弧解释的输入需要先分段。成功后保留原始点列，`source_fit` 报告容差、最大顶点误差和圆弧半径。直线半径为 `null`。

`draw_curve` 根据作者给出的起点、途经点和终点创建一条圆弧道路。圆弧小于半圆，半径至少 9.5 米。两种入口都创建双向各一车道和两侧人行道，独立保存解析几何。生成的直路和圆弧路均参与[自动路口](authoring.md#自动路口)编译。

```sh
printf '%s\n' '[[0,0],[10,5],[20,6],[30,5],[40,0]]' > .local/survey.json
"$cli" .local/survey.movara.json import-polyline .local/survey.json 0.5
printf '%s\n' '[{"kind":"draw_curve","id":7,"start":[0,0],"through":[20,5],"end":[40,0],"crossing":true}]' |
  "$cli" .local/blank.movara.json apply --output .local/curve.movara.json
printf '%s\n' '[{"kind":"extend_street","id":"7","end":[80,0]}]' |
  "$cli" .local/curve.movara.json apply --output .local/compound.movara.json
"$cli" .local/curve.movara.json lane-station 7 0 -1 8
"$cli" .local/curve.movara.json lane-at-road 7 0 -1 15
```

`lane-station` 的参数依次为编译后的道路 ID、从零开始的车道段序号、带符号的车道 ID 和从车道段入口起算的中心线平面弧长。`lane-at-road` 的最后一个参数改用道路参考线里程。两者都返回 `road_s`、`lane_s`、`lane_length`、三维位置、航向、俯仰、横滚、曲率与宽度。结果定义见[连续车道查询](../core/network.md#连续车道查询)。

参数化工程导入与校验报告的 `lane_joins` 为检查的车道接缝数。`discontinuities` 列出位置间隙超过 1 厘米或航向、俯仰、横滚任一变化超过 0.001 弧度的接缝。每条记录标明两侧车道、道路里程和曲率变化。阈值用于筛查，接缝需要结合源数据和通行方向复核。

### 预览沿程车道变化

在一条正向只有一条车道的自绘道路上，以下修改从 40 米处开始扩宽，到 156 米处达到三条车道。`apply --dry-run` 返回候选工程。`turn_adjustments` 列出随进口外缘移动的禁右转规则和转为自动生成的手动连接。`previous` 和 `current` 表示变化前后的车道引用，`link` 表示转为自动生成的连接。引用无法匹配时，命令返回路口与车道信息。

```json
[
  {
    "kind": "street_lane_count",
    "road": "1",
    "side": -1,
    "start": 40,
    "end": 156,
    "count": 3,
    "mode": "shared"
  }
]
```

将同一组车道命令送入 `review-lanes` 可以在写入前核对路口。每个受影响且有手动规则的自动路口返回候选车道端点 `ports`、自动路径 `automatic` 和规则 `rules`。状态为 `kept`、`remapped`、`automatic` 或 `invalid`。每条规则给出原连接 `before` 和建议连接 `suggested`。失效时建议为空。需要改接时，将相应路口的完整 `junction_links` 或 `junction_turns` 设置追加到原修改数组，再用 `apply --dry-run` 校验整批修改。

### 查询车道区间与路径

`topology` 返回当前工程的 `base` 与 `topology`。其中 `intervals` 给出源车道、编译车道、内外边界、起止里程以及行驶索引 `drive` 或步行索引 `walk`。`open_start` 和 `open_end` 为真表示对应端点宽度为零，查询时排除该端点。普通接缝可同时匹配两段。自动路口的进口与路径见 `arms`、`movements`，导入路口的路径和通行许可见 `imported`。

`boundaries` 为每条几何边界返回一个区间。`key` 给出在源横断面中的功能位置。`left` 和 `right` 为两侧编译车道键，缺少相邻带时为 `null`。`marking` 给出标线编辑目标。

`merge_windows` 按源物理车道的行驶索引分组。每个窗口列出目标索引 `target`、最早和最晚可启动的距离 `first_start`、`last_start`，以及许可区间末端 `end`。距离沿当前车道中心线的行驶方向量取，与源道路参考线里程分开。路径查询把完成并道的位置投影到目标车道。

`motor-path` 从标准输入读取起终点数组。以下示例查询源道路 1 上沿参考线正向通行的第一条车道。里程从源道路起点算起。车道段编号从 0 开始。

```json
[
  {"key": {"road_id": "1", "section_index": 0, "lane_id": -1}, "station": 40},
  {"key": {"road_id": "1", "section_index": 0, "lane_id": -1}, "station": 300}
]
```

结果中的 `path` 采用与交通仿真相同的初始路线规划，按预计通行时间和换道代价比较候选路径。查询遵守进口禁转规则，并检查同向相邻车道的换道权限和可用距离。单条车道禁转时，车辆仍可提前换到允许转向的进口。目的地在同车道上游时，必须有实际回路才能返回。两点有效但不可达时返回 `null`。起终点缺少有效机动车道时返回错误。请在同一 `base` 下用 `intervals` 的 `drive` 查询路径各段的来源。

### 撤销、重做与克隆

新工程分配独立的 `project_id`，初始 `revision` 为 0。`apply`、`undo`、`redo` 成功后修订号递增。三个命令都支持 `--dry-run` 预览、`--output` 另存为新文件，以及在输出路径后追加 `--expect-preview TOKEN` 核对预览。`validate` 返回 `can_undo`、`can_redo` 和当前文件的 `base`。将 `--expect-base TOKEN` 放在操作末尾即可校验输入。两个文件即使工程身份和修订号相同，内容不同也会生成不同的基准令牌。

`clone --output` 从当前修订创建独立工程。`cloned_from` 记录来源工程身份和修订。新工程可以独立打开，保留道路、车道、信号等标识，撤销和重做历史从空栈开始。以下命令接续前面的 Town10 示例。

```sh
"$cli" .local/town.movara.json apply --output .local/edited.movara.json <<'JSON'
[{"kind":"roads","id":"7","set":{"name":"Research approach"}}]
JSON
"$cli" .local/edited.movara.json undo --output .local/restored.movara.json
"$cli" .local/restored.movara.json redo --output .local/reapplied.movara.json
"$cli" .local/reapplied.movara.json clone --output .local/experiment.movara.json
```

v2 编辑范围集中在道路。下文的外观编辑、网格生成、里程查询与 SVG 预览适用于 v1 街区工程。

## 原生命令

在仓库根目录用 Bash 检查[示例工程](../../../assets/examples/district.movara.json)和[外观配置](../../../assets/examples/district.scene.json)。`inspect` 以 JSON 返回 `project` 和 `scene` 的完整内容，便于按 ID 选择记录。缺少同名外观配置时，`scene` 为空对象。

```sh
cargo build -p movara-scene --bin movara-scene
cli=.cache/target/debug/movara-scene
project=assets/examples/district.movara.json
"$cli" "$project" inspect
"$cli" "$project" validate
"$cli" "$project" station 5 57.5
"$cli" "$project" junctions
```

`validate` 使用与试跑相同的[道路编译器](README.md)，同时检查外观选项、物件 ID、尺寸、坐标和轮廓。成功时输出道路、编译后的行车道、广场、建筑和树木数量。道路与物件之间的占地冲突、模型资源、视距和碰撞需另行核对。

新建工程时，`init` 从空的 `grid: true` 工程开始，读取标准输入的编辑数组。地面直路可用端点垂直接入另一条路，也可垂直贯穿。同一路段上可布置多个丁字和十字路口。同向共线且各方向车道数一致的直路可以首尾连接。整批操作完成后需至少有一条可编译的道路。道路工程和外观配置均使用新文件名。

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

[市集命令](../../../assets/examples/crossroads.edits.json)可以作为一批操作交给原生命令行。以下操作需使用新的目标文件名。

```sh
mkdir -p .local
market=.local/market.movara.json
"$cli" "$market" init < assets/examples/crossroads.edits.json
"$cli" "$market" validate --svg .local/market.svg
"$cli" "$market" sight 0 25 1.6 0 60 1.6
```

`validate --svg NEW.svg` 与 `apply --dry-run --svg NEW.svg` 将已编译的当前或候选道路绘制成俯视图。图上包含车道、广场、建筑、树木和自定义转向清单。图中省略外部模型。已有文件保留原样，目标目录须存在。

`sight X1 Y1 Z1 X2 Y2 Z2` 在地图坐标系中检查三维线段，返回 `distance_m`、`visible` 和最近的 `occluder`。命中记录包含类型、对象 ID、距离和坐标。上例在 23 米处命中 `hall`。将两端高度改为 20 米可越过会堂。检测范围见[程序化场景](README.md)。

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

先读两个 JSON 文件，按 ID 选取道路或物件。以下 Bash 示例将道路 1 向北移动 3 米，固定一栋楼的高度，删除一棵行道树，并在街区中心种一棵树。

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

`validate` 只读检查 ID、几何、路口间距和占地。脚本支持与坐标轴平行的直路和弦，按较宽一侧的车道总宽向两侧预留路幅，另留 3 米人行道。高架桥保留地面投影，圆弧按弓高向外扩展检查范围。物件采用轴对齐包围盒，树木按冠幅计算，部分实际可用的空隙会被跳过。正式路网以[道路工程](README.md)编译结果为准。静态模型占地、路口视距和车辆碰撞需另行核对。
