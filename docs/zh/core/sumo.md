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

Movara 使用本地的路线需求、绕障和礼让收益选择换道，保留驶入车道的占用预留。上游 [LC2013](https://github.com/eclipse-sumo/sumo/blob/b72eb3fabc806681f8c9048999a33dd8d64092b1/src/microsim/lcmodels/MSLCM_LC2013.cpp#L100-L117) 的协作消息、靠右规则和速度收益累积没有完整移植。可行驶后继排除零限速车道，所有后继均不可行驶时车辆在当前路段末端离网。已生成在零限速车道上的静止车辆继续占用道路。

## 复现

在仓库根目录执行以下命令即可使用已提交的参考数据，查看各组最大误差。

```powershell
cargo.exe test -p movara-core --test sumo_reference -- --nocapture
```

以下命令在 Windows 隔离环境中重新生成[内核轨迹](../../../crates/movara-core/tests/sumo/longitudinal.csv)和[路网轨迹](../../../crates/movara-core/tests/sumo/road.csv)。[生成脚本](../../../crates/movara-core/tests/sumo/generate.py) 核对二进制版本并将临时路网写入仓库缓存。

```powershell
uv.exe venv .cache/sumo-env --python 3.12
uv.exe pip install --python .cache/sumo-env/Scripts/python.exe eclipse-sumo==1.24.0
.cache/sumo-env/Scripts/python.exe crates/movara-core/tests/sumo/generate.py
cargo.exe test -p movara-core --test sumo_reference -- --nocapture
```
