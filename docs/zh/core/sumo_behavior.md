# SUMO 参考模型的设计取舍

这里记录 Movara 采用 [SUMO 1.24.0](https://github.com/eclipse-sumo/sumo/tree/v1_24_0/src/microsim) 的 Krauss、IDM 和部分 LC2013 规则时，主动保留的执行方式。每项选择都对应具体的使用需求。实验误差和已测范围见[原生轨迹验证](sumo.md)。

## 连续换道与双车道预留

SUMO 的默认换道可以在一个仿真步内完成，也支持配置持续时间。[本仓库的对照实验](../../../crates/movara-core/tests/sumo/generate_flow.py)采用瞬时换道。Movara 的驾驶视角、轨迹回放和车辆间的空间检查需要使用同一条连续轨迹。为此，Krauss 与 IDM 车辆先打灯，再逐步横移。[路网执行器](../../../crates/movara-core/src/simulation/traffic/motion.rs)在换道过程中同时考虑两条车道的前车，并让后车看到目标车道上的预留。

这样可以逐步观察车身横跨标线和切入时的相对位置。代价是换道车会在一段时间内同时影响两列车。研究决策时机时应比较首次发出换道请求的时刻。研究横向运动时应另行记录开始横移和完成换道的时刻。

## 收窄处的换道协作

[SUMO 的安全间距计算](https://github.com/eclipse-sumo/sumo/blob/v1_24_0/src/microsim/cfmodels/MSCFModel.cpp#L168-L184)在换道时可以考虑车辆已经采取的制动，缩短所需间距。Movara 允许车辆提前协商速度，实际发起换道时仍按当前前后车状态检查完整跟驰间距和后车下一步的行驶空间。

这项选择让[换道规划](../../../crates/movara-core/src/simulation/lane_change.rs)和纵向跟驰共用同一条间距约束，避免把后车持续制动当作未来几秒内的保证。代价是某些正在扩大的空隙要再等几步才能使用。目标车道安全检查和实际横移期间的轮廓检查均保留。

## 路网中的起步与加速

为让同一辆车在信号放行、跟车和换道后保持一致的起步特性，Movara 在[路网执行层](../../../crates/movara-core/src/simulation/traffic/motion.rs)按驾驶员类型加入红灯排队起步反应，并限制正加速度的增长率。标准驾驶员满足排队停车条件时，起步反应时间为 0.4 秒。机动车正加速度增长率上限为 2.4 米/秒³。这项限制允许制动立即介入。

这会改变起步时刻和减速后的速度恢复过程。研究跟驰公式本身时，可直接使用[独立内核](../../../crates/movara-core/src/simulation/models/sumo.rs)的 `follow` 和 `stop`，隔离路网执行层的影响。
