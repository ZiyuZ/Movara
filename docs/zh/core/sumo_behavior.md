# SUMO 核心行为与 Movara 的差异

对照版本为 [Eclipse SUMO 1.24.0](https://github.com/eclipse-sumo/sumo/tree/v1_24_0/src/microsim)。Movara 的 Krauss 和 IDM 预设使用 Rust 实现。跟驰计算、换道决策和路网执行分别验证。使用这些预设做实验时，先按研究问题确定需要核对的行为。

| 研究问题 | 已有证据 | 适用边界 |
| --- | --- | --- |
| 前车减速后，后车怎样响应 | [双车跟驰和计划停车](sumo.md#原生对照结果)在给定参数、步长和初态下复现确定性轨迹 | 路网中的随机慢化、驾驶员差异和外部控制会改变轨迹 |
| 红灯转绿后，队列何时放行 | [四组六车实验](sumo.md#绿灯放行)的放行顺序一致，单车过线时差最大 0.5 秒 | 给定灯色时序，未覆盖感应控制和下游回堵 |
| 切入后急刹，后车何时制动 | [八组切入实验](sumo.md#切入急刹)首次达到指定减速度的步次一致 | 两边人为对齐了后车开始响应的时刻，切入动作本身另行验证 |
| 车道收窄时谁先走 | [双车和三车实验](sumo.md#分段与并排行驶)的下游顺序一致 | 适用于测试中的车速、相对位置与标线权限 |
| 持续车流能通过多少辆车 | [六组固定需求](sumo.md#连续车流汇入)全部完成行程，中低负荷下通过量相同 | 高负荷入口等待偏长。估算饱和通行能力或评价匝道控制策略前，应按目标路网重新验证 |

## 跟驰和步进

[SUMO 的 Krauss](https://github.com/eclipse-sumo/sumo/blob/v1_24_0/src/microsim/cfmodels/MSCFModel_Krauss.cpp) 和 [IDM](https://github.com/eclipse-sumo/sumo/blob/v1_24_0/src/microsim/cfmodels/MSCFModel_IDM.cpp) 都通过跟驰模型向路网提供速度建议。Movara 的[确定性内核](../../../crates/movara-core/src/traffic_model/sumo.rs)也区分移动前车和固定停车点。比较两端的输入时，先把车辆参考点换算为车身净距。Movara 的 `Leader.gap` 已扣除车长，停车净距由模型再扣一次。将已扣停车净距的量直接传入会使车辆过早制动。

[SUMO 的动作步长](https://sumo.dlr.de/docs/Car-Following-Models/index.html)与跟车时距可以分别设定。[Movara 路网](../../../crates/movara-core/src/road_network/traffic.rs)每步决策，用弹道积分推进。慢反应驾驶员可以保持原加速度，紧急制动可提前介入。Krauss 随机慢化使用逐车、逐时距区间采样。比较随机车流时应分别运行多个种子，报告分布。相同种子仅用于各自系统内重放。

## 收窄处的换道协作

以右侧车道即将结束、左侧车道继续通行为例。右侧车需要确定自己能插在哪两辆车之间。左侧后车需要判断，按正常制动减速后，这个空隙是否足够。只用右侧车当前的速度外推，会漏掉它即将为左侧前车减速的情况。

| 决策 | SUMO 源码 | Movara 的做法与影响 |
| --- | --- | --- |
| 确定是否需要换道 | [LC2013 战略前视](https://github.com/eclipse-sumo/sumo/blob/v1_24_0/src/microsim/lcmodels/MSLCM_LC2013.cpp#L1230-L1328)使用路线和各车道可继续行驶的距离 | [车道规划](../../../crates/movara-core/src/road_network/lane_change.rs)沿唯一的并行后继前视，遇到分叉、路口或相邻关系改变时停止。复杂出口的选道可能不同 |
| 估计汇入速度 | [informLeader](https://github.com/eclipse-sumo/sumo/blob/v1_24_0/src/microsim/lcmodels/MSLCM_LC2013.cpp#L466-L651)考虑剩余距离、前车状态和超越机会 | `merge_speed` 计算停车约束及跟在目标前车后方所需的速度。对目标前车采用轻微减速预测，省略超越选择。并排同速时保留连续横移所需的等待 |
| 后车腾出空隙 | [informFollower](https://github.com/eclipse-sumo/sumo/blob/v1_24_0/src/microsim/lcmodels/MSLCM_LC2013.cpp#L656-L1012)根据计划速度向后车发送建议 | `yield_speed` 预测正常制动一秒后的净距，按跟驰响应校正下一步速度。双方从同一步初状态计算，后车按可能减速的情况预判。实际并线仍需满足前后安全间距 |
| 多辆车同时等待 | [MSLaneChanger](https://github.com/eclipse-sumo/sumo/blob/v1_24_0/src/microsim/MSLaneChanger.cpp#L365-L399)记录受阻车辆，[slowDownForBlocked](https://github.com/eclipse-sumo/sumo/blob/v1_24_0/src/microsim/lcmodels/MSLCM_LC2013.cpp#L1977-L2016)处理低速协作 | Movara 直接协调邻近车辆，尚未实现完整的受阻队列消息传递。高负荷下两侧等待时间和插入次序会有差异 |
| 执行换道 | [目标车道检查](https://github.com/eclipse-sumo/sumo/blob/v1_24_0/src/microsim/MSLaneChanger.cpp#L789-L900)区分前车、后车和重叠。本文 SUMO 基准使用瞬时换道 | Movara 提前打灯，连续横移，同时预留两条车道。可合法汇入且空间足够时，收窄车道上的车在末端前预留等待距离。开放出口与禁止跨线的边界另行处理 |

## 怎样比较连续车流

用同一份计划出发清单驱动两端。每个入口保留自己的队列，车辆未能进入时记录等待，继续尝试该队首车辆。Movara 可通过[本地固定需求接口](../python-api/session.md#固定入口需求)实现。若用 SUMO 的实际入网时刻作为 Movara 的计划时刻，上游排队差异会被隐藏。

逐车记录计划出发、实际入网、首次进入下游和行程完成四个时刻。先核对每辆车都经过收窄点，再看给定时间内的通过量、两侧入口等待和末车离网时间。即使完成总数相同，也可能有一侧长时间得不到通行机会。

当前样本使用直线平行车道、固定限速和单一出口。带加速段的独立匝道、不同车速、弯道、真实需求波动和路口回堵均需要独立实验。复现命令与逐组测量值见[原生轨迹验证](sumo.md#复现)。
