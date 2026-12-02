# 环境、路面动力学与道路异常设计

本文定义 Movara 面向驾驶模拟的环境系统、路面附着动力学耦合以及道路抛洒物异常实体的核心架构与分阶段实现路线。

## 设计原则

1. **单一真源**：天气参数、局部路面附着状态与道路异常实体全部由 `movara-core` 维护，并通过快照统一下发给客户端与 Python 接口。
2. **视觉与动力学同步**：雨雪、积水与结冰同时驱动渲染表现和车辆动力学参数，避免仅做视觉特效而无物理响应。
3. **单一边界坐标规范**：所有环境区域与抛洒物坐标在核心层统一使用右手 Z-up（ENU），客户端仅在导入与桥接边界归一化到 `MovaraWorld` 与 `MovaraEntityLocal`。

## 核心数据模型（`movara-core`）

### 1. 全局环境状态（`EnvironmentState`）

- `sun_elevation_deg` 与 `sun_azimuth_deg`：太阳高度角与方位角，同时驱动 3D 光照与后续视觉传感器的光照/逆光模型。
- `precipitation`：降水类型与强度，支持 `None`、`Rain(f64)` 与 `Snow(f64)`（强度范围 `0.0..=1.0`）。
- `fog_visibility_m`：气象能见度（米），同时驱动 3D 距离雾效与后续背景交通/传感器视距约束。
- `road_wetness`（`0.0..=1.0`）与 `snow_cover`（`0.0..=1.0`）：全局路面湿滑度与积雪覆盖率。
- `global_friction_scale`：由路面状态派生的基础附着系数缩放（干燥 `1.0`、湿滑 `0.68`、积雪 `0.42`、结冰 `0.25`）。

### 2. 局部路面微区（`SurfacePatch`）

支持在指定道路或三维区域叠加局部路面状态，用于构建局部积水、暗冰、油污或积雪带：

- 空间范围：2D 多边形或沿车道区间 `(lane_index, s_start, s_end)`，附带高程区间以区分立交上下层。
- 物理属性：附着系数 `friction_scale`、滚动阻力增量 `rolling_resistance` 与路面类型标签（`Wet`、`Puddle`、`Snow`、`Ice`、`Oil`）。
- 查询接口：`effective_surface_at(position: Vec3) -> SurfaceProperties`，优先取局部微区与全局环境中的最保守附着系数。

### 3. 道路抛洒物与静态异常（`RoadHazard`）

将道路上的非常规静态障碍统一建模为可查询、可碰撞、可配置的异常实体：

- 分类：`Debris`（纸箱、轮胎碎片等）、`Cone`（施工锥桶）、`FallenCargo`（掉落货物）、`Pothole`（路面坑洼）。
- 几何与物理属性：三维位姿 `Pose3`、包围盒尺寸 `length × width × height`、碰撞语义（刚性阻挡、可撞飞轻质物或颠簸坑洼）。
- 生命周期：支持场景初始化注入与运行时命令动态投放。

## 三端联动机制

### `movara-core`（确定性内核）

- 每步将 `EnvironmentState` 与活跃 `RoadHazard` 列表写入快照。
- 背景自动巡航车辆根据当前位置的有效附着系数缩放最大安全减速度与过弯限速，雨雪天自动拉大跟车时距并提前制动。
- 背景车辆前方探测到阻挡型 `RoadHazard` 时执行减速停等或换道绕行，并触发刹车灯与转向灯。

### Godot 4 客户端（Jolt 物理与 3D 渲染）

- **Jolt 主车动力学**：`JoltEgoVehicle` 按四个车轮所在位置的有效附着系数缩放 `LATERAL_GRIP`、`BRAKE_FORCE` 与 `ENGINE_FORCE`，体现雨雪路面的制动变长、大油门打滑与弯道侧滑。
- **路面与天气渲染**：
  - 依据 `road_wetness` 降低路面材质粗糙度并增强镜面反射，呈现雨天湿滑反光。
  - 依据 `snow_cover` 在路面与路缘叠加积雪混合表现，并驱动降雨/降雪 `GPUParticles3D` 与指数雾效。
- **抛洒物渲染与碰撞**：按快照中的 `RoadHazard` 列表同步生成对应 3D 模型与 Jolt 碰撞体。

### Python API（`movara-py`）

- 暴露环境切换与异常注入命令（设置天气、局部暗冰/积水区域、按坐标或车道投放抛洒物），支撑极端天气与边缘场景的批量自动化测试。

## 分阶段实现路线

| 阶段 | 范围 | 主要负责域 | 验收目标 |
| :--- | :--- | :--- | :--- |
| **Phase 2A** | `EnvironmentState` 核心结构、快照透传与 Godot 天气/湿滑路面渲染联动 | Rust 核心 + Godot 客户端 | 切换晴/雾/雨/雪时，核心快照、3D 天气粒子、雾效与湿滑路面反光保持单一真源一致 |
| **Phase 2B** | 路面附着系数耦合 Jolt 主车与 NPC 跟车制动 + `SurfacePatch` 局部微区 | Rust 核心 + Godot 客户端 | 雨雪与暗冰区域内，Jolt 制动距离与弯道侧滑可复现，NPC 自动提前制动 |
| **Phase 2C** | `RoadHazard` 抛洒物实体、动态投放命令、NPC 避障与 Python 场景注入接口 | Rust 核心 + Godot 客户端 + Python 接口 | 支持运行时投放锥桶与抛洒物，NPC 能减速停等，Jolt 主车撞击触发物理反馈与碰撞事件 |
