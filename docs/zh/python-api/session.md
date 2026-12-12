# 连接与会话

`Session` 表示到一个 Movara 应用实例的连接，封装场景、运行、查询和记录操作。连接已有应用和启动新应用返回相同的操作对象。

统一推进、消息驱动与事件处理见[API 运行模型](runtime.md)。本文定义连接入口、实例生命周期与运行操作。

## 加载 Movara 场景包

使用 `LocalSession.from_scene("maps/Example/scene.movara", seed=42, target_vehicle_count=24)` 直接加载[预处理的路网](../client/asset_pipeline.md#独立地图导入工具)。Python 仅读取清单与路网数据，无需安装 Godot 或提供原始地图。模型参数和场景事件与本地 OpenDRIVE 会话共用同一套接口。

## 本地 OpenDRIVE 交通流

使用 `LocalSession.from_opendrive` 创建路网会话。场景与会话的 `dt` 和 `seed` 需要一致。选择预设会恢复该模型的默认参数，车辆数量单独配置。

```python
from movara import LocalSession, ScenarioConfig

config = ScenarioConfig.from_json("scenario.json")
session = LocalSession.from_opendrive("map.xodr", dt=config.dt, seed=config.seed)
session.apply_scenario(config)
assert session.traffic_model == config.traffic_model
session.step()
```

可选值为 `IdmStandard`、`IdmCautious`、`IdmAggressive`、`Krauss`、`Gipps`、`CarlaTm` 和 `MovaraNative`，具体差异见[跟驰模型](../core/conflict_resolution.md#跟驰模型)。首次推进前调用 `session.set_traffic_model("Gipps")` 会重新计算跟驰初速。首次推进后切换预设时保留当前车速，从下一步开始使用新模型。内置路口不支持切换模型，应用带非默认预设的场景会抛出 `ValueError`。

### 批量车辆控制

本地 OpenDRIVE 与场景包会话支持混合控制。用 `snapshot_array()` 一次读取全部主体，每行包含 15 个双精度值。列名见 `movara.session.ENTITY_STATE_COLUMNS`。类型码 0、1、2、3 依次表示主车、背景机动车、行人和非机动车。快照包含全局真值，观察车的视野需单独处理。

```python
from movara import LocalSession

world = LocalSession.from_opendrive("map.xodr", seed=2026, target_vehicle_count=24)
world.set_traffic_model("MovaraNative")
states = world.snapshot_array()
cars = states[(states[:, 1] == 1) & (states[:, 2] == 0)][:8]
actions = [
    {"vehicle_id": int(row[0]), "acceleration_mps2": float(0.6 * (8.0 - row[14]))}
    for row in cars
]
world.step_with_actions(actions)
```

`step_with_actions` 对整批动作校验后推进一个固定步长。仅 `MovaraNative` 接收非空动作。每辆自动机动车最多提交一条，非有限加速度、无效主体、外部物理主车及不可达车道都会使整批失败，仿真时间保持不变。`acceleration_mps2` 是单步自由行驶提议。跟驰、限速、信号、场景事件和碰撞检查仍可约束它。未提交的车辆沿用内置驾驶逻辑。

可选的 `next_lane_index` 取自当前车道的 `motor_successors`。换道过程中无法设置。选择持续到驶入该车道或切换模型。通过 `traffic_diagnostics()` 中的 `step.agent_action`、`step.requested_speed` 与实际 `speed_mps` 区分输入、约束后的请求和执行结果。

[批量控制示例](../../../python/benchmarks/native_policy.py)使用 NumPy 调速函数，分别统计状态提取、策略计算、提交及仿真耗时。在已安装本地扩展的环境中运行 `python python/benchmarks/native_policy.py map.xodr --agents 0 1 8`。接入真实模型时替换 `policy(batch)`，每行返回一个加速度。示例未加载神经网络，也未生成相机图像。

### 行人设置与可见性

`LocalSession.from_opendrive` 和 `from_scene` 可传入 `pedestrian_model` 与 `target_pedestrian_count`。人数默认为按路网估算，传入 0 可关闭初始行人。运行中可调用 `set_pedestrian_model("SocialForce")`，并通过 `pedestrian_model` 读取当前选择。三种模型及限制见[行人运动](../core/pedestrians.md)。

`world.pedestrian_occluder(vehicle_id, pedestrian_id)` 返回视线上的首辆遮挡车 ID，视线畅通时返回 `None`。无效编号或主体类型会抛出 `ValueError`。该查询可以配合[行人突现事件](../core/scenario_events.md#车辆遮挡下的行人突现)记录首次可见时刻。

### 逐车诊断

`session.traffic_lanes()` 按有向车道索引返回路网目录。每项保留源道路编号、车道段、带符号的车道编号、长度、限速、路口归属和可通行的后继机动车道索引 `motor_successors`。同一份路网只需读取一次。

`session.traffic_diagnostics()` 返回当前机动车列表，包含车辆 ID、步末车道索引、里程、实际速度与最近一次自动控制的 `step`。刚生成或未执行自动控制的车辆该字段为空。读取诊断不会推进仿真。速度用米/秒表示，距离用米表示。

| 字段 | 解释 |
| --- | --- |
| `leader_id`、`leader_gap_m` | 步初最近前车及车身净距，换道时同时检查目标车道 |
| `stop_reason`、`stop_distance_m` | 最近虚拟停车点的来源和距离。远处有停车目标时车辆仍可能加速 |
| `start_speed`、`following_speed`、`nominal_speed`、`requested_speed` | 步初、跟驰提议、计入停车目标后的提议及其他约束后的请求速度 |
| `requested_travel_m` | 进入几何约束前的纵向位移请求 |
| `travel_limited_m`、`path_limited_m`、`swept_clipped_m` | 前车或停车点、跨车道路径检查和最终轮廓扫掠分别扣减的位移 |
| `emergency_braking`、`swept_clipped` | 本步是否触发紧急制动、扫掠裁剪。纯横向裁剪可能不减少纵向位移 |

停车点按信号灯、无灯路口排队、下游堵塞、排队起步延迟、行人、车道冲突、障碍物、标志、换道边界和外部主车分类。该字段只描述最近停车点。判断减速时应同时查看速度提议、车身净距和实际位移。批量导出和两份地图对照见[采集示例](../core/traffic_comparison.md#检查任意导入地图)。

### 单车 Traffic Manager 设置

本地路网会话选择 `CarlaTm` 后可为自动机动车指定速度、跟车距离、信号响应和换道行为。以下示例将 1 号车的目标车速设为车道限速的 80%，并读取下一步的油门、制动和前视路线。

```python
session.set_traffic_model("CarlaTm")
session.configure_tm_vehicle(1, percentage_speed_difference=20, auto_lane_change=False)
session.step()
state = session.tm_state(1)
print(state["control"], state["route"], state["junction"])
```

每次调用 `configure_tm_vehicle` 替换该车的所有覆盖项。使用 `session.configure_tm_vehicle(1)` 恢复全局默认，使用 `session.set_tm_route(1, [])` 恢复自动选路。切换为其他预设会清空这些逐车状态。参数单位与手动路线约束见[逐车接口](../core/carla_tm.md#本地-python-接口)。

## 关键入口

```python
def connect(
    endpoint,
    *,
    control=True,
    queries=None,
    timeout=None,
) -> Session: ...

def launch(
    executable=None,
    *,
    headless=False,
    control=True,
    queries=None,
    timeout=None,
) -> Session: ...
```

以上为关键签名方案。`queries` 是名称到查询描述的映射；查询类型见[数据与控制](data-and-control.md)。

| 参数 | 语义 |
| --- | --- |
| `endpoint` | 明确定位已有应用的连接信息，具体表示随通信接口确定 |
| `executable` | 应用程序路径，省略时按系统 PATH 定位 |
| `headless` | 新应用的启动模式，默认 GUI，设为真时使用无界面模式 |
| `control` | 建立控制或观察模式的连接，默认控制模式 |
| `queries` | 随连接登记的预定义查询，按名称批量返回结果 |
| `timeout` | 连接或启动等待超时；省略时采用有界的默认设置 |

应用定位、启动、就绪检查与连接失败返回具体异常。启动等待超时与控制回合超时分别配置，后者属于运行协议。

### 就绪与连接确认

`launch` 等待应用完成初始化，并取得该实例的连接信息后再建立会话。应用通过启动方指定的就绪回报通道返回实例身份与 endpoint，具体通道随本机通信方案确定。GUI 模式的就绪回报独立于控制台显示。

| 确认内容 | 用途 |
| --- | --- |
| 应用实例身份与 endpoint | 确认实际连接的应用，区分并存实例 |
| 协议版本 | 检查应用与 API 的通信约定，版本不匹配明确报错 |
| 连接身份 | 关联该连接的请求、订阅和诊断来源 |
| 当前运行身份与状态 | 区分未加载、暂停、运行、结束和故障停止 |
| 当前 Tick、状态版本与步长 | 建立时间和查询上下文，未加载时按状态表达 |
| 订阅与查询确认 | 返回注册身份、版本及初始生效边界 |

连接就绪表示可以接收领域操作，场景通过加载操作建立。调用方可以连接已经在运行的应用，初始确认采用相应逻辑边界的状态。连接与启动失败保留已知实例及阶段信息。

## 自动订阅

`control=True` 时，连接建立过程同时登记同步控制订阅。返回的 `Session` 已具有接收控制回合的能力，`session.frames()` 读取该订阅的帧。

`control=False` 时，连接初始登记观察订阅，Python 通过 `session.updates()` 接收批量数据。观察订阅自身保持非阻塞，其他 GUI/API 命令继续遵循共享控制规则。后续可以独立登记必需事件控制回调，只在匹配事件时等待提交。

观察连接也可以显式请求暂停、修改或单步，操作按系统状态执行；观察订阅自身保持非阻塞。精确的逐 Tick 决策使用控制模式。

连接的推进义务由其已有订阅共同决定。事件控制与逐 Tick 控制可以并存，通过同一驱动流程按阶段处理，详见[事件与回调](events.md)。

初始查询与订阅在确认生效边界后返回，避免连接刚返回时漏掉本应等待的首个控制回合。实际 Tick 与注册身份由应用确认。

## 场景与运行

| 操作 | 语义 |
| --- | --- |
| `session.load_scene(path)` | 验证并加载场景，建立新的运行上下文 |
| `session.save_scene(path)` | 保存明确的场景配置 |
| `session.reset()` | 按场景初始条件建立新运行 |
| `session.run()` | 请求连续运行，控制订阅继续参与推进条件 |
| `session.pause()` | 请求在逻辑边界暂停 |
| `session.step(...)` | 在暂停状态执行主动单步实验 |
| `session.terminate()` | 结束当前运行，保留最终状态与原因 |
| `session.start_recording(path, ...)` | 从确认边界开始录制，返回记录身份与起始版本 |
| `session.stop_recording()` | 结束当前录制并确认最终边界及输出结果 |
| `session.save_checkpoint(path)` | 保存允许边界上的完整运行上下文 |
| `session.restore_checkpoint(path)` | 在允许状态恢复上下文，建立可辨识的恢复运行身份 |

加载、重置和单步遵循[系统命令状态约束](../core/execution.md#命令分类与合并规则)。场景文件格式、配置对象和返回类型由场景接口细化。

`save_scene` 保存场景定义，运行中的主体运动与临时接管属于运行状态。将当前状态建立为新场景需要显式转换，恢复完整运行使用检查点。各数据对象的范围见[场景与运行上下文](../core/core.md#状态所有权)。

录制和检查点方法表示相应阶段的接口方向，首轮交付范围见[技术原型方案](../core/prototype.md)。检查点的完整性需要覆盖内核状态与调度上下文，外部策略按自己声明的恢复能力接入。恢复后校验旧请求与身份，内部队列按明确的身份映射规则重建。

## 连接与应用生命周期

`session.close()` 正常断开连接并保留应用。`session.shutdown()` 明确请求应用结束运行并退出。两者都可以用于已有应用或 API 启动的应用，操作对象保持一致。

`Session` 支持上下文管理。正常离开上下文执行 `close()`，应用退出通过 `shutdown()` 明确发起。连接记录实例创建来源，供日志与诊断使用。

存在未完成控制回合时，应先完成提交或明确结束相应运行。断开连接不得隐式提交空动作，未完成回合按控制失败规则处理。

连接关闭前完成的控制回合可以通过明确的订阅结束流程退出。控制订阅结束、生效边界及确认信息由会话协议规定，API 在关闭过程中落实这一规则。

正常关闭时，应用确认注销该连接的新控制参与，既有回合先完成或按显式终止规则取消。关闭结果包含已确认边界，随后释放连接及本地回调资源。其他连接收到共享运行变化时更新自己的状态。

`shutdown` 先取得应用退出确认，随后将对应的连接关闭视为预期结束。退出前应用交付最终状态和未完成请求的取消说明。意外失去连接按连接错误报告，必需控制方的失败沿用运行故障规则。

## 同步与异步

同步接口阻塞等待请求结果或帧通知。异步接口提供对应的等待与迭代形式，使用独立的异步会话类型表达，具体入口名称在异步接口细化时确定。

两种形式共享模式选择、查询注册、回合完成和错误规则。异步等待期间，应用仍保持必需提交的推进条件。
