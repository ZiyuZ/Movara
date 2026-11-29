# Godot 4 客户端设计

本目录定义 Movara 的 Godot 4 统一客户端架构、双视角切换、3D 驾驶与 3DGS 视觉管线，以及 2D 态势工作区的视觉参考规范。

## 文档导航

| 文档 | 内容 |
| --- | --- |
| [客户端架构与双视角](architecture.md) | 进程内直连与局域网桥接、2D/3D 双视角、Jolt 主车物理、3DGS 视觉层与端内本地标定 |
| [工作区与交互](workspace.md) | 2D 态势控制台的主画布、对象与图层、属性检查、运行状态及命令反馈（参考基线） |
| [视觉与组件](visual-design.md) | 视觉原则、排版规范与界面评价（参考基线） |
| [设计参数](tokens.md) | 明暗主题、字体、尺寸与间距参考参数（映射为 Godot `Theme`） |
| [组件与操作规则](components.md) | 控件状态、编辑提交与面板交互规则（参考基线） |
| [轨迹编辑交互](trajectory-editor.md) | 通过点拖拽、约束提示、候选预览与干预提交 |
| [工作区界面原型](prototype/README.md) | 早期 HTML/TSX 静态界面参考原型 |

核心状态与命令语义见[核心设计](../../../docs/zh/core/core.md)和[执行与记录](../../../docs/zh/core/execution.md)。

## 界面实现务实原则

- 客户端基于 **Godot 4.4+**（Forward+ / Vulkan + Jolt Physics）构建，通过 `crates/movara-gdext` 在单机模式下进程内直连 Rust 核心，在多终端模式下经局域网接入 `movara-server`。
- 本目录中的既有工作区规范、颜色参数与 HTML 原型作为**视觉与交互参考基线**。在 Godot 4 中优先使用原生窗口、原生布局容器（`SplitContainer`、`TabContainer`）与统一的深色 `Theme` 资源（圆角 `StyleBoxFlat`、统一灰阶、等宽数值字体）实现清晰的信息层级，不强求像素级复刻原型或自绘操作系统标题栏。
- 面向用户的界面默认文本采用英文，后续按需提供多语言资源。
