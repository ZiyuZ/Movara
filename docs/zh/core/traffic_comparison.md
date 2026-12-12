# OpenDRIVE 自动交通与 SUMO、CARLA 的实现对照

Movara 的 `CarlaTm` 只覆盖 CARLA Traffic Manager（TM）的一部分驾驶行为。它能调节巡航速度、跟驰、换道倾向和信号响应。按完整 TM 的功能范围衡量，仍缺少逐车路线缓冲、连续路径碰撞协商、物理执行器控制和大部分逐车接口。将 `traffic_model` 切换到 `CarlaTm` 后，车辆仍在 Movara 的路网、信号与运动系统中运行。

与 SUMO 对照时，IDM 的常规跟驰加速度公式最接近。Krauss 的安全速度求解、两者的停车及速度执行、所有预设的换道决策均有差异。适合直接比较的对象是给定初态下的跟驰响应、停车误差、排队消散与换道行为。仅凭模型名称无法推断逐步轨迹或通行量一致。

本次静态审查固定到 [SUMO 1.24.0](https://github.com/eclipse-sumo/sumo/tree/b72eb3fabc806681f8c9048999a33dd8d64092b1)、[CARLA 0.9.16](https://github.com/carla-simulator/carla/tree/294096eb1c38eabf246e4f3a9cdab704e33a7f4c) 与 Movara 核心 `a07631e`。上游源码链接均指向具体提交。范围限于 [OpenWorldTraffic](../../../crates/movara-core/src/road_network/mod.rs) 管理的自动交通。本文没有运行上游仿真器，也没有用实车轨迹标定参数。

## SUMO 跟驰与执行

SUMO 区分积分步长、决策间隔 `actionStepLength` 与期望时距 `tau`。非决策步可以沿用原加速度。Movara 每步重算跟驰，慢反应驾驶员另行保持加速度，紧急制动可覆盖保持值。Movara 的 `time_headway_s` 在 IDM 中表示期望时距，在 Krauss 和 Gipps 中还参与目标速度到加速度的换算。单独对齐时距不能保证驾驶员以相同频率决策。参见 [SUMO 反应时间说明](https://sumo.dlr.de/docs/Car-Following-Models/index.html)、[非决策步执行](https://github.com/eclipse-sumo/sumo/blob/b72eb3fabc806681f8c9048999a33dd8d64092b1/src/microsim/MSVehicle.cpp#L4533-L4552) 和 [Movara 路网步进](../../../crates/movara-core/src/road_network/traffic.rs)。

### Krauss

[SUMO 跟驰分支](https://github.com/eclipse-sumo/sumo/blob/b72eb3fabc806681f8c9048999a33dd8d64092b1/src/microsim/cfmodels/MSCFModel_Krauss.cpp#L98-L129) 调用 [通用安全速度求解](https://github.com/eclipse-sumo/sumo/blob/b72eb3fabc806681f8c9048999a33dd8d64092b1/src/microsim/cfmodels/MSCFModel.cpp#L947-L1008)。它用本车减速度和前车声明的制动能力中较大的值估计前车停车距离，把这段距离与可用净距相加，再按本车制动与时距求安全速度。半隐式欧拉和弹道积分各有[停车距离处理](https://github.com/eclipse-sumo/sumo/blob/b72eb3fabc806681f8c9048999a33dd8d64092b1/src/microsim/cfmodels/MSCFModel.cpp#L796-L945)。弹道分支可以用负速度表达步内停车。

[Movara 跟驰内核](../../../crates/movara-core/src/traffic_model.rs) 以 v、w 表示后车与前车速度，g 为车身净距减停车间距，b 为有效舒适减速度，T 为驾驶员时距。Krauss 先求 `w + (g - wT) / ((v + w) / (2b) + T)`，再把非负目标速度与 v 的差除以 T，与自由加速上限取较小值。此分支没有读取前车独立的制动能力。`leader_decel_est` 只影响 Gipps。两辆前车速度和距离相同时，单独改变前车声明制动能力，在两套系统中可能得到不同结果。

[SUMO 随机慢化](https://github.com/eclipse-sumo/sumo/blob/b72eb3fabc806681f8c9048999a33dd8d64092b1/src/microsim/cfmodels/MSCFModel_Krauss.cpp#L42-L95) 支持独立的 `sigmaStep`，默认取仿真步长。[低速慢化](https://github.com/eclipse-sumo/sumo/blob/b72eb3fabc806681f8c9048999a33dd8d64092b1/src/microsim/cfmodels/MSCFModel_Krauss.cpp#L130-L152) 随速度减弱。Movara 按种子、车辆 ID 和步中点所在的时距区间确定随机数，速度扣减量按 `dawdle × max_accel × Δt × 随机数` 计算。车辆起步时也使用该幅度。比较排队启动时应先关闭两边的随机慢化，再单独测首车起步延迟和放行车头时距。

### IDM

两者的动态期望间距均包含停车间距、速度乘时距和相对速度修正。SUMO 的 [IDM 初始化](https://github.com/eclipse-sumo/sumo/blob/b72eb3fabc806681f8c9048999a33dd8d64092b1/src/microsim/cfmodels/MSCFModel_IDM.cpp#L37-L49) 允许调整自由流指数和内部积分间隔，默认指数为 4，默认内部间隔参数为 0.25 秒。[内部迭代](https://github.com/eclipse-sumo/sumo/blob/b72eb3fabc806681f8c9048999a33dd8d64092b1/src/microsim/cfmodels/MSCFModel_IDM.cpp#L200-L245) 假定前车速度不变，随本车速度更新接近时的净距。SUMO 传入的跟驰间距已扣除 `minGap`，常规 IDM 分支将它加回。Movara 直接传车身净距，指数固定为 4，每个外部步计算一次加速度。比较同一场景时应先统一车身净距，避免重复扣减停车间距。

[SUMO 插入和停车](https://github.com/eclipse-sumo/sumo/blob/b72eb3fabc806681f8c9048999a33dd8d64092b1/src/microsim/cfmodels/MSCFModel_IDM.cpp#L112-L181) 分别处理初速、静止目标与防止越过停车点。[最终速度](https://github.com/eclipse-sumo/sumo/blob/b72eb3fabc806681f8c9048999a33dd8d64092b1/src/microsim/cfmodels/MSCFModel.cpp#L189-L233) 还受停车请求、道路、紧急制动、换道修正和起步延迟影响。Movara 默认从车队前端向后求无需立即制动的同车道初速，停车目标使用虚拟前车，常规 IDM 制动限制为有效舒适减速度的 2.5 倍。各预设共用独立的停车距离检查和轮廓裁剪，详见[跟驰决策与执行](conflict_resolution.md)。当可用距离已不足时，所需减速度可能超过物理能力。此时应同时报告请求减速度、实际减速度和位移干预。

## SUMO 换道

SUMO 的默认换道模型 [LC2013](https://sumo.dlr.de/docs/Definition_of_Vehicles,_Vehicle_Types,_and_Routes.html) 分别控制战略换道、协作、速度收益与靠右行驶。[换道模型](https://github.com/eclipse-sumo/sumo/blob/b72eb3fabc806681f8c9048999a33dd8d64092b1/src/microsim/lcmodels/MSLCM_LC2013.cpp#L100-L117) 可向[前车](https://github.com/eclipse-sumo/sumo/blob/b72eb3fabc806681f8c9048999a33dd8d64092b1/src/microsim/lcmodels/MSLCM_LC2013.cpp#L466-L521)和[后车](https://github.com/eclipse-sumo/sumo/blob/b72eb3fabc806681f8c9048999a33dd8d64092b1/src/microsim/lcmodels/MSLCM_LC2013.cpp#L656-L724)传递协调请求，随后参与纵向速度修正。[目标车道检查](https://github.com/eclipse-sumo/sumo/blob/b72eb3fabc806681f8c9048999a33dd8d64092b1/src/microsim/MSLaneChanger.cpp#L770-L924) 分别调用相关车辆的跟驰模型求安全间距。

[Movara 换道](../../../crates/movara-core/src/road_network/lane_change.rs) 结合后继车道需求、绕障、换道收益、礼让权重和前后车制动约束。所有预设都用 IDM 评估假想换道前后的加速度。换道过程中预留目标车道占用并连续改变横向位置。`lane_change_aggression` 调节礼让与收益阈值，无法独立表达 LC2013 的四类动机。选择 Krauss 后，目标车道后车的假想制动仍按 IDM 估算。最值得核对的是高速后车接近、短匝道合流和路口前必须变道时，预测制动与实际制动的差值。

## CARLA Traffic Manager

[CARLA 架构说明](https://carla.readthedocs.io/en/0.9.16/adv_traffic_manager/) 按职责介绍各阶段。0.9.16 的 [本地控制循环](https://github.com/carla-simulator/carla/blob/294096eb1c38eabf246e4f3a9cdab704e33a7f4c/LibCarla/source/carla/trafficmanager/TrafficManagerLocal.cpp#L180-L247) 先更新世界状态，再对全部受控车辆执行定位，然后对全部车辆检查碰撞。接着按车依次处理交通灯、运动规划和车灯，最后批量提交命令。阶段名称相同也不能据此假定每阶段独立线程或每阶段都有全车同步。

| 职责 | CARLA 0.9.16 | Movara 的对应范围 |
| --- | --- | --- |
| 世界状态与生命周期 | [ALSM](https://github.com/carla-simulator/carla/blob/294096eb1c38eabf246e4f3a9cdab704e33a7f4c/LibCarla/source/carla/trafficmanager/ALSM.cpp#L46-L106) 扫描世界，维护注册车辆与其他参与者，清理失效对象 | 路网维护自动车辆、骑行者和行人，按入口条件补车，可同步外部主车。缺少 TM 注册车辆与外部世界的生命周期协议。 |
| 定位和路线 | [定位阶段](https://github.com/carla-simulator/carla/blob/294096eb1c38eabf246e4f3a9cdab704e33a7f4c/LibCarla/source/carla/trafficmanager/LocalizationStage.cpp#L114-L205) 维护逐车路径点缓冲，支持导入路径、转向序列、自动和指定换道 | 依赖当前车道、相邻车道和计划后继，路口可选择可通行分支。缺少等价的逐车路径缓冲与未来动作查询。 |
| 碰撞预测 | [候选筛选](https://github.com/carla-simulator/carla/blob/294096eb1c38eabf246e4f3a9cdab704e33a7f4c/LibCarla/source/carla/trafficmanager/CollisionStage.cpp#L34-L108) 和[沿路径扩展轮廓](https://github.com/carla-simulator/carla/blob/294096eb1c38eabf246e4f3a9cdab704e33a7f4c/LibCarla/source/carla/trafficmanager/CollisionStage.cpp#L172-L244) 支持对象对检测与分类忽略选项 | 静态冲突区、动态占用、步初跟驰和本步扫掠轮廓共同约束运动。路口通行仍依赖执行中更新的占用。 |
| 信号与无灯路口 | [信号阶段](https://github.com/carla-simulator/carla/blob/294096eb1c38eabf246e4f3a9cdab704e33a7f4c/LibCarla/source/carla/trafficmanager/TrafficLightStage.cpp#L31-L130) 对适用的无灯路口维护到达队列，检查队首与最低停车时间 | 采用信号相位、停车及让行标志、冲突区占用与优先权。车辆 ID 可用于平局裁决，到达次序未必对应通行次序。 |
| 规划与执行 | [运动规划](https://github.com/carla-simulator/carla/blob/294096eb1c38eabf246e4f3a9cdab704e33a7f4c/LibCarla/source/carla/trafficmanager/MotionPlanStage.cpp#L133-L264) 结合限速、地标、弯道和碰撞风险，检查出口，启用物理时经 PID 输出油门、转向与制动，其他分支可直接设置位姿 | `CarlaTm` 用速度误差比例控制跟驰，虚拟停车目标采用 IDM，自动车沿道路积分并更新位姿。外部主车同步接口不提供自动车的执行器闭环。 |
| 车灯 | [车灯阶段](https://github.com/carla-simulator/carla/blob/294096eb1c38eabf246e4f3a9cdab704e33a7f4c/LibCarla/source/carla/trafficmanager/VehicleLightStage.cpp#L24-L126) 可依据转向、制动、光照、雨雾更新灯光 | 路网车辆快照提供制动灯和左右转向灯。天气灯光与逐车灯光委托没有对应的 TM 接口。 |

### 参数与接口迁移

[CARLA 的 Python 绑定](https://github.com/carla-simulator/carla/blob/294096eb1c38eabf246e4f3a9cdab704e33a7f4c/PythonAPI/carla/source/libcarla/TrafficManager.cpp#L88-L118) 提供逐车与全局控制。Movara 的 `TrafficModelParams` 作用于自动交通预设，驾驶员画像进一步调整参数。场景事件可以指定部分行为，但持续时间、对象选择与控制权都需要单独核对。

| 行为 | 迁移时需要核对的语义 |
| --- | --- |
| 巡航速度 | [CARLA 目标速度](https://github.com/carla-simulator/carla/blob/294096eb1c38eabf246e4f3a9cdab704e33a7f4c/LibCarla/source/carla/trafficmanager/Parameters.cpp#L254-L265) 使用限速乘 `1 - percentage / 100`。正值 20 表示减速 20%。Movara 的 `speed_diff_pct` 取值为 −0.30 至 0.40，正值 0.20 表示提速 20%。其基准还受巡航设置、画像和个体偏好影响。即使反转符号并换算单位，结果也可能不同。 |
| 跟车距离 | CARLA 的 `distance_to_leading_vehicle` 参与碰撞检测范围计算，[速度修正](https://github.com/carla-simulator/carla/blob/294096eb1c38eabf246e4f3a9cdab704e33a7f4c/LibCarla/source/carla/trafficmanager/MotionPlanStage.cpp#L308-L358) 还参考可用距离和相对速度。Movara 的 `min_gap_m` 与 `time_headway_s` 分别表示停车间距和时距。单独映射一个距离值无法复原响应。 |
| 信号响应 | CARLA 的 `ignore_lights_percentage` 以百分数参与信号阶段随机判断。Movara 的 `ignore_lights_ratio` 为 0 至 1，按车辆 ID 确定倾向，限接近停车线、车速至少 2 米/秒且处于黄灯末段或刚转红的情形。默认值 0.08 不能解释为所有红灯通行事件中有 8% 违规。 |
| 换道与路线 | `force_lane_change`、`auto_lane_change`、左右随机换道概率、慢车道规则、横向偏移、`set_path` 和 `set_route` 各有独立语义。调整 Movara 的换道激进度只能改变部分决策倾向。 |
| 运行控制 | CARLA 还提供对象对碰撞开关、按类别忽略参与者、混合物理半径、休眠车辆重生范围、同步模式与随机种子接口。Movara 的安全检查、目标车辆数、外部主车与确定性步进各有自己的约束，不能按字段直接互换。 |

## 按风险安排验证

1. **停车和急刹。** 先在单车道固定初始净距、初速、前车制动曲线与路面条件，关闭随机慢化。分别验证可行停车、制动能力不对称、步内停车和初始距离不足。保留最小净距、停车误差、超出制动能力的请求、位移限制与扫掠裁剪次数。仅检查无重叠会漏掉异常制动。
2. **换道与路口。** 固定后车到达速度和合流时刻，比较换道前预测与实际后车减速度。无灯路口交换车辆 ID、保留到达次序，再交换到达次序、保留 ID，检查通行顺序与最长等待时间。这能区分优先权差异和执行顺序影响。
3. **交通流与随机性。** 固定出发清单、路线、时段和信号，区分计划出发与实际插入。先比较无噪声结果，再按多种子重复，报告起步延迟、车头时距分布、队列消散时间、完成行程数与干预率。不同系统采用独立随机流，相同种子只保证各自可复现。按目标在网车辆数补车会改变需求，不能直接用于同需求通行量对照。
4. **接口和控制层。** 若目标是迁移 CARLA 场景，优先定义逐车路线、动作查询、速度单位与信号语义的验收用例。若目标是复现控制输出，还需单独验证车辆动力学、横向误差、转向、油门和制动。标量速度接近只能支持纵向响应的比较。

现有 [traffic_probe](../../../crates/movara-core/examples/traffic_probe.rs) 可对照 Movara 内部的巡航初态和跟驰初态。跨仿真器实验还需记录各自的版本、积分方式、决策周期、速度基准和场景输入。不同系统对同一输入的差异与实车拟合误差应分别报告。
