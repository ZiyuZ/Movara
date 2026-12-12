# 工程筹备计划

本文追踪当前设计与工程筹备阶段的工作项。稳定规范维护在各正式文档中，阶段目标见[路线图](ROADMAP.md)。

## 当前阶段：Phase 2V 交通标志与场景导入

已完成 Rust 核心、Godot 4 统一客户端与 Python SDK 的 Phase 0 至 Phase 2U 全部主干闭环（含 OpenDRIVE 路网、四类纵向行为预设、多路口独立信号控制、环境与道路异常、通用场景事件系统、多座舱与连续地图/驾驶视角）。当前推进 Phase 2V 和场景导入。三维标志与 Phase 2W 共用导入器提供的设施锚点。后续推进 Phase 3（方向盘力反馈、雨刮与 3DGS）。

### 第 1 批：顶层共识与双语基座

- [x] 恢复 Rust 基线并建立 4 个骨架 crate（`movara-core` / `movara-server` / `movara-gdext` / `movara-py`）
- [x] 建立 `zh/` 与 `en/` 平级文档目录并更新 VitePress 导航、构建脚本与 `rumdl.toml`
- [x] 精简 `AGENTS.md`，重写英文 `README.md`、中文 `README.zh-CN.md` 与英文占位 `docs/en/README.md`
- [x] 重写 `docs/zh/requirements.md`、`docs/zh/ROADMAP.md` 与 `docs/zh/TODO.md`

### 第 2 批：Rust 核心设计

- [x] 重写 `docs/zh/core/core.md` 与 `docs/zh/core/execution.md`（双推进模式、简化命令生效时序、外部主车同步、纯 Rust FFB 与局域网同步边界）
- [x] 更新 `docs/zh/core/network.md`（纯 Rust OpenDRIVE、右手 Z-up 与 Godot Y-up 唯一 `CoordTransform`、RoadRunner 地图包）
- [x] 更新 `docs/zh/core/agents/motion.md`、`state.md`、`trajectory.md`（核心行人导航、Jolt 主车物理与纯视觉代理切换）
- [x] 更新 `docs/zh/comparisons.md` 并清理旧 CARLA 绑定假设

### 第 3 批：Godot 4 客户端设计

- [x] 移除旧 `docs/zh/core/gui.md`，重写 `docs/zh/client/README.md` 并新增 `docs/zh/client/architecture.md`
- [x] 明确单程序双视角、数据源桥接、Jolt 主车物理、展示平滑隔离、端内本地标定与 3DGS 可插拔视觉层
- [x] 更新既有工作区与轨迹交互文档路径，明确其作为 Godot `Theme` 参考基线的定位

### 第 4 批：Python API、开发指南与验证方案

- [x] 重写 `docs/zh/python-api/README.md`、`runtime.md`、`transport.md`（PyO3 进程内直连为主、局域网远端连接为辅）
- [x] 重写 `docs/zh/development.md`（工程组织、Windows 工具链、Rust 编译与磁盘优化、双语与文档规范）
- [x] 重写 `docs/zh/core/prototype.md` 与 `docs/zh/core/validation.md`（Phase 0 最小闭环与技术验证计划）
- [x] 同步 VitePress 配置并完成全仓 `just rumdl` 校验

## 后续阶段待办（文档审查通过后启动）

- [ ] 整体审查重写后的正式文档并按反馈微调
- [ ] 配置 Windows `lld-link` 与本地开发工具链（Godot 4.4+、`maturin`、`uv`）
- [x] 启动 Phase 0 最小闭环原型开发与实机验证
- [x] 启动 Phase 1A 纯 Rust OpenDRIVE（1.4–1.8）解析与 RoadRunner `.glb` 地图包动态加载
- [x] Phase 1B：在 OpenDRIVE 外部地图中接入 Jolt 主车驾驶、信号灯相位联动与立交上下层高程接触隔离
- [x] Phase 1C/1D：完成弯道平滑航向角插值、刹车/转向灯语、写实车辆模型、路口跨车道让行与单边界坐标系归一化
- [x] Phase 1E：为 OpenDRIVE 外部地图实现基于真实人行道（`sidewalk`）与斑马线（`crosswalk`）的核心行人导航与过街行为
- [x] Phase 2A：实现 `EnvironmentState` 核心环境真源、快照透传与 Godot 湿滑/积雪路面渲染联动（详见[环境、路面动力学与道路异常设计](core/environment.md)）
- [x] Phase 2B：实现 `SurfacePatch` 局部路面微区、Jolt 主车/NPC 附着系数动力学耦合与真实雷克萨斯三维座舱内饰
- [x] Phase 2C：实现 `RoadHazard` 道路抛洒物实体、运行时投放、NPC 避障与 Python 批量场景注入接口
- [x] Phase 2D：实现 Client/Core 配置分离（`client.json` 与 `scenario.json`）、命令面板 `Open Client Settings`、VS Code 风格融合菜单标题栏、连续环境调节滑块、单屏虚拟外后视镜浮窗与主驾 FOV 调节
- [x] Phase 2E：客户端启动引导页（本机拉起核心 / 连接已有远端核心）、官方 Lucide 矢量图标集、前挡风玻璃抬头显示（HUD）、全局双语切换与经典交通流模型（IDM / Krauss / Gipps）
- [x] Phase 2I：以离线静态冲突图（`ConflictGraph`）+ 底层扫掠 OBB 安全护盾重构通用冲突消解架构（详见[通用冲突消解与底层避障安全架构](core/conflict_resolution.md)）
- [x] Phase 2J：客户端交互式视口组件布局编辑模式与上下文属性浮层（详见[客户端交互式视口组件布局编辑与属性浮层设计](client/hud_layout_editor.md)）
- [x] Phase 2K：基础驾驶交互闭环（自动挡 `P / R / N / D` 与真实倒车灯、`L` 键主动车灯控制、基础驾驶与环境音效、人机共驾方向盘/刹车平滑接管）
- [x] Phase 2L：真实 3D 路灯灯头绑定、恒定像素焦距无拉伸后视镜缩放、响应式自动停靠布局与多座舱切换框架
- [x] Phase 2M：亮暗双主题与 `client/scripts/ui/` 组件底座、实体镜视锥裁剪与滚转角、F2 仪表盘编辑与浮动调试面板、夜间路灯与 NPC 车灯调光、`.cache/cockpit/*.scn` 二进制缓存与家用车座舱接入
- [x] Phase 2N：统一声明式车辆配置（`VehicleProfiles`）与本车/背景车五路统一车灯系统（`VehicleLightRig`）、6 款座舱三面后视镜与贴面双样式仪表盘及 `F2` 按车型微调持久化
- [x] Phase 2O：修复城市信号灯分组、背景车阴影、行人步态、提前打转向灯与手动主车防锁死，新增 3D 右键自由视角、启动视角与暂停选项、天气平滑过渡及自动隐藏标题栏
- [x] Phase 2P：按路口独立信号控制架构、四种交通信号调度模型（固定配时 / 感应控制 / 干道绿波 / 最大压力）、独立全局 `Signals` 面板与 2D 单路口交互卡片（详见[交通信号控制系统与单路口交互设计](core/signal_control.md)）
- [x] Phase 2Q：多车道交通流强化（MOBIL 主动换道、路口前强制换道、排队启动波与细化让行规则）
- [x] Phase 2R：非机动车实体（自行车 / 电动车多样化）与行人跑步动画及多元人群模型接入
- [x] Phase 2S：偏好设置新增纯 2D 轻量模式（`ui.flat_2d_only`，启用时跳过 3D 场景加载），常规模式下 `Tab` 精简为连续地图总览与驾驶视角二元切换
- [x] Phase 2T：CARLA Traffic Manager 交通流基线、运行时车流密度与分模型细粒度参数面板、地图/自由视角滚轮纯缩放重构
- [x] Phase 2U：通用场景事件系统（`Trigger + Target + Action` 统一内核引擎、写实与自动生成双策略、Python SDK 与客户端 Debug 面板统一接入，详见[通用场景事件系统](core/scenario_events.md)）

### 近期工作顺序

- [x] Phase 2V 基础数据与电子地图。解析限速牌、停车让行、让行及黄闪警示灯，按方向与车道有效范围关联路网
- [x] 客户端界面检查。校正最小窗口顶栏、双语启动页、暗色电子地图和双层进度条的文字层级
- [x] 外部场景导入第一步。独立处理 GLB 解析、贴图与 PBR 材质修正、道路碰撞体构建。启动页分开展示总进度和当前阶段进度
- [x] Phase 2V 交通流。按车道里程应用限速、停车让行、冲突让行和黄闪警示规则，覆盖反向车道、跨车道段与多车道场景（详见[交通流响应](core/signal_control.md#交通流响应)）
- [x] 交通流诊断。增加步长与车队对照实验，统一跟驰的前车观测时刻，记录自动车辆执行后的速度变化
- [x] 交通流数值修正。分离反应间隔与积分步长，按前车和道路条件设置初速。对比巡航与跟驰初态下的五档步长、首步制动、最小净距和位移干预
- [x] 交通流配置。客户端切换时恢复基础参数，Python 场景下发模型，客户端、Python 与服务端在首次推进前按配置刷新初速，保留运行中车速
- [x] [SUMO 1.24.0 跟驰与停车](core/sumo.md)。Krauss 与 IDM 支持两种积分方式，8 组独立内核、2 组路网双车原生轨迹共 816 步
- [x] [CARLA 1.0 纵向控制](core/carla_tm.md)。实现逐车目标速度、踏板控制、跟车、前视路线和本地 Python 接口，验证四组直路与两组静止前车轨迹
- [x] [跨地图路权判定](core/traffic_comparison.md#跨地图处理)。按车道拓扑和三维冲突判断无灯路口排队，覆盖坐标变换、重编号、分段连接、旁通及立交，统一使用 `just verify-traffic` 验收
- [ ] 参考模型对照。补齐移动前车急刹、切入、短匝道合流、LC2013 协作换道和 CARLA 原生路口排队实验，分离纵向控制、横向路径及实际动力学误差
- [x] [逐车诊断与场景包对照](core/traffic_comparison.md#检查任意导入地图)。导出前后车关系、停车目标、速度提议、制动和分阶段位移裁剪量，支持原始路网与导入包同步回归
- [ ] 交通流实验复现。补充跨端参数与重置一致性测试，分离交通需求与路径随机流，增加固定出发清单和预热时段
- [ ] 交通流验证。按统一需求和预热条件比较跟驰、排队消散、换道与路口通行，使用独立数据评价流量、速度、间距和制动分布
- [x] [独立地图导入与场景包 v1](client/asset_pipeline.md#独立地图导入工具)。客户端首次转换和命令行共用流程，支持路网与三维分离、校验、缓存、信号灯和路灯锚点、静态灌木分块实例化
- [ ] 场景包验证。补充交通标志锚点、跨机器分发和 GPU 画面对照，验证三维遮挡与可见性
- [ ] 植被扫描与预览。按整株归并树干和叶片，识别占位模型并输出跳过原因，见[场景导入与程序化植被设计](client/vegetation.md)
- [ ] 植被基础生成。独立 Rust 模块按树种、尺寸和种子后台生成树木、灌木与绿篱原型，验证可复现性、变体复用和缓存失效
- [ ] 植被导入替换。默认保留原物，按选项替换可分离实例，保留碰撞代理和 `vegetation` 标签。用三张样图验证遮挡、误识别、分块 MultiMesh 及复载性能
- [ ] Phase 2V 三维展示。关联场景包内已有设施，为缺少模型的标志补充可视化
- [ ] Phase 2W：单信号灯头（Per-Head / Per-Lane）独立相位与灯型配置（支持按 OpenDRIVE 车道功能将左转专用道与直行道精确绑定到对应 3D 信号灯灯头，并支持单个灯头独立控制）
- [ ] 对比车队、行人及座舱模型的首次加载与缓存命中耗时，定位重复解析的资产并验证缓存复用
- [x] 人形资产导入。统一 `SkeletonProfileHumanoid` 骨名、参考姿态、蒙皮与动画轨道，移除运行期骨名兼容分支。见[导入指南](client/asset_pipeline.md)
- [ ] 纯语义地图导入。将核心路网转换为程序化三维网格，复用外部场景包、缓存与加载流程
- [ ] 植被补全。与保留或替换组合，复用纯语义地图和外部场景包的区域、设施及高程，检查道路净空、重复布置和路口视距
- [ ] 后续植被增强。按实测开销引入 LOD 和远景替身，扩展密度、视觉风格、季节、风动与积雪，支持采集时锁定表现
- [ ] Phase 3：接入罗技方向盘输入与纯 Rust DirectInput 力反馈（FFB）、前挡风玻璃雨滴/雨刮，以及 3DGS `.ply` 深度遮挡验证
