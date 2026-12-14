# 通用场景事件系统

本文定义 Movara 内置的通用场景事件系统（Scenario Event System），包括三要素数据模型、触发条件体系、目标解析策略、动作集合、确定性执行时序以及跨端控制接口。

本系统与 [事件与回调](../python-api/events.md) 分工明确：事件与回调负责将仿真中已经发生的领域事实交付给外部脚本，通用场景事件系统负责在 `movara-core` 内部按声明式规则触发并执行交通与环境干预。两者通过领域事件衔接。

## 设计目标

1. **三要素统一抽象**：将任意交通突发事件、局部天气突变与信号故障统一拆解为**触发条件（`Trigger`）**、**作用目标（`TargetSelector`）**与**执行动作（`EventAction`）**三部分，避免为单一场景硬编码独立分支。
2. **双入口同源执行**：客户端 Debug 调试面板与 Python SDK、`scenario.json` 科研剧本共享同一套内核 `EventEngine`。调试面板按钮仅注册预设的手动事件，不维护独立的场景逻辑。
3. **写实与调试模式显式可控**：通过目标解析策略区分“仅使用当前真实存在的周边主体”与“无合规主体时在安全位置自动生成”。科研统计与高危交互演示在同一套动作实现下保持各自语义清晰。
4. **确定性与可复现**：事件条件求值、目标筛选与临时主体生成均运行在固定逻辑步内，使用基于运行种子与事件标识派生的独立随机源，确保相同输入与种子在无头批跑与客户端中结果一致。

## 核心架构：Trigger + Target + Action

一条场景事件由 `ScenarioEvent` 描述，由内核中的 `EventEngine` 统一管理与推进。

```text
ScenarioEvent
├── id: String                  # 运行期内唯一事件标识
├── trigger: Trigger            # 何时触发（支持时间、空间、运动学、相对交互、事件链与逻辑组合）
├── edge: TriggerEdge           # 触发边沿语义（Rising 上升沿 / Level 电平持续）
├── max_fires: Option<u32>      # 最大触发次数（默认 1，None 表示不限次）
├── cooldown_s: f64             # 连续两次触发之间的最小冷却时间（秒）
├── target: TargetSelector      # 作用对象角色、空间过滤与解析策略
└── action: EventAction         # 触发后执行的原子干预动作
```

### 触发边沿与生命周期

每条注册到 `EventEngine` 的事件维护独立的运行时状态：

- `prev_condition: bool`：上一逻辑步的条件真值，用于上升沿判定。
- `fire_count: u32`：累计触发次数，达到 `max_fires` 后自动进入 `Exhausted` 终态。
- `last_fire_time_s: Option<f64>`：上次触发的逻辑时刻，用于 `cooldown_s` 冷却检查与事件链延时计算。
- `last_completed_time_s: Option<f64>`：上次动作完成时刻，供下游 `AfterEvent` 衔接。

边沿语义说明如下：

- `TriggerEdge::Rising`（默认）：条件由 `false` 变为 `true` 的那个逻辑步触发一次。适合进入区域、超过阈值等一次性触发。
- `TriggerEdge::Level`：条件为 `true` 且满足冷却间隔与次数上限时持续可触发。适合周期性干预或持续监控场景。

### 逻辑步执行时序

`EventEngine` 嵌入 `movara-core` 的标准单步推进流程，在命令处理之后、常规微观交通决策之前求值并注入覆盖意图：

1. **命令消费**：处理本步收到的 `RegisterScenarioEvents`、`TriggerScenarioEventNow`、`CancelScenarioEvent` 以及外部主车同步与常规控制命令。
2. **事件触发与动作激活**：按注册顺序检查所有活跃事件的 `Trigger`。满足条件且通过冷却检查后，按 `TargetSelector` 解析目标并激活 `EventAction`，产出 `ScenarioEventTriggered` 或 `ScenarioEventSkipped` 领域事件。
3. **活跃动作推进**：推进跨多步的持续动作（例如天气渐变、前车急刹保持、信号锁定倒计时与切道覆盖），动作结束时恢复默认控制并产出 `ScenarioEventCompleted`。
4. **交通决策与运动更新**：常规车辆、非机动车与行人推进一个逻辑步，被事件覆盖的主体优先执行事件注入的控制意图，且仍受底层扫掠碰撞安全护盾与真实物理接触约束。
5. **接触检测与快照产出**：统一检测接触与违规，将本步产生的场景事件记录写入 `StepResult` 与 `SimulationSnapshot`。

## 触发条件体系（`Trigger`）

触发条件覆盖常见驾驶模拟、主动安全测试与交通流实验场景，按功能分为七类。

### 1. 手动与时间触发

| 条件变体 | 参数 | 语义与典型用途 |
| :--- | :--- | :--- |
| `Manual` | 无 | 仅响应 `TriggerScenarioEventNow { event_id }`。供客户端 Debug 面板与交互式脚本按需触发 |
| `AtTime` | `time_s: f64` | 逻辑仿真时钟达到或超过指定秒数时触发 |
| `AfterDelay` | `delay_s: f64` | 自事件注册起经过指定秒数后触发 |

### 2. 空间与路网位置触发

空间触发默认带可选高程约束 `z_range: Option<(f64, f64)>`，避免立交桥与隧道上下层误触发。

| 条件变体 | 参数 | 语义与典型用途 |
| :--- | :--- | :--- |
| `EnterZone` | `subject`, `shape: ZoneShape`, `z_range` | 主体进入指定圆形、朝向矩形或多边形区域。适用于高速团雾区、桥面暗冰区与施工路段入口 |
| `LeaveZone` | `subject`, `shape: ZoneShape`, `z_range` | 主体离开指定三维空间区域。适用于驶出隧道或离开施工区后恢复晴朗天气 |
| `ReachRoadStation` | `subject`, `road_id`, `s_m`, `lane_id`, `tolerance_m` | 主体沿 OpenDRIVE 道路参考线到达指定桩号（可选限定车道）。适用于按道路里程精确编排事件 |
| `NearJunction` | `subject`, `junction_id`, `radius_m` | 主体与指定路口中心水平距离小于等于 `radius_m`。适用于路口鬼探头或信号故障触发 |

> [!NOTE]
> `ReachRoadStation` 依赖 OpenDRIVE 道路桩号拓扑。在不具备 OpenDRIVE 路网的内置简易地图上注册该条件时，内核返回明确的配置校验错误，不静默忽略。

### 3. 运动学与驾驶状态触发

| 条件变体 | 参数 | 语义与典型用途 |
| :--- | :--- | :--- |
| `SpeedRange` | `subject`, `min_mps`, `max_mps` | 主体车速落入指定区间。常与空间条件组合，过滤静止或低速停等状态 |
| `StandstillDuration` | `subject`, `duration_s`, `speed_threshold_mps` | 主体连续静止时长达到阈值。适用于堵车加塞或绿灯起步干扰场景 |
| `TraveledDistance` | `subject`, `distance_m` | 主体累计行驶里程达到指定值 |

### 4. 主体间相对交互触发

| 条件变体 | 参数 | 语义与典型用途 |
| :--- | :--- | :--- |
| `RelativeDistance` | `subject`, `other`, `max_distance_m`, `longitudinal_only` | 两主体之间的欧氏距离或沿车道纵向净距低于阈值 |
| `TimeToCollision` | `subject`, `other`, `max_ttc_s` | 沿当前速度方向投影的碰撞时间（TTC）低于阈值。适用于极限切入与鬼探头精确时机对齐 |
| `TimeHeadway` | `subject`, `other`, `max_thw_s` | 跟驰车头时距低于阈值。适用于高速近距离跟车时的前车急刹测试 |

### 5. 环境与信号状态触发

| 条件变体 | 参数 | 语义与典型用途 |
| :--- | :--- | :--- |
| `SignalStateIs` | `junction_id`, `direction`, `state` | 指定路口某方向信号灯进入目标相位（红灯、黄灯或绿灯）时触发 |
| `WeatherMatches` | `min_precip`, `max_visibility_m`, `min_road_wetness` | 当前环境状态满足指定降水、能见度或路面湿滑阈值时触发 |

### 6. 事件链与组合逻辑

| 条件变体 | 参数 | 语义与典型用途 |
| :--- | :--- | :--- |
| `AfterEvent` | `event_id`, `phase: EventPhase`, `delay_s` | 在上游事件达到 `Triggered`、`Completed` 或 `Skipped` 状态并延时 `delay_s` 后触发，用于构建多阶段复合剧本 |
| `AllOf` | `Vec<Trigger>` | 全部子条件同时成立（逻辑与） |
| `AnyOf` | `Vec<Trigger>` | 任一子条件成立（逻辑或） |
| `Not` | `Box<Trigger>` | 对子条件取反（逻辑非） |

### 7. 远期预留触发扩展

以下条件纳入结构演进规划，待对应子系统完善后按需开放，无需破坏既有事件格式：

- `LaneChangeStarted`：监测指定主体开始换道并跨过车道中心偏移阈值。
- `VisibilityOccluded`：将静态建筑和车辆遮挡纳入声明式触发条件。当前 OpenDRIVE 内核提供独立的[车辆遮挡查询](#车辆遮挡下的行人突现)。
- `DriverInputThreshold`：监测人类驾驶主车的方向盘转角、制动踏板或接管事件。
- `OffRoadOrViolation`：监测压实线、闯红灯或驶出可通行区域等违规事件。

## 目标解析与双模式策略（`TargetSelector`）

触发条件满足后，内核依据 `TargetSelector` 确定动作的承载对象。

### 目标角色（`TargetRole`）

- `Ego`：当前主车。
- `LeadVehicle`：主车所在车道前方的最近车辆。
- `AdjacentVehicle { side }`：主车左侧、右侧或任意侧相邻车道内的候选车辆（`LaneSide::Left | Right | Either`）。
- `RoadsidePedestrianOrCyclist`：主车前方路段侧边处于常规行走或骑行状态、可安全切入过街的行人或非机动车。
- `EntityById(EntityId)`：显式指定某一实体编号。
- `WorldLocation`：面向世界全局或路网设施的动作（天气渐变、局部路面微区、道路抛洒物、路口信号覆写）。

`TargetFilter` 提供通用的空间约束字段：`min_distance_m`、`max_distance_m` 与 `ahead_only`。

### 两种目标解析策略（`TargetResolution`）

| 策略 | 适用场景 | 解析行为 |
| :--- | :--- | :--- |
| `ExistingOnly`（默认，写实模式） | 科研对照实验、自然交通流暴露评估 | 仅从当前场景已有的合规主体中按确定性优先级筛选。若无满足条件的主体，则跳过本次触发并记录 `ScenarioEventSkipped { reason: "NoQualifyingTarget" }`，绝不凭空生成主体 |
| `ExistingOrSpawn`（调试与强复现模式） | 客户端 Debug 面板手动测试、定向高危边缘场景复现 | 优先复用现有合规主体。若周围无可用主体，则依据当前道路几何在主车视野内、满足最小净距的安全位姿自动生成临时主体执行动作，并在 `ScenarioEventTriggered` 中标记 `spawned_ephemeral = true` |

### 临时主体安全生成规则

当 `ExistingOrSpawn` 触发自动生成时，内核强制执行以下安全校验：

- **车辆生成**：必须落在合法邻近车道或同车道前方中心线上，与主车及周边车辆的纵向净距和 OBB 包围盒均无重叠。
- **行人或非机动车生成**：必须落在主车前方安全距离外的路缘或人行道侧，且与主车之间保留合理反应时间窗口。
- **抛洒物生成**：落在主车前方车道中心线或指定三维位姿，且不与现有实体静态重叠。
- **回退与清理**：若因极端拥堵或道路几何受限找不到合法生成位姿，内核放弃本次生成并产出 `ScenarioEventSkipped { reason: "NoSafeSpawnPose" }`，绝不强行重叠刷出实体。临时生成主体在动作结束后自然融入常规交通流或安全离场。

## 动作体系（`EventAction`）

动作分为主体交互动作与世界环境动作两类，均复用 `movara-core` 既有底层运动、换道、环境与信号模块。

### 主体交互动作

| 动作 | 适用目标 | 关键参数 | 执行机制 |
| :--- | :--- | :--- | :--- |
| `SuddenCross` | `RoadsidePedestrianOrCyclist` 或 `EntityById` | `speed_mps`, `allow_cyclist` | 驱动符合条件的路边行人或非机动车横穿道路，期间保留制动与碰撞判定，结束后回到对侧人行道 |
| `CutIn` | `AdjacentVehicle` | `side`, `target_speed_mps`, `post_brake_mps2` | 现有车辆和临时生成车辆均需满足[换道许可](network.md#换道许可)与切入间距。目标车辆打灯后沿 S 曲线并入主车车道，可选并入后制动 |
| `HardBrake` | `LeadVehicle` 或 `EntityById` | `decel_mps2`, `target_speed_mps`, `hold_s` | 强制前车以指定减速度紧急制动至目标车速并点亮刹车灯，维持 `hold_s` 秒后自动释放控制权恢复常规跟驰 |

### 车辆遮挡下的行人突现

OpenDRIVE 的 Rust 接口 `OpenWorldTraffic::pedestrian_occluder_by_id(vehicle_id, pedestrian_id)` 接收观察机动车和行人的 ID。视线畅通时返回 `Ok(None)`，有遮挡时返回 `Ok(Some(id))`，其中 `id` 为沿视线最先遇到的机动车。相同距离取较小 ID。任一 ID 无效或类型不符时返回错误。

[视线判定](../../../crates/movara-core/src/road_network/visibility.rs) 取观察车高度的 80% 和行人身高的 60% 作为眼点与躯干采样点。两点连线与其他机动车的有向矩形及高度区间同时相交时判为遮挡。车身按当前朝向竖直放置，行驶和停驶车辆均参与。单条视线只代表躯干采样点，静态建筑、玻璃透光和人体可见面积不在计算范围内。

实验先用 `EntityById` 和 `ExistingOnly` 指定现有行人，注册手动 `SuddenCross`。查询确认指定车辆遮挡该行人后，提交 `TriggerScenarioEventNow`。行人沿既有横穿路径连续移动。`MovaraNative` 按[感知与反应](agents/braking.md#感知与反应)决定何时能使用行人的位置和横穿方向。接触检测始终采用实际运动。

[对照实验](../../../crates/movara-core/tests/occluded_crossing.rs) 使用种子 0、步长 0.02 秒。观察车以 4 米/秒行驶，行人以 3.2 米/秒从路肩停车前方横穿。第 39 步结束时视线恢复，第 40 步观察车开始制动。保持观察车和行人的初始位置不变，移除停放车辆或将其抬高 6 米，观察车均在第 1 步制动。将同一观察车的反应延迟单独增至 1.5 秒，车辆在 0.78 秒发现行人，2.28 秒请求制动，约 2.46 秒发生接触。接触前车速约 3.19 米/秒。以下命令同时检查重复轨迹和移动车辆驶离视线的情况。

```powershell
cargo.exe test -p movara-core --test occluded_crossing -- --nocapture
cargo.exe test -p movara-core --lib visibility
```

### 世界与设施动作

| 动作 | 适用目标 | 关键参数 | 执行机制 |
| :--- | :--- | :--- | :--- |
| `SpawnHazard` | `WorldLocation` | `kind`, `ahead_distance_m`, `pose` | 在主车前方指定距离或固定三维坐标处投放 `RoadHazard`（纸箱碎片、施工锥桶、掉落货物或路面坑洼），复用道路异常碰撞与 NPC 绕行逻辑 |
| `WeatherTransition` | `WorldLocation` | `target: EnvironmentState`, `transition_s`, `surface_patch` | 在 `transition_s` 秒内将全局环境平滑插值至目标状态（团雾、暴雨、降雪与路面湿滑），可选同步注入局部低附着 `SurfacePatch`（积水、暗冰或油污微区） |
| `SignalOverride` | `WorldLocation` | `junction_id`, `override_mode`, `duration_s` | 覆写指定路口的信号控制状态（锁定全红、锁定南北绿灯或锁定东西绿灯），持续 `duration_s` 秒后自动恢复该路口先前的自动调度模式 |

### 远期预留动作扩展

- `WeatherZone`：在三维空间体范围绑定局部气候，主体进入时触发局部团雾或降水，驶出时自动恢复全局基准天气。
- `YieldViolation`：命令路口侧向来车在红灯或无路权状态下强行冲入冲突区。
- `EmergencyVehicleApproach`：在后方车道生成鸣笛闪灯的应急车辆并触发沿途社会车辆向两侧让行。
- `VehicleBreakdown`：令指定车辆开启双闪并减速停靠在当前车道或路肩，形成持续静态阻塞。

## 核心数据与跨端接口规范

### Rust 核心类型定义（`crates/movara-core/src/events.rs`）

所有事件结构支持 `serde` 序列化与反序列化，作为 Rust 内核、`scenario.json`、Server JSON 协议与 Python SDK 的统一契约：

```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScenarioEvent {
    pub id: String,
    pub trigger: Trigger,
    #[serde(default)]
    pub edge: TriggerEdge,
    #[serde(default = "default_max_fires")]
    pub max_fires: Option<u32>,
    #[serde(default)]
    pub cooldown_s: f64,
    pub target: TargetSelector,
    pub action: EventAction,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TriggerEdge {
    #[default]
    Rising,
    Level,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TargetResolution {
    #[default]
    ExistingOnly,
    ExistingOrSpawn,
}
```

### 命令与领域事件（`crates/movara-core/src/schema.rs`）

跨层控制通过三类命令与三类领域事件完成闭环：

```rust
// Command 变体
RegisterScenarioEvents { events: Vec<ScenarioEvent> },
TriggerScenarioEventNow { event_id: String },
CancelScenarioEvent { event_id: String },

// DomainEvent 变体
ScenarioEventTriggered {
    event_id: String,
    target_id: Option<EntityId>,
    spawned_ephemeral: bool,
},
ScenarioEventSkipped {
    event_id: String,
    reason: String,
},
ScenarioEventCompleted {
    event_id: String,
},
```

### `scenario.json` 场景文件集成

Python 的 `ScenarioConfig.to_json` 写出实验条件。`movara-server --scenario scenario.json --lockstep` 在内置路口加载该文件。加上 `--scene assets/examples/district.movara.json` 可在花园街区运行。工程文件决定路网，实验文件决定初始条件。

服务器按命令行、实验文件、内置默认值的优先级解析 `--seed`、`--dt`、`--traffic-model`。内置路口只接受默认的 `IdmStandard` 占位值，其他跟驰模型需要路网。文件中的 `name` 用于标识实验。`events` 缺省为空列表。

服务器在接受连接前注册事件、设置信号控制器、应用环境并按声明顺序放置路障。天气参数通过核心计算附着系数，路网车辆按环境重新计算初速。实验顶层、环境、路障和信号控制器中的未知字段会使加载失败。重置恢复启动时的配置、路障和事件，不重新读取磁盘。

建议在锁步模式下核对初始快照的 `environment`、`signal_controller`、`hazards` 与各路口信号，再检查首次推进的 `dt`。现有快照未包含完整实验清单，复现时还应保存工程输入、实验文件和命令行覆盖项。

### Python SDK 使用示例

#### 示例 1：进入高速指定路段触发团雾、暗冰与前车急刹链

```python
from movara import LocalSession
from movara.events import Action, EventSpec, Target, TargetResolution, Trigger
from movara.scenario import EnvironmentSpec

session = LocalSession(dt=0.02, seed=42)

# 1. 主车驶入高速指定桩号时平滑切换为团雾并叠加局部暗冰微区
fog_event = EventSpec(
    id="highway_fog_bank",
    trigger=Trigger.reach_road_station(road_id="12", s_m=450.0, tolerance_m=5.0),
    target=Target.world(),
    action=Action.weather_transition(
        environment=EnvironmentSpec(
            sun_elevation_deg=35.0,
            sun_azimuth_deg=45.0,
            weather="Fog",
            precip_intensity=0.0,
            fog_visibility_m=28.0,
            cloud_cover=0.9,
            road_wetness=0.4,
            snow_cover=0.0,
        ),
        transition_s=2.0,
        surface_patch={"center": (470.0, 0.0, 0.0), "radius": 45.0, "friction_scale": 0.25},
    ),
)

# 2. 团雾触发 1.5 秒后，前车急刹至停车（若前方无车则在安全距离内自动生成）
brake_event = EventSpec(
    id="lead_hard_brake_in_fog",
    trigger=Trigger.after_event("highway_fog_bank", phase="Triggered", delay_s=1.5),
    target=Target.lead_vehicle(max_distance_m=60.0, resolution=TargetResolution.EXISTING_OR_SPAWN),
    action=Action.hard_brake(decel_mps2=7.5, target_speed_mps=0.0, hold_s=4.0),
)

session.register_events([fog_event, brake_event])
```

#### 示例 2：写实模式下的路口组合条件与行人鬼探头

```python
from movara.events import Action, EventSpec, Target, TargetResolution, Trigger

approach_cond = Trigger.all_of([
    Trigger.near_junction(junction_id=1, radius_m=35.0),
    Trigger.speed_range(min_mps=8.0),
])

signal_fault = EventSpec(
    id="junction_1_all_red",
    trigger=approach_cond,
    target=Target.world(),
    action=Action.signal_override(junction_id=1, override_mode="HoldAllRed", duration_s=10.0),
)

real_sudden_cross = EventSpec(
    id="real_ped_sudden_cross",
    trigger=Trigger.after_event("junction_1_all_red", phase="Triggered", delay_s=0.6),
    target=Target.roadside_pedestrian(
        max_distance_m=30.0,
        resolution=TargetResolution.EXISTING_ONLY,
    ),
    action=Action.sudden_cross(speed_mps=3.2, allow_cyclist=True),
)

session.register_events([signal_fault, real_sudden_cross])
```

若触发瞬间路口周边没有合规行人，内核不生成虚拟行人，而是发出 `ScenarioEventSkipped { event_id: "real_ped_sudden_cross", reason: "NoQualifyingTarget" }`，便于实验脚本精确统计自然暴露样本。

## 客户端 Debug 面板集成边界

Godot 4 客户端的 `Debug` 浮动面板不实现独立的高危事件脚本，而是作为 `EventEngine` 的可视化控制前端：

1. **模式开关**：面板顶部提供 `Resolution` 切换选项，支持在 `Existing Only`（仅使用周边真实主体）与 `Existing or Spawn`（无合规主体时安全生成，调试默认）之间切换。
2. **预置事件按钮**：启动场景后自动注册一组 `Trigger::Manual` 且允许重复触发的调试事件（行人鬼探头、相邻车加塞、前车急刹、投放抛洒物、团雾突变、路口信号全红）。点击按钮直接发送 `TriggerScenarioEventNow`。
3. **即时反馈**：订阅并显示内核返回的 `ScenarioEventTriggered`（提示命中实体 ID 及是否为临时生成）与 `ScenarioEventSkipped`（提示跳过原因），帮助操作者即时确认场景状态。
