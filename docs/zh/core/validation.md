# 技术验证计划

## 基础回归

用[最小实验](prototype.md)复核工程和会话。科研行为对照使用 [SUMO](sumo.md) 和 [CARLA](carla_tm.md) 参考数据，分别报告通过量、等待、停车和放行。私有地图单独记录来源、版本和实际覆盖的工况。

## 三车换道对照

```sh
echo '464_1477 -1 63.29 41.026 17.108 16.255 18.879' | cargo run --locked -p movara-core --example merge_probe
cargo test --locked -p movara-core --example merge_probe
```

每行依次输入样本名、换道方向（左为 -1，右为 1）、目标车道前后净距（米）、并线车、前车和后车的初速（米/秒）。固定道路全长 700 米，分别在起点前方 105、140、200 米结束虚线。MovaraNative 以 50 毫秒步长运行 6 秒，输出开始换道、车心跨线、进入目标车道的时刻（空值表示尚未发生）、后车速度变化、后车峰值减速度和接触次数。

示例取自美国联邦公路管理局的 [NGSIM 轨迹数据](https://data.transportation.gov/d/8ect-6jqj)。464 号车在第 1477 帧从第 4 车道进入第 3 车道。初值取第 1447 帧，前车为 447 号，后车为 483 号。到第 1507 帧，实测后车降速约 1.00 m/s。仿真只保留三车，使用统一车长和人工设置的虚线长度，适合检查标线位置对制动的影响。比较速度变化时应同时核对是否发生换道。

## 复核驾驶行为

在仓库根目录运行以下命令。第一条输出标准驾驶员直路换道、分段限速、红灯停车、接管交还等测试结果。第二条在带信号灯的路网上检查六车排队。其余命令读取指定工程的交通方案并输出 JSON，适合比较同一输入在两次构建中的变化。

```sh
cargo test --locked -p movara-core --lib native_ -- --nocapture
cargo test --locked -p movara-core --test native_driving -- --nocapture
cargo test --locked -p movara-core --lib countdown_tests
cargo run --release --locked -p movara-runtime --example driving_metrics -- assets/maps/HarborAvenue.movara.json 30
cargo run --release --locked -p movara-runtime --example driving_metrics -- assets/maps/ConflictLab.movara.json 30 0
cargo run --release --locked -p movara-runtime --example driving_metrics -- assets/maps/ConflictLab.movara.json 30 0 --trace-ego
cargo run --release --locked -p movara-runtime --example driving_metrics -- assets/maps/XinjiekouSquare.movara.json 180 1
cargo run --release --locked -p movara-runtime --example driving_metrics -- assets/maps/XinjiekouSquare.movara.json 180 1 --countdown=off
```

`driving_metrics` 直接读取本地工程，使用方案中的模型、初始车辆和随机种子。路径后的两个可选参数依次为整秒时长和从零开始的方案编号，默认运行当前方案 30 秒。运行时无需启动服务、重新导出工程或加载三维模型。

使用 MovaraNative 时，报告的 `signal_lanes` 按路口、进口方向和车道列出实际过线次数，保留零通行的机动车道。计数以车头越过停止线为准，与车辆驶完整条路线的到达数分开统计。其他模型不提供这项数据。

默认步长为 50 毫秒。对照桌面默认会话时，在两条命令末尾都加上 `--step-ms=20`。步长可选 1 至 1000 的整数毫秒，最后一步按剩余时长截短。不同步长会改变感知采样与车辆状态，应在相同步长下做对照。

最后两条命令分别运行新街口午间方案和关闭倒计时的对照组。`--countdown=on` 或 `--countdown=off` 覆盖本次回放中各信号路口的显示器配置，报告中的 `countdown_override` 标明覆盖值。省略参数时保留原配置。使用 `--seed=3552` 等参数可复核其他种子。这些操作只修改内存中的方案副本。

| 字段 | 解读 |
| --- | --- |
| `native_braking` | 按生效约束统计减速度超过 0.1 m/s² 的累计车秒，并记录峰值所在的车辆和时刻。 |
| `emergency_episodes`、`hard_braking_episodes` | 分别统计连续的紧急制动请求和实际减速度超过 4.5 m/s² 的片段。后者是回归筛选阈值。 |
| `hard_braking_onsets` | 每个强制动片段只记起始一步。按 `cause` 确定制动原因，`stop` 是当时最近的停车目标。例如，一辆跟车制动的车也可能看到远处的红灯。 |
| `brake_limit_exceedances` | 逐步记录原生车辆实际减速度超过该步物理制动上限的情况，同一制动片段可能有多条记录。车道、路口与信号相位取步末状态，驾驶员的观察时刻见 `step.native_driver.observation_time_s`。 |
| `green_passages` | 原生机动车在绿灯下通过停止线的次数。同一辆车可以经过多个路口，车流规模和任务到达数另计。 |
| `signal_crossings` | 原生机动车在红黄灯下越过停止线的记录，包括同一步驶离路网的车辆。`lane` 和 `junction_id` 取实际过线位置，`signal_at_start` 取步初对应车道的灯色。若连续以信号灯为停车目标，`signal_approach` 给出首次以该灯为目标时的车速、立即全力制动的预计距离和到线的实际行程。 |
| `ego_trace` | 加 `--trace-ego` 后记录初始主车的位置、车速、该步加速度、换道与开门状态。记录零时刻和每个跨过 0.2 秒采样边界的步末，每步最多一条。没有主车时返回空数组。到达时刻以 `ego_arrival_s` 为准。 |
| `peak_jerk_mps3`、`peak_jerk_event` | 同一车辆连续两步的纵向加速度差绝对值除以步长，包含紧急制动和刹停。峰值事件列出车辆、车道、时刻、前后两步的加速度和生效约束。 |
| `closest_observation` | 记录最小感知纵向间距及该步末的两车速度、OpenDRIVE 车道、中心平面距离和车身平面重叠检查。轨迹投影和观测延迟都会影响间距。前车已离场等情况下无法复核的字段为 `null`。 |
| `impacts` | 统计本次运行新发生的动态接触。单步末的平面重叠检查只用于复核最小间距，连续碰撞检测还会考虑步内运动。 |
| `lane_changes_started`、`lane_changes_completed` | 记录进入换道状态和进入目标车道的次数。统计结束时可能还有车正在换道。 |
| `arrivals`、`ego_arrival_s` | 仅统计有出行任务且实际产生到达事件的车辆。主车没有到达事件时可查看 `initial_ego_at_end`。 |

检查路口停车时，先比较 `step.start_speed`、`step.requested_speed` 和 `end_speed_mps`。如果步末速度骤降，检查 `step.path_limited_m` 与 `step.swept_clipped_m`，分别核对沿路行程限制和碰撞检测对位移的影响。结合 `immobilizing_contact` 和停车原因复核是否发生碰撞。正常的紧急制动也可能超过 4.5 m/s²，仍在车辆制动能力内时不会进入 `brake_limit_exceedances`。

对越线记录比较 `signal_approach.distance_m` 和 `minimum_braking_m`。前者更小时，按当步附着与建压状态，立即请求紧急制动也会越线。复核时还需检查信号是否可见、驾驶员反应时间和后续冲突。灯色切换瞬间应以步初信号为准，步末相位仅供定位。单步观测无法覆盖所有车辆与所有时刻。

比较两版车流时固定工程、方案、种子、时长和步长。同时报告到达数、接触、换道完成数和峰值车辆数。对行人、骑行者及突发障碍的避险要复核停车距离和路权。单纯减少强制动次数可能掩盖避让不足或通行量下降。

高模缓存与视点预取可在 `app` 目录运行 `bun test tests/vehicleDetail.test.ts tests/vehicleTemplates.test.ts`。在桌面端保持场景、视点和时刻相同，等首次预取结束再往返切换仿真与驾驶面板，核对重复资源请求和纹理解码次数。切换到新视点或超出闲置缓存容量时允许加载新的资源。

## 重构时如何确定预期结果

从实验目的、原始输入和独立参考确定断言。先检查旧测试使用的地图、参数、单位、默认值与当前研究问题是否一致。旧接口、字段名和固定快照的差异用于定位变化。对过时的假设，更新用例和预期依据，保留原始样本与差异说明。

例如，在 [Town10](../../../assets/maps/Town10HD_Opt/Town10HD_Opt.xodr) 上分别读取源地图与编译路网。按源标识、入口车道、连接端点、出口车道核对实际方向。独立核对道路与车道的分段限速、单位、起止位置和适用范围。再以受影响路段对照行驶速度、轨迹与信号时序。仅比较两次编译结果不能发现两次都遗漏的输入。

有意改变科研行为时，记录旧结果、变更理由、独立依据、新结果和受影响的实验。原始记录留作复核。对原因未明的偏差，先定位首次分歧及相关输入，再判断代码或测试需要怎样修正。

## 后续验收

- 首先证明控制者和只读观察者的时钟边界，再检查重连和故障恢复。
- `just check-wasm` 验证目标库构建。浏览器需要独立证明断网推进、查询和重置。桌面原生路径单独验证。
- 使用同一驾驶输入检查无头与交互运行的轨迹、碰撞前速度、交还和回放。渲染频率改变时核对同一逻辑步。
- 新工作台以[实际使用流程](../workbench.md)验收。记录编辑、撤销、试跑返回和保存重开的操作与实机画面。
