# 场景制作与编译

场景制作回答“这里有哪些道路、设施和物体，它们如何布置”。场景编译将一份确定的工程转成仿真和展示可用的数据。仿真核心在此基础上推进车辆、行人和信号状态。作者可以在没有仿真会话时创建工程，也可以在保留原实验的情况下编辑副本。

| 任务 | 入口 |
| --- | --- |
| 了解空白工程、完整导入与修订管理 | [平台架构](../platform.md) |
| 了解路口切段、边界身份、交通规则与格式交换 | [道路、路口与通行规则](road-model.md) |
| 了解工程、编译器和仿真核心的分工 | [组件边界](#组件边界) |
| 了解图形编辑、试跑和返回草稿的目标 | [工作台设计](../workbench.md) |
| 让工具或 Agent 创建、检查和批量修改工程 | [原生命令行](cli.md) |
| 设计共用编辑操作、空间查询和脚本接口 | [工程编辑与 Agent 接口](authoring.md) |
| 了解源数据、编译路网和场景包 | [工程与产物](#工程与产物) |

## 组件边界

Rust 组件 [movara-scene](../../../crates/movara-scene/src/lib.rs) 使用核心的 OpenDRIVE 解析、几何和 `RoadNetwork` 类型。服务器可直接加载路网。

| 组件 | 负责的数据和行为 | 与相邻组件的约定 |
| --- | --- | --- |
| 工程编辑 | 道路参考线、对象实例、生成参数、对象引用与修订 | 产生可保存的草稿，允许存在尚未解决的设计冲突 |
| 场景编译 | 读取确定的输入，生成路网、检查连通和净空、报告错误 | 成功后交付运行数据，失败时保留源工程与活动会话 |
| [工作台设计](../workbench.md) | 工程操作、选择、平面视图与透视视图 | 按工程修订挂载结果，保存视野与交互状态 |
| [仿真核心](../core/core.md) | 运行路网、逻辑时钟、动态主体、规则执行与记录 | 每个会话绑定具体路网，交通控制通过运行命令进入 |
| [实验接口规划](../python-api/README.md) | 创建或连接会话，控制实验、采集和比较结果 | 明确记录使用的输入与运行参数 |

## 工程模型与编译方向

v3 工程将源参数、编辑历史和交通方案保存在工程层。依赖从 `model` 到 `compile` 再到 `project` 与 `exchange` 逐层构建。编译器只读取源模型和核心类型。`movara-core` 从编译后的 `RoadLayout` 构建 `RoadNetwork`，将显示几何归入 `view`，运行索引由 `CompiledMap` 生成。

[交通方案](../../../crates/movara-scene/src/project/traffic.rs)的 `TrafficPlan` 与 `WeatherPreset` 直接使用核心 `EnvironmentState`。`DriverSettings` 从 `WorldConfig::default()` 取得驾驶参数默认值。服务端的 `ScenarioConfig` 同样使用核心配置，初始路障使用 `RoadHazardSpec`。

[工程模型](../../../crates/movara-scene/src/model/mod.rs)使用核心的道路几何和车道规范。`ProjectLayout` 记录源道路、分隔车行道组和路口定义。`AuthoredRoad.spec` 保存道路物理属性和横断面，参考线控制点、曲线手柄、匝道锚点、环岛和自动路口设置保存在同一条源道路上。`AuthoredLane.spec` 保存车道属性，宽度控制点、接缝目标宽度和多段渐变随车道保存。

[编译模块](../../../crates/movara-scene/src/compile/mod.rs)读取模型和路口设置，解析进口、连接道和匝道，按车道渐变端点切段。`RoadProject::resolved_layout()` 返回核心的 `RoadLayout`。每条物理车道最多带一个 `taper`，`shifted_reference` 标记需要检查弯道内侧折叠的参考线。`RoadNetwork::from_layout` 从物理几何构建路网。`SceneBuild.spans` 记录物理路段对应的源道路和里程。

[工程事务](../../../crates/movara-scene/src/project/build.rs)通过 `ProjectAction::Apply` 接收一批公开的 [LayoutEdit](../../../crates/movara-scene/src/project/commands.rs) 命令。事务在候选工程上依次应用命令，整批编译成功后更新修订与历史。撤销和重做由私有的 [HistoryOp](../../../crates/movara-scene/src/project/history.rs) 恢复几何、道路顺序、路口记录和标线等数据。交换模块从指定修订的编译结果生成 OpenDRIVE。详见[工程编辑与 Agent 接口](authoring.md)。

[直线构造器](../../../crates/movara-scene/src/compile/construction.rs)提供 `straight_road`，[曲线拟合](../../../crates/movara-scene/src/project/construction/fit.rs)提供 `curved_road`。导入时通过 `initial_controls` 选取参考线控制点。`LayoutEdit::JunctionMovements` 使用 `MovementRule` 描述车道间的手动连接。[车道预检与渐变审查](../../../crates/movara-scene/src/project/review/mod.rs)分别返回 `LaneReview` 和 `TaperReview`。

`RoadProject::traffic_plans()` 返回 `TrafficPlanSet`，其中 `plans` 保存方案，`active` 指向当前方案。`RoadProject::export_xodr()` 返回 `XodrExport`，包含 XML 和导出警告。

## 工程与产物

下表说明现有文件入口。新工程按[导入与保存](../platform.md#工程导入与保存)的目标组织内部数据。

| 数据 | 内容 | 身份与生命周期 |
| --- | --- | --- |
| 参数化道路工程 | 参考曲线、断面、车道、连接、设施及可选来源记录 | v3 `*.movara.json`。单文件保存，可独立重开和编译 |
| 外部地图 | OpenDRIVE 路网 | 支持直接编译和[导入参数化工程](cli.md)。导入时保留原始 XML，外部模型与贴图另行管理 |
| 编译路网 | 车道、连接、横断面、设施和运行查询所需数据 | 从特定输入生成。序列化结果的 SHA-256 标识路网内容 |
| 场景包 | `map.movara.scene` 清单及其引用的编译数据 | 读取时校验清单、路网摘要和引用，保留原始依赖 |

源道路可能在多个路口被切成多个运行路段。源对象引用使用工程内的类型和 ID。编译后的车道索引只在对应路网内有效。对象显示名、模型节点名和脚本变量名均可改变。资源摘要标识共享几何，同一份 GLB 可以有多个可独立移动的实例。

## 程序化植被设计

单株记录位置、种类、树种、树高、冠幅、胸径、枝下高度、形态、生成种子、生成器版本和原始资源引用。按字段标明来源与单位。优先使用导入的实测信息，缺失值可根据区域和尺寸推定，或用固定种子在适配的树种与形态中抽样。将匹配结果写入工程，允许人工替换。草、花和灌木可按地块保存分布规则与种子。

候选生成器 EZ-Tree 用于验证树形生成与不同精度的几何。按树种和形态复用原型，近处保留树干、枝叶和风动，远处切换到简化树冠和背景植被。核心使用与生成结果对齐的树干接触体和遮挡范围。远景补全记录独立范围，避免将推定背景用于实验中的通行与视线判定。涉及驾驶视线的实验固定外观资源、风动时间和细节切换规则，参见[视线分析与实验复核](../workbench.md#视线分析与实验复核)。

## 编译与试跑的目标流程

1. 确定输入修订。编辑器可直接提交未保存的草稿。批量工具读取指定文件，客户端从库内取得所需资源。
2. 选择输入路径。参数化工程保存 `ProjectLayout`，编译为 `RoadLayout` 后通过 `RoadNetwork::from_layout` 编译。`load_network` 也可读取 OpenDRIVE 或校验场景包中的路网。
3. 构建运行数据。内存试跑可直接使用 `RoadNetwork`。需要持久化时，`compile_network` 校验序列化往返结果并写入按摘要命名的路网文件。场景包清单和三维产物由导入流程组织。
4. 按实验需要加载当前修订的接触与遮挡几何。透视视图和驾驶视图另行装配外观。道路、建筑或模型加载失败时应标明失败阶段。请求的修订已经变化时，丢弃旧结果。
5. 由会话管理方启动试跑。退出试跑释放临时会话，原工程仍可继续编辑。实验中临时封道、切换灯色等操作遵循[运行事件](../core/scenario_events.md)的时间语义。

## 复现与验证

用[港湾大道](../../../assets/maps/HarborAvenue.movara.json)、RoadLab 和[新街口广场](../../../assets/maps/XinjiekouSquare.movara.json) 分别从源工程与编译包启动会话。在相同种子与时间步长下，[运行验收](../../../crates/movara-scene/tests/traffic_scene_acceptance.rs)逐步对比完整快照。

路网摘要只标识路网。涉及视线、接触或传感器画面的实验还需记录外观配置、模型摘要、生成版本和使用的物理或感知数据。

## 南京新街口广场示例

`XinjiekouSquare` 以铜像为原点，东为 X 正向，北为 Y 正向。铜像的朝向、衣着和执杖姿态参考[孙中山故居纪念馆资料](https://www.sunyat-sen.org/portal/article/index.html?cid=25&id=25513)，基座与总高采用[回迁设计方案](https://news.seu.edu.cn/2010/0331/c5541a49919/page.htm)中的 5.37 米和 11.12 米。实景资料中的绿岛直径为 18 米。示例为演示多车道环岛让行，将岛半径设为 18 米，并以规则街区和近似建筑体量组织商圈。工程用于交通试验与视景演示，尺寸以仿真工程为准。

`Weekday Peak`、`Midday Flow` 与 `Rainy Evening` 分别提供傍晚高峰、日间平峰与雨夜环境。三套方案的主车均从中山南路朝北出发。道路、信号和参与者由运行时绘制，静态建筑和广场由[场景构建脚本](../../../scripts/build_xinjiekou_scenery.py)导出。修改路网后请重新校验并构建模型，以保持空间对齐。
