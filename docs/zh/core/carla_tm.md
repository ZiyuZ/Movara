# CARLA Traffic Manager 纵向控制与路网行为

`CarlaTm` 用 Rust 计算目标速度、油门和制动。对照版本为 CARLA 1.0 Windows 发行包，源码提交为 [3ea166118d2c](https://github.com/carla-simulator/carla/tree/3ea166118d2c3c094b13b15c5b7a66a9a279998d/LibCarla/source/carla/trafficmanager)。运行 Movara 和执行回归测试都无需 CARLA。重新采集参考数据才需要对应版本的服务器与 Python 包。

## 原生对照

采集使用空载 Town10HD_Opt，生成点 82，7 号道路，限速 30 千米/小时，车型为 Tesla Model 3。固定步长 0.05 秒，种子 42，关闭自动换道。车辆先制动 30 步，待车身落地后再交给 TM。

[回归测试](../../../crates/movara-core/tests/carla_reference.rs) 分别检查控制器和车辆运动。回放控制器时，每步输入原生记录的上一步车速，保留 Rust 控制器的历史状态。[四组单车轨迹](../../../crates/movara-core/tests/carla/tm_1_0.csv) 各有 120 帧。去掉每组起始帧后，476 次油门和制动输出的最大绝对误差为 1.45 × 10⁻⁶。

闭环实验从静止起步，后续车速和位置均由 Movara 独立计算。单车比较起点到当前位置的距离，双车比较两车间的车身净距。表中为每组全部采样点的最大绝对误差。

| 工况 | 速度误差（米/秒） | 位移或净距误差（米） |
| --- | ---: | ---: |
| 按限速行驶 | 0.099 | 0.051 |
| 比限速低 20% | 0.099 | 0.086 |
| 固定 18 千米/小时 | 0.099 | 0.077 |
| 第 80 步请求停车 | 0.285 | 0.168 |
| 接近静止前车，跟车距离设为 2 米 | 0.339 | 0.145 |
| 接近静止前车，跟车距离设为 4 米 | 0.348 | 0.152 |

[双车轨迹](../../../crates/movara-core/tests/carla/parked_1_0.csv) 每组 200 帧。相同车型的前车停在约 30 米外，初始净距约 25.30 米。跟车距离参与危险判定，制动过程中车辆仍会前进。设为 2 米时，CARLA 和 Movara 最终净距分别为 1.38、1.52 米。设为 4 米时，分别为 3.36、3.52 米。

上述轨迹用于调整和回归检查简化车辆响应。结果仅适用于该车型、步长和直路工况。其他车型、弯道、移动前车、横向控制和路口通行量需要独立验证。

## 执行过程

[控制器](../../../crates/movara-core/src/carla_tm.rs) 每车保存参考速度、上次偏差和踏板输出。控制器使用本车速度、限速或逐车目标速度、前车相对速度及剩余距离。低速起步限制油门变化。遇到紧急停车命令时，指令为全制动。Movara 用简化驱动力、阻力和制动响应计算速度，在急刹时用 0.15 秒建立制动力，并对接近前车的运动预留 0.1 秒。两项时间参数属于 Movara 的动力学近似。

[路网适配](../../../crates/movara-core/src/road_network/carla.rs) 按车道连接关系维护前方路线。手动路线按经过顺序消耗，期间暂停自动换道，剩余前视距离由自动路线填充。跟驰使用步初前车状态，跟踪对象变化时重新建立距离记录。弯道和交叉冲突仍由 Movara 的曲率限制、冲突图与扫掠轮廓检查处理。控制器的制动输出与最终执行速度可能受不同约束，检查时可结合 [纵向诊断](conflict_resolution.md#初始化与步进)。

无灯路口仅在同一路口内存在机动车交叉冲突时启用排队。车辆进入入口前 5 米的检测范围后按到达时间排序，同时到达时按车辆 ID 排序。队首停稳满 2 秒后获得通行权，离开路口才释放。仅有匝道分流、合流的连接段沿用路网让行规则。该判定依赖车道的 `junction_id`。客户端首次转换缓存已更新路网修订号，缺少此字段的旧版独立场景包需重新导入。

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
cargo.exe test -p movara-core --test phase2_conflict_graph tm_crossing
```

[采集脚本](../../../python/benchmarks/carla_tm_reference.py) 使用独立空载服务器，默认本机 RPC 端口 26371、TM 端口 26375。服务器初始为异步模式。脚本切换为同步模式，结束时清理测试车辆并恢复初始设置。以下命令把新轨迹写入缓存以便核对。

```powershell
python python/benchmarks/carla_tm_reference.py > .cache/tm_1_0.csv
python python/benchmarks/carla_tm_reference.py --parked > .cache/parked_1_0.csv
```
