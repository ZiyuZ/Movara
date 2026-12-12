# OpenDRIVE 自动交通与 SUMO、CARLA 的实现对照

[OpenWorldTraffic](../../../crates/movara-core/src/road_network/mod.rs) 负责交通需求、车辆状态、路线选择、信号、冲突处理和位移执行。模型决定跟驰响应，并参与换道预测。相同的道路和步长下，跟驰速度、制动指令与最终轨迹仍需分开比较。

`MovaraNative` 使用独立的[过街让行和遮挡响应](pedestrians.md)，并允许本地 Python [批量提交策略动作](../python-api/session.md#批量车辆控制)。与参考模型对照时应固定行人模型、人数与外部动作来源。

## 验收

按研究场景判断行为是否一致。先检查是否让行、谁先通过、是否完成汇入和是否有车辆意外离网，再比较响应时间、最低速度、净距和队列消散时间。涉及安全边界时，单独检查接触、异常制动和位移裁剪。两组车流即使均速接近，若让行顺序相反或车辆在收窄处消失，也应判为该场景未通过。

误差范围随工况和研究问题设定。例如在初速 10 米/秒的双车汇入实验里，一秒请求时差对应约 10 米的行驶距离。研究突发切入时，还需根据剩余碰撞时间设定更窄的响应窗口。已有内核数值回归继续保留，用来定位公式和积分变化。

在仓库根目录运行 `just verify-traffic`。命令依次检查场景包与源地图的运行一致性、随仓库提供的原生轨迹、路口排队、换道和信号响应。全程无需启动上游仿真器。若本机有 `.local/maps/` 下的 ScenarioBasic、TunnelAndBridge 和 USCityBlockBidirectional，还会运行相应的真实地图回归。缺少地图时仅跳过对应的本地样图。

### 检查任意导入地图

在已构建 Python 扩展的环境中运行[逐车诊断脚本](../../../python/benchmarks/traffic_trace.py)。脚本接受 `.xodr` 或 `scene.movara`，按步输出 CSV。加入 `--compare-scene` 时，先核对两份路网的车道信息，再按相同初始条件同步推进两个独立会话，逐步比较机动车决策及包括行人和非机动车的状态数组。首次出现差异时命令失败并报告对应步和车辆。省略该选项即可单独采集一份轨迹。

```powershell
python python/benchmarks/traffic_trace.py data/town.xodr --model CarlaTm --seed 2026 --steps 500 --compare-scene data/town/scene.movara > trace.csv
```

默认步长为 0.02 秒，目标在网车辆数为 24。可用 `--dt` 和 `--vehicles` 覆盖。输入文件摘要用于区分采集来源。对照范围为[逐车诊断字段](../python-api/session.md#逐车诊断)，不包含三维外观。固定目标车辆数会触发补车，比较不同模型的通行量时还需统一出发清单与路线。

## 已测边界

| 参照实现 | 可复现的实验 | 还需独立验证 |
| --- | --- | --- |
| [SUMO 1.24.0](sumo.md) | Krauss 与 IDM 双车接近、计划停车，两种积分方式。另有固定红灯下的双车路网验证、六车绿灯放行、切入后急刹的纵向响应，以及 LC2013 靠右、分段收窄、双车让行、三车并排汇入和六组固定需求收窄 | 高负荷入口等待、真实匝道、多分支选道、感应信号相位、路口让行、随机慢化 |
| [CARLA 1.0 Traffic Manager](carla_tm.md) | 四种直路速度目标下的踏板回放和闭环行驶，两种跟车距离下接近静止前车，两组移动前车急刹。另有 Town10HD_Opt 无灯路口两种到达次序的实跑记录和分段路网回归 | 切入、弯道、强制换道、横向控制、不同车型与持续排队 |
| [Gipps 1981](conflict_resolution.md#跟驰模型) | Movara 内部的多步长、急刹和停车间距回归 | 独立参考实现与实测轨迹 |

原生对照分别使用 SUMO 与 CARLA 发布程序生成数据，常规测试直接读取仓库内的轨迹。误差按测试场景和版本报告。实车拟合需要额外观测数据。

## SUMO 跟驰与执行

[SUMO 反应时间说明](https://sumo.dlr.de/docs/Car-Following-Models/index.html) 区分仿真步长、决策间隔 `actionStepLength` 与期望时距 `tau`。Movara 每步重算跟驰，慢反应驾驶员可保持上一步的加速度，紧急制动可覆盖保持值。独立内核支持弹道和半隐式欧拉两种积分，路网使用弹道积分。详情见[核心行为差异](sumo_behavior.md)和[参数与原生轨迹对照](sumo.md)。

[SUMO 随机慢化](https://github.com/eclipse-sumo/sumo/blob/b72eb3fabc806681f8c9048999a33dd8d64092b1/src/microsim/cfmodels/MSCFModel_Krauss.cpp#L42-L95) 支持独立的 `sigmaStep`。Movara 按种子、车辆 ID 和步中点所在的时距区间采样，低速时减弱慢化幅度。比较排队启动时应先关闭两边的随机慢化，再单独测首车起步延迟和放行车头时距。

## SUMO 换道

SUMO 的默认换道模型 [LC2013](https://sumo.dlr.de/docs/Definition_of_Vehicles,_Vehicle_Types,_and_Routes.html) 分别控制战略换道、协作、速度收益与靠右行驶。[换道模型](https://github.com/eclipse-sumo/sumo/blob/b72eb3fabc806681f8c9048999a33dd8d64092b1/src/microsim/lcmodels/MSLCM_LC2013.cpp#L100-L117) 可向[前车](https://github.com/eclipse-sumo/sumo/blob/b72eb3fabc806681f8c9048999a33dd8d64092b1/src/microsim/lcmodels/MSLCM_LC2013.cpp#L466-L521)和[后车](https://github.com/eclipse-sumo/sumo/blob/b72eb3fabc806681f8c9048999a33dd8d64092b1/src/microsim/lcmodels/MSLCM_LC2013.cpp#L656-L724)传递协调请求，随后参与纵向速度修正。[目标车道检查](https://github.com/eclipse-sumo/sumo/blob/b72eb3fabc806681f8c9048999a33dd8d64092b1/src/microsim/MSLaneChanger.cpp#L770-L924) 分别调用相关车辆的跟驰模型求安全间距。

[Movara 换道](../../../crates/movara-core/src/road_network/lane_change.rs) 结合后继车道需求、绕障、速度收益、礼让权重和前后车制动约束。Krauss 使用弹道跟驰预测及安全间距，IDM 使用动态期望间距，CarlaTm 使用逐车设置和控制器副本预测踏板响应。Gipps 的假想换道仍使用 IDM 加速度。换道时预留目标车道并连续改变横向位置。当前的礼让与收益阈值只覆盖 LC2013 的部分行为。

### 地图换道许可与模型对照

五种车辆模型都先检查[地图换道许可](network.md#换道许可)。在 200 米双车道直路上，车辆从 `-2` 道出发，前方 46 米处有障碍物。[绕障回归](../../../crates/movara-core/tests/phase2q_lane_change.rs)固定种子 42，步长 0.02 秒，检查 520 步的位姿、速度和车道。许可为 `both`、`increase` 或省略时，向 `-1` 道并线的轨迹在同一预设内一致。许可为 `none` 或 `decrease` 时，车辆留在原车道并停车。

[CARLA 的路网构建](https://github.com/carla-simulator/carla/blob/3ea166118d2c3c094b13b15c5b7a66a9a279998d/LibCarla/source/carla/trafficmanager/InMemoryMap.cpp)按航点的可换道方向建立相邻连接。SUMO 1.24.0 的 `netconvert` 默认导入双向各两车道直路时，单独切换 `laneChange` 的四种取值或省略该属性，生成的车道均未写出 `changeLeft` 和 `changeRight`。对照换道策略时应先核对两侧实际允许的方向和区间。以上绕障实验检验 Movara 的路网约束，LC2013 请求时机和后车响应另见[换道对照](sumo.md)。

## CARLA Traffic Manager

本次以 [CARLA 1.0 源码](https://github.com/carla-simulator/carla/tree/3ea166118d2c3c094b13b15c5b7a66a9a279998d/LibCarla/source/carla/trafficmanager) 和相同版本的 Windows 发行包为参照。早期审查使用 [0.9.16](https://github.com/carla-simulator/carla/tree/294096eb1c38eabf246e4f3a9cdab704e33a7f4c)，两个版本的数值结果应分开记录。

| 职责 | Movara 的处理与边界 |
| --- | --- |
| 路线 | 维护有向车道前视队列，允许指定连续后继。CARLA 的坐标路径、转向动作序列与强制换道需要单独转换。 |
| 碰撞预测 | 直路跟驰使用前车投影、速度相关距离与跟踪状态。交叉运动采用冲突图和扫掠检查，尚未复现沿整条路线的多边形碰撞协商。 |
| 信号与路权 | 红黄灯按逐车概率采样。无灯交叉车流按到达顺序放行。排队判定由路网几何和连接关系决定。 |
| 运动 | 根据目标速度与前车风险产生油门和制动，沿车道积分。车辆动力学采用简化响应，横向位置由车道和换道过程确定。 |
| 运行控制 | 本地 Python 可调速度、跟车距离、信号响应、自动换道和逐车路线。混合物理、休眠车辆重生、按对象忽略碰撞等接口尚未提供。 |

参数单位、数据采集及运行示例见 [TM 验证与接口](carla_tm.md)。

## 跨地图处理

场景导入时将道路转换为有向车道和连接关系，保留路口归属、信号控制与三维几何。运行时依据已编译的路网建立冲突关系。相同路口编号下可能同时有交叉口、旁通车道与不同标高的道路。只有通往同层机动车交叉冲突的无灯连接车道参加队列。车辆途经分段连接车道时，在入口处执行停车规则。缺少路口归属时，车辆继续遵守几何冲突让行规则。

[跨地图测试](../../../crates/movara-core/tests/phase2_conflict_graph.rs) 从 OpenDRIVE 数据重新建网，改变道路编号、路口标识、原点与方向，检查到达顺序、停稳时长、独占放行和路线消耗。另用同编号的旁通车道和抬高 6 米的跨线桥检查误停车。真实地图用于回归测试，运行时规则无需识别地图名称。

## 按风险安排验证

1. **停车和急刹。** 先在单车道固定初始净距、初速、前车制动曲线与路面条件，关闭随机慢化。分别验证可行停车、制动能力不对称、步内停车和初始距离不足。保留最小净距、停车误差、超出制动能力的请求、位移限制与扫掠裁剪次数。仅检查无重叠会漏掉异常制动。
2. **换道与路口。** 固定后车到达速度和合流时刻，比较换道前预测与实际后车减速度。无灯路口交换车辆 ID、保留到达次序，再交换到达次序、保留 ID，检查通行顺序与最长等待时间。这能区分优先权差异和执行顺序影响。
3. **交通流与随机性。** 固定出发清单、路线、时段和信号，区分计划出发与实际插入。先比较无噪声结果，再按多种子重复，报告起步延迟、车头时距分布、队列消散时间、完成行程数与干预率。不同系统采用独立随机流，相同种子只保证各自可复现。按目标在网车辆数补车会改变需求，不能直接用于同需求通行量对照。
4. **接口和控制层。** 若目标是迁移 CARLA 场景，优先定义逐车路线、动作查询、速度单位与信号语义的验收用例。若目标是复现控制输出，还需单独验证车辆动力学、横向误差、转向、油门和制动。标量速度接近只能支持纵向响应的比较。

现有 [traffic_probe](../../../crates/movara-core/examples/traffic_probe.rs) 可对照 Movara 内部的巡航初态和跟驰初态。跨仿真器实验还需记录各自的版本、积分方式、决策周期、速度基准和场景输入。不同系统对同一输入的差异与实车拟合误差应分别报告。
