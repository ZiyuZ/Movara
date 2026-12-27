# 工程待办

本页集中维护当前活跃的工程任务与验收项。长期目标见[路线图](ROADMAP.md)，前端架构见[前端与渲染](frontend.md)，服务端协议见[平台架构](platform.md)。历史变更见 Git 记录。

## 已完成的重构基线

- [x] **核心瘦身与边界收口**：移除旧标准路口 `Simulation`、废弃 `motion.rs`、旧 `movara-py` 绑定、v1 旧街区格式、旧离线 `movara-scene` CLI、`.movara.scene` 摘要包、`sha2` 与 `cap-std`、线上 CI 门禁及低价值微观单元测试，保留 SUMO/CARLA 对标回归与 `movara-server` 端到端会话测试。
- [x] **M1 · 核心仿真层解耦**：拆分 `RoadNetwork.view`（`NetworkView`）与只读共享 `Arc<CompiledMap>`，将 `World` 拆分为 8 个清晰子状态模块，提升 `Ego` 为一等公民并补通 `ExternalControl` 权威运动学推进与多接触恢复。
- [x] **M2 · 场景分层与单向依赖**：移除 `movara-core::road_layout` 中全部 13 个场景编辑字段，建立 `movara-core` ← `model` ← `compile` ← `project`/`exchange` 严格单向依赖，拆分对外 `LayoutEdit` 与私有 `HistoryOp`，随库地图升级至 v3 并通过 OpenDRIVE 1.9 XSD 1.1 校验。
- [x] **M3 · 统一配置与共享服务**：收口环境、路障与世界配置至核心唯一 Schema，用 `tokio` + `axum` + `tower-http` + `clap` 重构 `movara-server` 为空载多工程、多窗口共享 HTTP/WebSocket 服务，强制 `run_id` 过期写入校验。

## 工作台功能与验收

### F1 · 统一骨架与 3D/2D 实时模拟驾驶闭环

- [x] 引入 `ts-rs`（可选 `ts-export` 特性与 `just gen-types`），从 `movara-core` 与 `movara-server` 公开 DTO 自动生成 `app/src/generated/` TypeScript 类型。
- [x] 初始化根目录 `app/`（`Bun` + `Vite` + `React 19` + `TypeScript` + `Tailwind CSS v4` + `shadcn/ui` + `i18next` + `zustand` + `@tanstack/react-query` + `react-resizable-panels` + `three` + `@react-three/fiber` + `@react-three/drei` + `three/tsl`）。
- [x] 搭建单一工作台骨架（四模式差异化工作区 `Road | Traffic | Simulate | Drive`、亮暗双主题与中英文即时切换、左右可折叠大纲与检查器、共享运行状态条、持久中央视口）。
- [x] 实现统一 Three.js 视口与语义 LOD 相机系统：加载 `NetworkView` 渲染电子地图层与按需加载的 `Street3DLayer` 街景层，支持 `Auto`（220m/280m 滞回平滑过渡）、`2D`（含独立正交锁定开关）、`3D` 及 `Chase`/`Hood` 驾驶视角。
- [x] 建立绕开 React 的高频 WebSocket 帧缓冲与 `useFrame` 插值管线，使用 `InstancedMesh` 渲染车辆、车灯、骑行者、行人、信号灯与路障。
- [x] 打通 F1 完整闭环：加载 `HarborAvenue` / `RoadLab` / `XinjiekouSquare` 与本地 `.movara.json`/`.xodr`、播放/暂停/单步/重置、点选车辆与路口检查、键盘接管任意主车（`ExternalControl`）、断线自动归零与碰撞锁定/恢复、实时切灯/行人横穿/路障投放、双窗口直连同一 `session_id`。

### F2 · 交通方案、环境表现与实验回放

- [x] 在 `movara-server` 补充交通方案读写与会话创建绑定接口，保持唯一配置 Schema。
- [x] 在 `Traffic` 工作区管理多套方案、预览起终车道路线、配置背景交通与起讫车流、驾驶模型、初始天气和信号配时，按方案启动实时会话。
- [x] 在交通方案中编辑驾驶员类别配比和定时天气。
- [x] 在地图上选择行人起讫点，预览步行路径并写入交通方案。
- [x] 将 `EnvironmentState` 实时映射到 Three.js 天空光照、太阳方位、雾效、雨雪与路面湿滑表现。
- [x] 在交通方案保存实验事件，支持时间轴调度、区域选点与高程、组合条件和事件链。仿真时可查询执行状态、目标与跳过原因。
- [x] 在 `Simulate` 模式提供事件编排、触发与取消、碰撞与事件日志、低速车辆定位、遥测、按步号回放和 JSON 导出。
- [x] 提供车辆等待链追踪，区分信号控制、避让行人和下游阻塞。

### F3 · 道路编辑工作区（接 `movara-scene` v3 事务）

- [x] 服务端托管空白、v3 和 OpenDRIVE 工程，提供道路摘要、事务预览与提交、撤销重做、车道与渐变审查、OpenDRIVE 1.9 和工程导出。运行会话固定路网修订。
- [x] 道路工作区接入参考线拖动、直线和曲线绘制、环岛、横断面、车道渐变、路口控制、纵断面与大纲定位。
- [x] 验证空白工程绘路成网、编辑随库工程、撤销重做、导出回读、启动仿真与驾驶接管。
- [x] 支持两端延伸、逐车道转向限制、分进口停车让行与让行标志、路口退距、分段标线和可拖动的底部纵断面。
- [x] 打通道路与交通的路口选择、固定周期灯色与放行路径预览、灯段调时、配时复用和按方案保存排队反应。
- [x] 支持点选进出口车道建立连接，按桩号编辑单车道宽度与限速，按模板调整放行顺序并在地图核对同放路径。
- [x] 编辑平面控制点和切线，合并相接道路，批量修改车道宽度与限速，分侧设置人行道宽度和放置路段横道。
- [x] 按进口修改路口几何，拖动连接线两端手柄，放置分方向的限速和解除限速标志。
- [x] 固定标志库、导向图案与自定义路面文字、虚实组合线、横断面模板与多路批量应用。
- [x] 分隔式道路和中段匝道、相接道路切线对齐、本地图片与点云参考、米制 GeoTIFF 高程采样。
- [x] 按进口、左转专用道和行人方向编辑放行矩阵，增删和重排阶段，沿同一道路批量协调相位差。
- [x] 逐车道灯头控制、跨连续路段的双向相位差建议、路侧停靠与交通标志约束。临时路障和警示锥归入实验事件。

#### 静态编辑能力对照

按工作台中可完成的任务对照 RoadRunner。范围只含固定道路与设施。后端已支持、界面仍需手写命令的操作单列为缺口。

| 工作流 | Movara 当前可操作 | 仍需补齐 |
| --- | --- | --- |
| [道路平面](https://www.mathworks.com/help/roadrunner/ref/roadplantool.html) | 绘制、延伸、吸附、分割合并、控制点、独立切线和纵断面 | 复杂分层道路编辑和跨路约束联动 |
| [车道](https://www.mathworks.com/solutions/automated-driving/roadrunner-tutorial/customizing-lanes.html) | 车道数、宽度曲线、多车道批量宽度与限速、跨段变宽与过渡模板、自行车道和人行道 | 按交通量优化渐变长度 |
| [标线](https://www.mathworks.com/videos/getting-started-with-roadrunner-lane-marking-creation-in-roadrunner-1586439047127.html) | 分段边线、中心线、虚实线、导向图案、路段横道和文字 | 自定义虚线节距、矢量图形导入 |
| [路口](https://www.mathworks.com/solutions/automated-driving/roadrunner-tutorial/creating-junctions.html) | 自动连接、手工配对进出口车道、转向禁行、连接线切向手柄、逐进口几何和让行标志 | 连接线中间控制点和多路口批量编辑 |
| [信号](https://au.mathworks.com/help/roadrunner/ug/create-traffic-signals-at-junctions.html) | 模板和自定义放行矩阵、灯色时间轴、同放交织检查、逐车道灯组、配时复制和双向绿波 | 路网多干道联合优化、考虑排队的带宽估算 |
| [地图与场景](https://www.mathworks.com/help/roadrunner/) | OpenDRIVE 交换、场景模型、图片和点云参考、GeoTIFF 高程采样 | 坐标系转换、大范围地形分块与多图层管理 |

### F4 · 视觉资产与桌面/外设扩展

- [x] 新街口广场示例接入随库 GLB、独立本地覆盖、三套商圈交通方案和按编译路网校验的 Blender 构建脚本。
- [x] 街景按路网布设建筑、树木与路灯，接入程序化地表纹理及昼夜亮灯。
- [x] 接入可选本地 GLB 车辆、自行车和行人骨骼动画，提供极简几何模式。
- [x] 标准手柄通过浏览器 Gamepad API 驾驶，失焦或断开时释放输入。
- [x] 增强非机动车混行（`CyclingPolicy`：普通/共享/电动/外卖、横向穿插、结伴骑行、借道让行与非规范骑行）及 `ConflictLab` 11 套事故对照实验与参数扫描导出。
- [x] **补齐 `movara-cli` 覆盖**：将 `/safety-trial` 批量扫描与 CSV 导出（`movara study run`）、`/signal-cycle`、`/review/signals`、`/walk-preview`、全部交通模型预设、自定义配时与 `CyclingPolicy` 完整接入在线命令行。
- [x] **升级安全研究指标**：修复 `t == 0` 初始重叠在冲突预测中的漏报，补齐适配弯道与路口转向的 PET（后侵入时间）与 DRAC（避撞所需减速度）指标并接入工作台与 CSV 导出。
- [x] 在文档站提供[在线 Demo](https://ziyuz.github.io/Movara/demo/)，支持在浏览器中运行仿真和导出工程。
- [ ] 在实机上核对车前相机遮挡、风挡雨刷、轮胎水雾、车灯反射、近景人物和轮胎贴地。分别比较两种渲染后端，记录驾驶帧时。
- [ ] 用实测水深、车速与制动距离标定积水对轮胎附着的影响。
- [ ] 在目标设备验证 LOD、阴影与后处理帧时间预算，标定方向盘、踏板与座舱视角。
- [ ] 按实机实验需求评估并接入 Tauri 桌面封装与跨平台打包。

## 核心仿真与科研持续项

- [ ] 标定行人在街角转弯与绕行时的身体朝向，记录朝向与位移夹角、脚底滑移量和转弯半径。
- [ ] 为狭窄人行道上的对向骑行者评估减速、错身和等待空间，减少停车掉头。
- [ ] 研究车辆在障碍前停车且前方空间不足时的脱困条件，核对倒车净空与后车响应。
- [ ] 按车身、骑行类型和路口几何分别标定连续换道、窄口合流与长时间拥堵下的通行行为。
- [ ] **性能与规模跟踪**：跟踪港湾大道 120 名行人、高密度混合车流在高倍速推进下的单步耗时与前端双窗口帧时间分布。
- [ ] **行人空间与复杂行为**：扩展广场面域寻路、多段安全岛分段过街、以及主试按时刻/区域触发的合规与违规横穿实验。
- [ ] **SUMO 与拥堵标定**：在相同出行清单下持续核对固定路线与动态改道误差，区分排队消散、下游回堵与信息延迟。
- [ ] **多段检查点与分支复现**：完善完整运行态检查点保存与分叉继续推进，确保干预分支在首次分叉前与主线严格逐帧一致。
- [ ] **Python API 重接**：待服务端与运行接口完全稳定后，在 `python/` 重新接入简洁的 Python 实验客户端（优先复用共享服务协议与按需进程内批跑）。
