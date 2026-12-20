# 工程待办

本页集中维护当前活跃的工程任务与验收项。长期目标见[路线图](ROADMAP.md)，前端架构见[前端应用架构](workbench.md)，服务端协议见[平台架构](platform.md)。历史变更见 Git 记录。

## 已完成的重构基线

- [x] **核心瘦身与命名清洗**：移除旧标准路口 `Simulation`、废弃 `motion.rs`、旧 `movara-py` 绑定、v1 旧街区格式及全部静默空跑测试，将 Rust 测试由 28.5k 行精简为 ~5.3k 行硬断言端到端套件。
- [x] **M1 · 核心仿真层解耦**：拆分 `RoadNetwork.view`（`NetworkView`）与只读共享 `Arc<CompiledMap>`，将 `World` 拆分为 8 个清晰子状态模块，提升 `Ego` 为一等公民并补通 `ExternalControl` 权威运动学推进与多接触恢复。
- [x] **M2 · 场景分层与单向依赖**：移除 `movara-core::road_layout` 中全部 13 个场景编辑字段，建立 `movara-core` ← `model` ← `compile` ← `project`/`exchange` 严格单向依赖，拆分对外 `LayoutEdit` 与私有 `HistoryOp`，随库地图升级至 v3 并通过 OpenDRIVE 1.9 XSD 1.1 校验。
- [x] **M3 · 统一配置与共享服务**：收口环境、路障与世界配置至核心唯一 Schema，用 `tokio` + `axum` + `tower-http` + `clap` 重构 `movara-server` 为空载多工程、多窗口共享 HTTP/WebSocket 服务，强制 `run_id` 过期写入校验。

## 下一阶段 · 单一前端应用 `app/`（按 F1 → F4 推进）

### F1 · 统一骨架与 3D/2D 实时模拟驾驶闭环

- [ ] 引入 `ts-rs`，建立从 `movara-core`、`movara-scene`、`movara-server` 公开 DTO 自动生成 `app/src/generated/` TypeScript 类型的流水线。
- [ ] 初始化根目录 `app/`（`Bun` + `Vite` + `React 19` + `TypeScript` + `Tailwind CSS v4` + `shadcn/ui` + `zustand` + `@tanstack/react-query` + `react-resizable-panels` + `three` + `@react-three/fiber` + `@react-three/drei` + `@react-three/postprocessing`）。
- [ ] 搭建单一工作台骨架（顶栏模式切换 `Road | Traffic | Simulate | Drive`、左右可折叠大纲与检查器、共享运行状态条、持久中央视口）。
- [ ] 实现统一 Three.js 视口与相机系统：加载 `NetworkView` 渲染路面、标线、人行道、横道与发光信号灯，支持滚轮驱动的 3D 街景 ↔ 2D 卫星俯视图平滑过渡与正交锁定。
- [ ] 建立绕开 React 的高频 WebSocket 帧缓冲与 `useFrame` 插值管线，使用 `InstancedMesh` 渲染车辆、骑行者与行人。
- [ ] 打通 F1 完整闭环：加载 `HarborAvenue` / `RoadLab` / `WillowCircle`、播放/暂停/单步/倍速/重置、点选车辆与路口检查、键盘接管任意主车（`ExternalControl`）与碰撞锁定/恢复、实时切灯与触发行人横穿、双窗口直连同一 `session_id` 验证。

### F2 · 交通方案、环境表现与实验回放

- [ ] 在 `movara-server` 补充交通方案读写与会话创建绑定接口，保持唯一配置 Schema。
- [ ] 在 `app/` 的 `Traffic` 模式实现多套交通方案管理、起终车道路径预览、车流/人流配置、驾驶模型配比与信号配时编辑。
- [ ] 将 `EnvironmentState` 实时映射到 Three.js 天空光照、太阳方位、雾效、雨雪与路面湿滑表现。
- [ ] 在 `Simulate` 模式补齐场景事件编排、实时等待链/诊断查看、以及按步号记录与时间轴回放。

### F3 · 道路编辑工作区（接 `movara-scene` v3 事务）

- [ ] 在 `movara-server` 的 `/api/projects/{id}/...` 补齐 `RoadProject` 事务接口（应用 `LayoutEdit`、候选预览、撤销/重做、车道与渐变审查、导出 OpenDRIVE 1.9、保存工程）。
- [ ] 在 `app/` 的 `Road` 模式基于同一统一视口接入插件化编辑工具（选路、绘路与续画、横断面与渐变、路口转向与退让、信号标志与横道、底部纵断面曲线编辑）。
- [ ] 验证“编辑道路 → 撤销/重做 → 一键切换至 `Simulate` / `Drive` 在修改后的路网上直接开车”的端到端一致性。

### F4 · 视觉资产与桌面/外设扩展

- [ ] 接入合规基础 GLB 车辆、行人骨骼与周边城市建筑资产，验证 LOD、阴影与后处理帧时间预算。
- [ ] 在 `Drive` 模式补全座舱视角与浏览器原生 Gamepad API 方向盘/手柄输入接入。
- [ ] 按实机实验需求评估并接入 Tauri 桌面封装与跨平台打包。

## 核心仿真与科研持续项

- [ ] **性能与规模跟踪**：跟踪港湾大道 120 名行人、高密度混合车流在高倍速推进下的单步耗时与前端双窗口帧时间分布。
- [ ] **行人空间与复杂行为**：扩展广场面域寻路、多段安全岛分段过街、以及主试按时刻/区域触发的合规与违规横穿实验。
- [ ] **SUMO 与拥堵标定**：在相同出行清单下持续核对固定路线与动态改道误差，区分排队消散、下游回堵与信息延迟。
- [ ] **多段检查点与分支复现**：完善完整运行态检查点保存与分叉继续推进，确保干预分支在首次分叉前与主线严格逐帧一致。
- [ ] **Python API 重接**：待服务端与运行接口完全稳定后，在 `python/` 重新接入简洁的 Python 实验客户端（优先复用共享服务协议与按需进程内批跑）。
