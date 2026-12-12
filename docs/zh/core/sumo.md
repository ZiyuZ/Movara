# SUMO 跟驰内核与原生轨迹验证

Movara 在 Rust 中实现了 SUMO 1.24.0 的 Krauss 与 IDM 确定性跟驰计算。[独立内核](../../../crates/movara-core/src/traffic_model/sumo.rs) 支持弹道积分和半隐式欧拉积分。[OpenDRIVE 路网](../../../crates/movara-core/src/road_network/traffic.rs) 使用弹道积分，并叠加驾驶员反应、道路规则、紧急制动和碰撞检查。正常运行和回归测试均可脱离 SUMO。生成参考轨迹时才需要安装上游程序。

## 原生对照结果

对照版本为 [Eclipse SUMO 1.24.0](https://github.com/eclipse-sumo/sumo/tree/b72eb3fabc806681f8c9048999a33dd8d64092b1) 的 Windows x64 发行包。参考数据由 `netconvert.exe` 构建单车道路网，再由 `sumo.exe` 按步输出车辆位置和标量速度。每组运行 12 秒，车辆长度均为 4.4 米，初速均为 10 米/秒，前车初始位置 70 米，后车初始位置 40 米，初始净距 25.6 米。前车的计划停车位置为 105 米。关闭随机慢化和驾驶员异质度。比较双方所有时间点和两辆车的最大绝对误差。

| 对照范围 | 组数与步长 | 最大位置误差（米） | 最大速度误差（米/秒） |
| --- | --- | ---: | ---: |
| 独立内核，Krauss 与 IDM 后车，两种积分方式 | 8 组，0.1、0.5 秒 | < 6 × 10⁻¹³ | < 6 × 10⁻¹³ |
| 路网，Krauss 双车，弹道积分 | 1 组，0.1 秒 | < 5 × 10⁻¹³ | < 5 × 10⁻¹³ |
| 路网，IDM 双车，弹道积分 | 1 组，0.1 秒 | < 2 × 10⁻¹² | < 3.3 × 10⁻¹¹ |

独立内核的 8 组共 576 步。前车使用 Krauss，目标速度 10 米/秒，制动与表观制动均为 6 米/秒²。后车目标速度为 13 米/秒。测试只读取双方初态，之后由 Rust 独立积分前后车，后车每步读取 Rust 计算出的步初前车状态。参考轨迹只用于核对结果。

路网的 2 组共 240 步，两辆车使用相同预设，巡航速度均为 10 米/秒。SUMO 使用计划停车，Movara 使用固定红灯。两者的停车目标相对初始位置一致。Movara 的车道里程从 15、45 米起算，比较时统一加 25 米。为复现指定初速，SUMO 仅在这两组关闭插入检查，Movara 使用 `new_at_cruise`。两组均检查车身净距、车辆数量、位移限制与扫掠裁剪。测试期间没有触发位移或扫掠裁剪。

[回归测试](../../../crates/movara-core/tests/sumo_reference.rs) 对位置和速度的绝对误差阈值均为 10⁻⁸。参考数据输出到小数点后 12 位。上述数值描述固定输入下的数值一致性，适用范围限于这两类双车场景。插入行为、信号相位、换道轨迹、混合驾驶员和多车道路网通行量仍需独立对照。实车拟合精度需要外部实测轨迹。

## 模型与参数

| 后车预设 | 期望时距（秒） | 停车净距（米） | 最大加速度（米/秒²） | 舒适减速度（米/秒²） |
| --- | ---: | ---: | ---: | ---: |
| `Krauss` | 1.0 | 2.5 | 2.4 | 4.5 |
| `IdmStandard` | 1.4 | 2.5 | 2.0 | 3.0 |

这些是本次对照显式指定的参数。独立内核以有效舒适减速度的 2.5 倍作为紧急减速度，参考车种使用相同比例。路网另有[紧急停车与几何约束](conflict_resolution.md)，不可行初态仍可能要求更强制动。

调用 `TrafficModelPreset::sumo_driver(params, friction)` 获得独立内核。Krauss 和三组 IDM 预设返回 `Some(driver)`，其他预设返回 `None`。`follow` 接收积分方式、当前速度、目标速度、可选前车和步长。`Leader::gap` 表示车身净距，已经扣除车辆长度，仍包含停车净距。`Leader::apparent_decel` 是前车表观制动能力，单位为米/秒²。`stop` 接收可行驶到停车目标的距离。两者都返回步末非负速度 `speed` 和步内位移 `travel`。步内停车时必须使用返回的位移。

### Krauss

[上游跟驰分支](https://github.com/eclipse-sumo/sumo/blob/b72eb3fabc806681f8c9048999a33dd8d64092b1/src/microsim/cfmodels/MSCFModel_Krauss.cpp#L98-L152) 使用[停车和跟车安全速度](https://github.com/eclipse-sumo/sumo/blob/b72eb3fabc806681f8c9048999a33dd8d64092b1/src/microsim/cfmodels/MSCFModel.cpp#L849-L1023)。设本车有效舒适减速度为 b，前车表观制动能力为 B。估算前车停车距离时使用 `max(b, B)`。可用距离由扣除停车净距的车间空间和前车停车距离组成。路网从前车画像及所在位置的路面附着计算表观制动，初始化、入口补车和行驶中的跟驰均使用该信息。

弹道积分先求反应时距 T 结束时的目标速度 w。当前速度为 v，可用距离为 D。满足 `D = (v + w) T / 2 + w² / (2b)` 时，按对应的匀加速度积分实际步长。若车在时距内就要停下，按剩余距离直接求制动和停车时刻。固定停车目标以实际动作步长作为制动计算时距。半隐式欧拉分支按逐步减速后的速度求和，再反求给定距离允许的速度。

紧急制动需分别考虑前车先停和后车需要更强制动两种情况。路网随机慢化保留按车辆和时距区间采样的机制，低速时按速度减弱。SUMO 另有独立的 `sigmaStep`，随机流及其更新时机不保证相同。

### IDM

[上游 IDM](https://github.com/eclipse-sumo/sumo/blob/b72eb3fabc806681f8c9048999a33dd8d64092b1/src/microsim/cfmodels/MSCFModel_IDM.cpp#L200-L245) 采用动态期望间距，含时距和相对速度修正。Movara 使用自由流指数 4，按 `max(1, round(Δt / 0.25))` 计算内部子步数，子步内前车速度保持不变，接近前车时逐步缩减净距。固定停车点不额外预留车辆停车净距。为防止零速时动态间距消失后重复起步，车辆在目标前 0.5 米内且速度不高于 0.1 米/秒时继续制动至停车。

### 换道与运行边界

[换道规划](../../../crates/movara-core/src/road_network/lane_change.rs) 参照 [SUMO 目标车道安全检查](https://github.com/eclipse-sumo/sumo/blob/b72eb3fabc806681f8c9048999a33dd8d64092b1/src/microsim/MSLaneChanger.cpp#L770-L925)，分别计算本车与目标车道后车的安全间距。Krauss 采用时距距离加前后车停车距离差，并用自身跟驰模型评估候选加速度。IDM 采用动态期望间距。两者都保留对受影响后车制动强度的约束。

Krauss 和三种 IDM 预设在非路口路段采用 [LC2013 的战略前视](https://github.com/eclipse-sumo/sumo/blob/b72eb3fabc806681f8c9048999a33dd8d64092b1/src/microsim/lcmodels/MSLCM_LC2013.cpp#L1230-L1328)。沿两条并行车道的唯一可通行后继向前检查，最多检查 16 对车道段。遇到路口、信号控制、路径分叉或相邻关系改变时结束跨段搜索。若本车道先结束而相邻车道继续通行，车辆根据前视速度和距收窄点的里程申请汇入。速度上升时立即提高前视速度，减速时逐步降低。向左、向右的前视时间分别为 20 和 10 秒，并预留两倍车长与停车净距之和。目标车道最近后车若预计能在一秒内以舒适制动腾出安全间距，就逐步减速，双方每步重新检查净距。该规则覆盖[后车协作](https://github.com/eclipse-sumo/sumo/blob/b72eb3fabc806681f8c9048999a33dd8d64092b1/src/microsim/lcmodels/MSLCM_LC2013.cpp#L705-L862)中的一种情形。

右侧通行道路采用 [LC2013 靠右意愿累积](https://github.com/eclipse-sumo/sumo/blob/b72eb3fabc806681f8c9048999a33dd8d64092b1/src/microsim/lcmodels/MSLCM_LC2013.cpp#L1713-L1808)。目标车道有足够空间且限速合适时，以预计可巡航时间和接受时间的比值累积意愿。前方慢车、制动距离和车道长度都会影响累积速率。换道开始后重置意愿。

路口路线、绕障、速度收益与礼让评分沿用本地规划。Movara 仍保留转向灯提前量、连续横移和双车道占用预留。当前实现尚未覆盖多车协作消息链、多分支最优车道搜索、环岛及速度收益累积。零限速车道不作为可行驶后继。未能汇入且无可行驶后继时，车辆在路段末端离网。

### 原生换道事件对照

[12 组原生事件](../../../crates/movara-core/tests/sumo/lane_changes.csv)使用无噪声 Krauss，限速与初速均为 10 米/秒，步长为 0.1 和 0.5 秒。SUMO 采用瞬时换道。[路网测试](../../../crates/movara-core/tests/sumo_lane_change.rs)比较 Movara 首次发出换道请求的步末时间、纵向里程和 14 秒内主路后车的最低速度。两端以相同初始里程比较纵向位移，横向轨迹和完成时间单独处理。

| 场景 | 0.1 秒步长的首次请求 | 0.5 秒步长的首次请求 |
| --- | ---: | ---: |
| 1200 米路段靠右 | 5.1 秒 | 5.5 秒 |
| 450 米路段靠右 | 8.2 秒 | 8.5 秒 |
| 120 米车道汇入空车道 | 0.1 秒 | 0.5 秒 |
| 300 米车道汇入空车道 | 7.2 秒 | 7.5 秒 |
| 120 米车道汇入，领先后车 16 米 | 0.2 秒 | 1 秒 |
| 120 米车道汇入，领先后车 12 米 | SUMO 0.2 秒，Movara 0.5 秒 | 1 秒 |

其中 11 组的三项绝对误差均小于 10⁻⁸。最后一行的 0.1 秒组中，SUMO 接受协作后的较小间距。Movara 等待实际净距满足原跟驰安全间距，晚 0.3 秒发出请求，对应多行驶 3 米。后车最低速度分别为 SUMO 8.8054 米/秒、Movara 8.20 米/秒。全部场景均未触发位移或扫掠裁剪。

### 分段与并排行驶

初速 10 米/秒，车长 4.4 米，步长 0.1 和 0.5 秒。两车纵向投影仍有重叠且主路车没有落后趋势时，收窄车道上的车在临近汇入点时减速，等主路车先行。车身已经错开时，主路后车可提前减速腾出空间。两种情况下，实际并线都需要满足前后车安全净距，并为后车下一步行驶留出空间。

| SUMO 1.24.0 参考组 | 主要检查 | Movara 对照结果 |
| --- | --- | --- |
| [8 组分段收窄](../../../crates/movara-core/tests/sumo/split_merges.csv) | 在 120、300 米的双车道路段末端分别单独划出 20、30 米 | 均在短段前发出请求并完成汇入。请求时间最多相差 0.3 秒 |
| [4 组三车汇入](../../../crates/movara-core/tests/sumo/parallel_merges.csv) | 两车并排，主路另有一辆领先 30 米的车 | 主路两车维持车速，汇入车减速后排在最后。请求时间最多相差 0.1 秒 |
| [10 组双车汇入](../../../crates/movara-core/tests/sumo/offset_merges.csv) | 汇入车初始领先 1、3、5、7、10 米 | 领先 1、3 米时主路车先行，领先 5、7、10 米时汇入车先行。请求时间最多相差 0.6 秒 |

以上工况要求车辆完成汇入，不能提前离网或通过位移、扫掠裁剪避让。请求时间和里程差分别不超过 1 秒和 10 米。分段组的主路后车最低速度差不超过 1 米/秒。双车与三车组还要求下游顺序一致，减速车的最低速度差不超过 2 米/秒，保持巡航的车辆速度不低于 9.5 米/秒。连续车流、多种入口速度和无法找到空隙的场景需要另外验证。

### 绿灯放行

[四组队列](../../../crates/movara-core/tests/sumo/queue.csv)按 Krauss 和标准 IDM 分别使用 0.1 和 0.2 秒步长。六辆车初速 10 米/秒，中心间距 30 米，红灯持续 45 秒。前车停车目标在 199 米处。转绿后记录各车首次达到 0.1 米/秒的时刻和通过 200 米断面的时刻。SUMO 按车头里程、Movara 按车身中心里程对齐停车目标和断面。车头时距按相邻两车通过断面的时间差计算。

| 模型 | 步长 | SUMO 末车通过 | Movara 末车通过 |
| --- | ---: | ---: | ---: |
| Krauss | 0.1 秒 | 10.9 秒 | 11.3 秒 |
| Krauss | 0.2 秒 | 11.0 秒 | 11.4 秒 |
| IDM | 0.1 秒 | 15.3 秒 | 15.6 秒 |
| IDM | 0.2 秒 | 15.4 秒 | 15.6 秒 |

24 辆次按原队列顺序起步和过线。起步、过线和车头时距的最大绝对差分别为 0.8、0.5 和 0.2 秒。Movara 保留起步反应时间和加速度变化率限制。测试要求起步与过线误差各不超过 1 秒，车头时距误差不超过 0.5 秒。

### 切入急刹

[八组双车响应](../../../crates/movara-core/tests/sumo/cut_in.csv)比较两个模型、12 和 20 米初始纵向间隔，以及 4 和 6.25 米/秒² 两档前车减速度。初速均为 10 米/秒，步长 0.1 秒。Movara 在打灯时预留目标车道，0.3 秒后开始横移，横移持续 2 秒。SUMO 通过 TraCI 在预留时刻把前车移到目标车道。两边都在 2.3 秒后让前车制动至停车。该对照只检查目标车道后车的纵向响应。

从车道预留到前车首次停车，两边后车首次达到 0.5 米/秒² 减速度的步次一致，车身净距最小值相差不足 0.03 米。12 米间隔下的 IDM 后车在切入时即达到 7.5 米/秒² 的紧急制动上限，SUMO 会输出相应警告。前车停车时后车仍在减速，此处的最小净距仅覆盖上述观测窗口。

## 复现

在仓库根目录执行以下命令即可使用已提交的参考数据，查看各组最大误差。

```powershell
cargo.exe test -p movara-core --test sumo_reference --test sumo_lane_change -- --nocapture
```

以下命令在 Windows 隔离环境中重新生成[内核轨迹](../../../crates/movara-core/tests/sumo/longitudinal.csv)、[路网轨迹](../../../crates/movara-core/tests/sumo/road.csv)和[四组换道事件文件](../../../crates/movara-core/tests/sumo/generate_lanes.py)。[生成脚本](../../../crates/movara-core/tests/sumo/generate.py) 核对二进制版本并将临时路网写入仓库缓存。

```powershell
uv.exe venv .cache/sumo-env --python 3.12
uv.exe pip install --python .cache/sumo-env/Scripts/python.exe eclipse-sumo==1.24.0 traci==1.24.0
.cache/sumo-env/Scripts/python.exe crates/movara-core/tests/sumo/generate.py
.cache/sumo-env/Scripts/python.exe crates/movara-core/tests/sumo/generate_lanes.py
.cache/sumo-env/Scripts/python.exe crates/movara-core/tests/sumo/generate_interactions.py
cargo.exe test -p movara-core --test sumo_reference --test sumo_lane_change -- --nocapture
```
