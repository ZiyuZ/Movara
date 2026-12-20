# 交通信号控制系统与单路口交互设计

本文说明核心与服务器的路口信号控制语义、四种调度模型与视图需求。

## 设计目标

1. **按路口独立状态机**：摆脱全图共用单一相位的限制，使城市多路口地图支持独立配时、干道绿波错峰与局部感应自适应控制。
2. **交通科研标准模型**：在 `movara-core` 内置固定配时、感应控制、干道绿波与最大压力四种经典信号调度模型，全部保持确定性可复现。
3. **全局与单路口交互分离**：客户端顶栏新增独立 `Signals`（信号）面板仅管理全局调度模型与默认参数，单路口配时微调与相位干预只在 2D 视图点击具体路口时弹出专属卡片操作。
4. **跨端查询**。核心与服务器 对信号配置、单路口状态与排队指标采用统一语义。

`Command::SetSignalOverride` 按方向组覆盖灯色，传入 `None` 解除覆盖。行人过街灯由核心统一计算。常规相位使用同向直行灯，分进口控制时取平行轴两个进口的直行绿灯并集。黄灯、全红和保护左转期间禁止新行人进入。快照中 `walk_north_south`、`walk_east_west` 表示过街灯色，行人实际进入横道还要满足剩余通行时间和空间条件。`Command::SetJunctionSignal` 针对指定路口调整配时和 `JunctionSignalOverride`。静态时段条件位于 [sign_schedule](../../../crates/movara-core/src/network/sign_schedule.rs)，运行中的信号与标志状态由 [indications](../../../crates/movara-core/src/simulation/indications.rs) 计算。

## OpenDRIVE 交通标志与警示灯

`RoadNetwork.view.signals` 中的每个标记保留道路参考线里程 `road_s`（米）。`lane_indices` 指向该位置所在车道段的 `driving_lanes` 条目。核心按道路通行规则和 `orientation` 筛选行驶方向，再取各个 `validity` 闭区间的并集与候选车道的交集。省略 `validity` 时保留该方向的全部候选车道。空数组表示没有匹配的行驶车道。

标记的 `sign.kind` 使用下表中的名称。静态编号采用德国目录，适用于 `DE`、`DEU` 和项目中省略国家代码的地图。黄闪警示灯沿用项目示例地图的设备编号。其余标记的 `sign` 为 `null`。

| 类型编号 | dynamic | sign.kind | 电子地图 |
| --- | --- | --- | --- |
| 205 | no | `yield` | 红边倒三角让行标志 |
| 206 | no | `stop` | 红色八角停车让行标志 |
| 274 | no | `speed_limit` | 红圈内显示限速值（km/h） |
| 1000008 | yes | `flashing_yellow` | 随仿真时钟闪烁，周期 1 秒，亮灭各半 |

限速牌要求正数 `value` 和明确的 `unit`（`m/s`、`km/h` 或 `mph`）。核心将数值换算为 `sign.mps`。黄闪警示灯独立于路口红绿灯相位。只有关联到行驶车道的标记参与交通流控制。仅指向 0 号中心线的黄闪灯保留在电子地图中。

### 交通流响应

核心将道路参考线里程转换为沿车辆行驶方向递增的车道里程。自动驾驶车辆与沿车道骑行的两轮车执行以下规则。`ExternalControl` 主车由核心按驾驶输入推进，接触后锁定。`ExternalPhysics` 主车的位置和速度由外部通过 `SyncExternalPose` 提交。表中距离、时长和警示速度为 Movara 的仿真参数。

| 标志 | 行为 |
| --- | --- |
| 限速 | 根据前方限速值、剩余距离、舒适减速度和路面附着提前减速。通过标志后沿用该值，下一块限速牌更新上限。同一道路的连续车道段沿唯一前驱继承限速，在汇合处或道路边界结束继承。 |
| 停车让行 | 标志与停止线在同一里程时，车头目标位于线前 0.5 米。缺少匹配标线时按标志里程停车。允许提前 0.6 米停稳。原地停满 1 秒后解除本次停车约束，仍须遵守信号、行人和冲突区让行规则。 |
| 让行 | 标志位于冲突区入口前 12.5 米至出口之间时，停车让行和让行一侧同等降低优先级。已进入冲突区的车辆优先，双方条件相同时沿用路口属性和实体编号排序。让行牌本身不要求停车。 |
| 黄闪警示 | 在灯前后各 12 米的范围内将目标速度限制在 8 米/秒以内，通过后恢复原有速度规划。 |

入口车道有匹配的横向停止线时，信号停车和红灯右转等待以车头距来车侧边缘 0.5 米为目标。核心沿行车方向从该边缘回退半个车长和 0.5 米，得到车辆中心的目标里程。没有匹配标线时保留车道末端前 1.5 米的原中心目标。使用有标线路口做实验时，停车位置可能影响后续排队与放行时刻，比较轨迹应使用同一版本重新运行。

车辆换道时同时检查两条车道的约束。距车道出口不足 60 米时，车辆提前检查已选定或唯一可行的下一条车道，使连接道入口的停车牌能够在上游生效。

## 核心数据模型（`crates/movara-core/src/signal.rs`）

### 1. 路口信号定义与实时状态

每个受信号控制的路口由唯一整数 `junction_id` 标识（内置环路地图使用默认路口 `0`，OpenDRIVE 地图从包含信号灯的 `junction` 自动提取中心坐标与南北／东西入口车道集合）：

- **相位状态（`JunctionPhase`）**：
  - `NorthSouthGreen`
  - `NorthSouthYellow`
  - `AllRedToEastWest`
  - `EastWestGreen`
  - `EastWestYellow`
  - `AllRedToNorthSouth`
- **单路口配时参数（`JunctionTiming`）**：
  - `ns_green_s`（默认 `14.0` s，范围 `4.0..90.0`）
  - `ew_green_s`（默认 `14.0` s，范围 `4.0..90.0`）
  - `yellow_s`（默认 `3.0` s，范围 `1.0..8.0`）
  - `all_red_s`（默认 `1.0` s，范围 `0.0..5.0`）
  - `offset_s`（默认 `0.0` s，绿波或手动相位差）
- **单路口人工干预（`JunctionSignalOverride`）**：
  - `Auto`（遵循当前全局调度模型）
  - `HoldNorthSouthGreen`（锁定南北绿灯）
  - `HoldEastWestGreen`（锁定东西绿灯）
  - `HoldAllRed`（锁定全红清空）
- **实时排队观测**：每步统计各路口南北与东西入口距停止线 `35 m` 内、车速低于 `1.5 m/s` 的车辆数（`ns_queue`、`ew_queue`）及累计等待时长，用于自适应调度和界面显示。

### 2. 四种全局调度模型（`SignalControlStrategy`）

| 调度模型 | 标识符 | 控制机理 | 适用场景 |
| :--- | :--- | :--- | :--- |
| **固定配时** | `FixedTime` | 按各路口 `ns_green_s / ew_green_s / yellow_s / all_red_s` 与 `offset_s` 固定循环 | 确定性基准对照实验 |
| **感应控制** | `Actuated` | 满足 `min_green_s` 后，若当前放行方向连续 `gap_out_s` 无车流且垂直方向有排队则提前切相位，最长不超过 `max_green_s` | 非均衡车流与低谷减延误 |
| **干道绿波** | `GreenWave` | 按各路口沿主干道投影坐标与 `progression_speed_mps` 自动计算协调相位差 `offset_s`，形成干道连续绿波 | 多路口城市干道协同通行 |
| **最大压力** | `MaxPressure` | 每达到 `min_green_s` 时比较南北与东西相的上下游排队压力差，动态延长高压相或切换至高压相（上限 `max_green_s`） | 高峰拥堵疏导与交通控制科研对比 |

### 3. 信号快照

- `WorldSnapshot.signals` 保留既有 `north_south` / `east_west` 字段（取代表路口状态）。
- `WorldSnapshot.junction_signals: Vec<JunctionSignalSnapshot>`，包含每个路口的 `junction_id`、`x`、`y`、`north_south`、`east_west`、`phase`、`remaining_s`、`timing`、`override_mode`、`ns_queue`、`ew_queue`。
- `WorldSnapshot.signal_controller: SignalControllerConfig`，透传当前全局调度模型与全局参数（`strategy`、`min_green_s`、`max_green_s`、`yellow_s`、`all_red_s`、`gap_out_s`、`progression_speed_mps`）。

## 跨层控制接口

- **Rust Core / Server**
  - `set_signal_controller(config)`：切换全局调度模型与全局默认参数。
  - `set_junction_signal(junction_id, timing, override_mode)`：设置单路口配时与锁定状态（或恢复 `Auto`）。
  - `advance_junction_signal_phase(junction_id)`：立即推动指定路口进入下一个安全切换相位（绿灯切黄灯，再进入全红与垂直方向绿灯）。
- **OpenDRIVE 3D 与 2D 联动**：
  - 3D 场景按三维距离关联最近的路口，再将灯头与附近的 OpenDRIVE 动态信号标记配对。车道匹配要求入口方向与灯头朝向相符、安装高度合理。标记指定单条入口车道时采用该绑定。整排灯头与入口车道数量相同、横向位置吻合且符合标记的车道范围时，按行驶方向从左到右配对。无法可靠匹配时只显示对应灯组的圆灯，避免把左转箭头叠在直行红灯上。
  - 左转专用车道在保护左转方案中采用对应灯组的左转灯色，分进口放行时各车道采用本进口灯色。左转专用灯在绿灯和黄灯时显示左箭头，右转专用灯保留圆形灯。其余车道按灯型偏好显示圆形灯或直行箭头，自动模式在保护左转方案下显示直行箭头。
  - 2D 战术视图在每个 `junction_signal` 位置绘制清晰的路口信号徽章（含红／黄／绿状态与倒计时），支持直接点击交互。

## 客户端 UI 边界

1. **顶栏 `Signals`（信号）面板**：
   - 基于统一 `UiFloatingPanel` 构建（支持下拉弹出与“固定”拖拽）。
   - 仅提供全局调度模型切换（`FixedTime` / `Actuated` / `GreenWave` / `MaxPressure`）与全局参数滑块（最小绿、最大绿、黄灯、全红、绿波车速），不混入单路口控件。
2. **2D 视口单路口相位卡片**：
   - 仅在 2D 视图点击某个路口信号徽章后在邻近位置弹出，展示该路口 ID、南北／东西排队车辆数、当前相位与剩余秒数。
   - 提供该路口独立的南北绿、东西绿、黄灯、全红与相位差调节、一键“切换相位”、相位锁定选项及“恢复自动”按钮。
