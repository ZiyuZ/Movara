# CARLA Traffic Manager 纵向控制与路网行为

`CarlaTm` 用 Rust 计算目标速度、油门和制动。对照版本为 CARLA 1.0 Windows 发行包，源码提交为 [3ea166118d2c](https://github.com/carla-simulator/carla/tree/3ea166118d2c3c094b13b15c5b7a66a9a279998d/LibCarla/source/carla/trafficmanager)。运行 Movara 和执行回归测试都无需 CARLA。重新采集参考数据才需要对应版本的服务器与 Python 包。

## 原生对照

直路采集使用空载 Town10HD_Opt，生成点 82，7 号道路，限速 30 千米/小时，车型为 Tesla Model 3。固定步长 0.05 秒，种子 42，关闭自动换道。车辆先制动 30 步，待车身落地后再交给 TM。

[回归测试](../../../crates/movara-core/tests/carla_reference.rs) 分别检查控制器和车辆运动。回放控制器时，每步输入原生记录的上一步车速，保留 Rust 控制器的历史状态。[四组单车轨迹](../../../crates/movara-core/tests/carla/tm_1_0.csv) 各有 120 帧。去掉每组起始帧后，476 次油门和制动输出的最大绝对误差为 1.45 × 10⁻⁶。

闭环实验从静止起步，后续车速和位置均由 Movara 独立计算。单车比较车速和起点到当前位置的距离，双车比较后车速度和车身净距。表中为每组全部采样点的最大绝对误差。

| 工况 | 速度误差（米/秒） | 位移或净距误差（米） |
| --- | ---: | ---: |
| 按限速行驶 | 0.098 | 0.027 |
| 比限速低 20% | 0.098 | 0.021 |
| 固定 18 千米/小时 | 0.098 | 0.021 |
| 第 80 步请求停车 | 0.098 | 0.021 |
| 接近静止前车，跟车距离设为 2 米 | 0.098 | 0.021 |
| 接近静止前车，跟车距离设为 4 米 | 0.098 | 0.021 |
| 前车以 18 千米/小时为目标行驶后急刹 | 0.098 | 0.033 |
| 前车以 20 千米/小时为目标行驶后急刹 | 0.263 | 0.027 |

[静止前车轨迹](../../../crates/movara-core/tests/carla/parked_1_0.csv) 每组 200 帧。相同车型的前车停在约 30 米外，初始净距约 25.30 米。跟车距离参与危险判定，制动过程中车辆仍会前进。设为 2 米时，CARLA 和 Movara 最终净距分别为 1.377、1.375 米。设为 4 米时，分别为 3.365、3.363 米。

[移动前车轨迹](../../../crates/movara-core/tests/carla/moving_1_0.csv) 每组 240 帧，跟车距离设为 2 米。两组初始净距分别约为 6.31、5.31 米。第 125 步把前车目标速度设为零，第 126 步前车开始制动，第 127 步后车制动。两组前车速度误差均小于 0.099 米/秒。停车请求后，后车的紧急制动状态与原生全制动记录逐帧一致。

上述轨迹用于调整和回归检查简化车辆响应。结果仅适用于该车型、步长和直路工况。其他车型、弯道、横向控制和路口通行量需要独立验证。

## 执行过程

[控制器](../../../crates/movara-core/src/carla_tm.rs) 每车保存参考速度、上次偏差和踏板输出。控制器使用本车速度、限速或逐车目标速度、前车相对速度及剩余距离。低速起步限制油门变化。遇到紧急停车命令时，指令为全制动。

Movara 对接近前车的运动预留 0.1 秒。两车同向行驶时，按较低车速估算两车路径的额外重叠范围，上限取 CARLA 参考车长 4.9 米对应的对角线检测余量，约 2.03 米。低油门滑行时计入随车速增加的阻力。制动压力从零升至满量程或反向释放均需 0.16 秒，超过 85% 后制动力饱和。这些参数属于 Movara 的简化近似。

[路网适配](../../../crates/movara-core/src/road_network/carla.rs) 按车道连接关系维护前方路线。手动路线按经过顺序消耗，期间暂停自动换道，剩余前视距离由自动路线填充。跟驰使用步初前车状态，跟踪对象变化时重新建立距离记录。弯道和交叉冲突仍由 Movara 的曲率限制、冲突图与扫掠轮廓检查处理。控制器的制动输出与最终执行速度可能受不同约束，检查时可结合 [纵向诊断](conflict_resolution.md#初始化与步进)。

### 无灯路口

参照 [CARLA 1.0 的路口队列](https://github.com/carla-simulator/carla/blob/3ea166118d2c3c094b13b15c5b7a66a9a279998d/LibCarla/source/carla/trafficmanager/TrafficLightStage.cpp)，无灯路口仅在同一路口内存在机动车交叉冲突时启用排队。沿车辆选定的路线向前检查 5 米，累加中间短段的长度。缺少停车牌时，停车目标设在实际入口前 1.5 米。入口附近有停车牌时优先采用车头到标志生效点的距离，车身中心最远停在连接段入口。车辆进入检测范围后按到达时间排序，同时到达时按车辆 ID 排序。队首停稳满 2 秒后获得通行权，离开路口才释放。仅有匝道分流、合流的连接段沿用路网让行规则。该判定依赖车道的 `junction_id`。客户端首次转换缓存已更新路网修订号，缺少此字段的旧版独立场景包需重新导入。

[路网回归](../../../crates/movara-core/tests/phase2_conflict_graph.rs)用两车从垂直方向先后到达的场景检查放行次序。在先到车辆的入口前 3 米和 1 米处各增加一道分段边界。步长 0.05 秒时，按步初决策时间计，两种路网中先到车辆均在 3.4 秒时放行，另一辆在 9.3 秒时放行。验收要求停稳至少 2 秒、同一时刻只放行一辆车、放行次序一致，分段导致的放行时间差不超过 0.25 秒。
[原生路口记录](../../../crates/movara-core/tests/carla/queue_1_0.csv)来自 Town10HD_Opt 的 134 号路口。两辆 Tesla Model 3 分别左转和直行，目标速度均为 18 千米/小时。每对距离交换一次起点，保持生成顺序。车辆行驶后首次低于 0.001 米/秒记为停稳，停稳后第一次输出正油门记为放行。

按 [MotionPlanStage 的路标速度计算](https://github.com/carla-simulator/carla/blob/3ea166118d2c3c094b13b15c5b7a66a9a279998d/LibCarla/source/carla/trafficmanager/MotionPlanStage.cpp#L361-L399)，车辆按目标车速前视 3.5 秒，随距离缩短线性降低目标速度。信号灯对应 15 千米/小时，停车和让行标志对应 10 千米/小时，限速牌采用逐车设置后的限速。Movara 使用沿选定路线的里程估算距离。路面文字只参与减速预判，排队放行前保持停车。

| 左转 / 直行起点距离 | CARLA 放行间隔 | Movara 放行间隔 | 相对误差 |
| --- | ---: | ---: | ---: |
| 12 / 18 米 | 6.85 秒 | 6.55 秒 | 4.38% |
| 18 / 12 米 | 8.40 秒 | 8.05 秒 | 4.17% |
| 15 / 21 米 | 6.85 秒 | 6.55 秒 | 4.38% |
| 21 / 15 米 | 8.40 秒 | 8.05 秒 | 4.17% |

四组放行次序一致。测试逐组要求放行间隔相对误差不超过 5%，每辆车从起步计时的放行时刻误差不超过 10%。八辆次的放行时刻最大误差为 9.56%，停稳时刻最大误差为 13.68%。相对误差以对应 CARLA 测量值为分母。对照路网使用原图停车牌的车道引用和实测路标距离，以直线表示两段连接路径，保留长度和交叉关系。完整弯道轨迹还需另行验证。

## 本地 Python 接口

`LocalSession` 的下列方法用于 OpenDRIVE 自动机动车。车辆 ID 必须存在。每次调用 `configure_tm_vehicle` 会替换该车的整组设置，省略的字段恢复默认。指定目标车速与指定速度差百分比互斥。

```python
from movara import LocalSession

session = LocalSession.from_opendrive("town.xodr", target_vehicle_count=8)
session.set_traffic_model("CarlaTm")
session.configure_tm_vehicle(
    1,
    percentage_speed_difference=20,
    distance_to_leading_vehicle=2,
    ignore_lights_percentage=0,
    auto_lane_change=False,
)
session.step()
print(session.tm_state(1))
```

`percentage_speed_difference=20` 请求车道限速的 80%。`desired_speed_kmh` 指定千米/小时。全局配置 `speed_diff_pct` 保留原有的有符号比例语义，取 `-0.2` 同样表示降速 20%。`ignore_lights_percentage` 范围为 0 至 100，全局 `ignore_lights_ratio` 范围为 0 至 1，默认均为零。车辆遇到红灯或黄灯时逐步采样，种子和车辆 ID 决定随机序列。

`session.set_tm_route(1, lane_indices)` 接收当前车道之后连续可达的有向车道索引。传空列表可清除指定路线。换道期间或路线不连通时拒绝变更。索引对应当前场景包内的路网。返回状态中的 `route` 包含自动补齐的前视路线，`control` 为最近一步控制输出，`junction` 给出无灯路口编号和放行状态。

## 复现

在仓库根目录运行以下命令读取已提交的数据。双车检查还要求全程保持车身净距、最终停车并输出紧急制动。

```powershell
cargo.exe test -p movara-core --test carla_reference -- --nocapture
cargo.exe test -p movara-core --test phase2_conflict_graph tm_
```

[采集脚本](../../../python/benchmarks/carla_tm_reference.py) 使用独立空载服务器，默认本机 RPC 端口 26371、TM 端口 26375。服务器初始为异步模式。脚本切换为同步模式，结束时清理测试车辆并恢复初始设置。以下命令把新轨迹写入缓存以便核对。

```powershell
python python/benchmarks/carla_tm_reference.py > .cache/tm_1_0.csv
python python/benchmarks/carla_tm_reference.py --parked > .cache/parked_1_0.csv
python python/benchmarks/carla_tm_reference.py --moving > .cache/moving_1_0.csv
python python/benchmarks/carla_tm_reference.py --queue > .cache/queue_1_0.csv
```
