# Godot 4 客户端设计

本目录定义 Movara 的 Godot 4 统一客户端架构、双视角切换、3D 驾驶与 3DGS 视觉管线，以及 2D 态势工作区的视觉参考规范。

## 文档导航

| 文档 | 内容 |
| --- | --- |
| [客户端架构与双视角](architecture.md) | 进程内直连与局域网桥接、连续地图与驾驶视角、纯 2D 轻量模式、Jolt 主车物理与 3DGS 视觉层 |
| [视口组件布局编辑](hud_layout_editor.md) | 交互式布局编辑模式、双槽自动停靠、恒焦后视镜缩放与上下文属性浮层 |
| [工作区与交互](workspace.md) | 场景库、导入与导出、编辑与运行模式、二维图层及属性检查 |
| [内置道路编辑器设计](road_editor.md) | 同窗口画路、布置路口、桥梁和街景、试跑与返回 |
| [场景制作与编译](../scene/README.md) | 工程、公共操作、编译器与仿真输入的边界 |
| [命令行场景编辑](../scene/cli.md) | 通过 Rust 命令和 JSON 批量创建、预览、校验与修改工程 |
| [场景导入工具](asset_pipeline.md) | 纯语义地图、外部模型、场景包和缓存 |
| [程序化三维场景设计](procedural_scene.md) | 路面材质、建筑与绿地区域生成、确定性验收 |
| [植被生成与替换](vegetation.md) | 整株识别、参数化原型与实例复用 |
| [视觉与组件](visual-design.md) | 视觉原则、排版规范与界面评价（参考基线） |
| [设计参数](tokens.md) | 明暗主题、字体、尺寸与间距参考参数（映射为 Godot `Theme`） |
| [组件与操作规则](components.md) | 控件状态、编辑提交与面板交互规则（参考基线） |
| [轨迹编辑交互](trajectory-editor.md) | 通过点拖拽、约束提示、候选预览与干预提交 |
| [工作区界面原型](prototype/README.md) | 早期 HTML/TSX 静态界面参考原型 |

核心状态与命令语义见[核心设计](../core/core.md)、[执行与记录](../core/execution.md)和[信号控制](../core/signal_control.md)。

## 界面实现务实原则

- 客户端基于 **Godot 4.7+**（Forward+ / Vulkan + Jolt Physics）构建，通过 `crates/movara-gdext` 在单机模式下进程内直连 Rust 核心，在多终端模式下经局域网接入 `movara-server`。
- 客户端提供统一 `UiTheme` 亮色默认与暗色切换主题、中英双语实时切换、可固定拖拽的统一浮动面板组件（`UiFloatingPanel`）、连续 2D↔3D 现代地图视口、三档语义缩放与实体拾取卡片，以及可在偏好设置中按需启用的纯 2D 轻量模式（跳过 3D 模型加载，专注交通流观察）。
- 面向用户的界面默认文本采用英文，内置中文切换并持久化到 `.local/config/client.json`。
