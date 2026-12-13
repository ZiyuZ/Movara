# 三维场景与模型资产制作与导入指南

## 独立地图导入工具

在仓库根目录运行下列命令。第一条从同名目录读取 `ScenarioBasic.xodr` 和可选的 `ScenarioBasic.glb` 或 `ScenarioBasic.gltf`，第二条仅从输出目录验证包。工具使用 Godot 无界面模式和 Rust 扩展，保留原始文件。

```powershell
just import-map .local/maps/ScenarioBasic --out .cache/export/ScenarioBasic
just import-map .cache/export/ScenarioBasic --verify
just run-server --scene .cache/export/ScenarioBasic/scene.movara
```

[道路工程](road_editor.md)可直接作为输入。例如运行 `just import-map .local/avenue.movara.json --out .local/maps/Avenue`，再运行 `just import-map .local/maps/Avenue --verify`。源工程和输出目录分别保存。要在客户端编辑，请从[场景库](workspace.md#首次启动与导入)导入源工程。

也可指定路网文件和单独命名的外观文件，例如 `just import-map data/A.xodr --visual data/City.glb --out .cache/export/City`。相对路径以仓库根目录为基准。每张地图使用独立输出目录。省略 `--out` 时，工具按输入路径选择本地缓存目录并打印清单位置。

| 选项 | 作用 |
| --- | --- |
| `--network-only` | 只编译路网。缺少三维源文件时也可生成纯路网包。 |
| `--no-batch` | 保留独立灌木节点，便于与默认分块实例化结果对照。 |
| `--verify` | 使用场景包目录校验版本、摘要和资源加载。无需原始地图。 |

### 纯语义地图

「导入已有地图」中的 `Town10HD_Opt` 来自 [CARLA 1.0](https://github.com/carla-simulator/carla/tree/3ea166118d2c3c094b13b15c5b7a66a9a279998d)，来源与 CC BY 署名见仓库内的 `assets/maps/Town10HD_Opt/NOTICE.md`。仓库包含 OpenDRIVE 路网。运行场景无需启动 CARLA。

```sh
just import-map assets/maps/Town10HD_Opt --out .cache/export/Town10
just import-map .cache/export/Town10 --verify
```

没有同名 GLB 或 glTF 时，导入器按道路横断面生成路面、人行道、分隔带及静态碰撞网格。标线、路口补面和过街条纹使用与电子地图相同的几何规则。停车牌、让行牌、限速牌和机动车信号灯按源数据生成简化模型。可通过[外观配置](procedural_scene.md#外观配置)指定建筑轮廓与树木。电子地图模式跳过三维生成，切换到实景总览时再生成并缓存。程序化三维缓存键包含路网摘要、规范化外观配置、生成版本和引擎版本。

内置环路东北侧的停车点用于观察规则巡航。车辆在停止线前停稳至少 1 秒后恢复行驶。手动驾驶时由驾驶员控制制动。

### 日常加载与版本升级

日常使用从场景库选择已导入的修订。首次导入前，将同名的 `.xodr` 与可选的 `.glb` 或 `.gltf` 放在独立的地图目录中。开发时客户端在 `.cache/maps/` 自动生成派生文件。路网修订变化时重编译路网，首次需要三维时按外观版本校验或重建。希望提前完成转换时可运行 `just import-map <地图目录>`，省略 `--out` 以使用默认缓存。

独立场景包适合离线分发或固定实验输入。有 `scene.movara` 的目录优先按成品包读取。旧包缺少新版要求的字段时，用原始地图重新构建到独立输出目录。库内原始输入可重建缓存，升级无需创建编辑副本。程序化场景生成版本 11 加入建筑和树干碰撞。只持有旧成品包时，需要用源数据重新制作包。

### 场景包 v1

`scene.movara` 是 UTF-8 JSON 清单。格式标识为 `movara.scene`，版本为 `1`。清单不保存机器上的源文件路径。文件名由内容的 SHA-256 十六进制摘要构成。

| 清单字段 | 产物 | 使用方 |
| --- | --- | --- |
| `network` | `<摘要>.json`，包含米制 Z 向上的有向车道、路面边界、分段标线、拓扑、信号、行人区域与冲突图 | Rust 服务端、Python 和 Godot |
| `visual`（可选） | `<摘要>.scn`，含 Godot 场景、材质、碰撞、设施锚点和植被批次 | Godot 三维视图 |

分发时复制清单及其引用的文件。服务端、Python 和电子地图可省略三维文件。Godot 三维加载要求匹配的引擎版本与视觉格式版本。摘要用于检测文件损坏，无法证明发布者身份。只加载可信来源的 Godot 场景包。

开发时可把包放入 `.local/maps/<目录名>/`、`assets/maps/<目录名>/` 或 `user://maps/<目录名>/`。客户端优先识别目录中的清单。原始地图在首次打开时使用相同的导入流程，电子地图跳过三维转换。开发态缓存位于 `.cache/maps/`，导出客户端写入 `user://cache/maps/`。

路网和三维资源分别检查输入内容。路网缓存按源内容和 `network_revision` 识别编译结果。修订 2 保留每条连接车道的 `junction_id`，供[无灯路口判定](../core/traffic_comparison.md#跨地图处理)使用。修订 3 记录每段人行道的最小采样宽度，供[行人双向通行](../core/pedestrians.md)使用。修订 5 保留[车道横断面、路口归属和分段标线](../core/network.md#纯-rust-opendrive-导入)。修订 9 保留跨路标志引用、安装高度和路面图案的车道归属。修订 10 把路面符号类型与信号记录的停止线标记写入路网。三维缓存版本 2 保存表面和信号绑定。有源文件时可重新生成缓存。仅有旧版成品包时，请从原始地图重新导入。远程运行时应同时更新服务端场景包。

三维缓存还检查 glTF 外部缓冲区与贴图、引擎版本、视觉转换版本和分批选项。仅路网编译规则改变时，导入器复用校验通过的三维文件，同时将新路网摘要写回清单。复用同一输出目录时，旧摘要文件可能保留，分发时以当前清单为准。更换路网编码或编译规则时同步更新 Rust 与 Godot 的场景版本，修改三维转换时更新 `VISUAL_VERSION`。

### 植被与设施处理

导入器校正地图朝向，生成道路碰撞体并记录交通灯、路灯与表面节点。对于无动画场景中可独立处理的静态灌木，按共享网格、图层和 32 米网格分组。组内至少两个实例时使用 MultiMesh，记录 `vegetation` 标记、来源路径及变换。材质覆盖、蒙皮、混合形状和其他不满足条件的节点保留原状。分批沿用原网格，程序化树种生成和替换见[植被设计](vegetation.md)。

如需逐实例对照本地源地图和保存后的场景，运行 `godot --headless --path client -s tools/verify_scene_visual.gd -- ScenarioBasic TunnelAndBridge USCityBlockBidirectional`。该检查覆盖变换、贴图、碰撞、设施和挂载。可见画面和帧耗时需要在实际图形后端分别验证。

## 贴图与材质处理

### 1. 贴图限幅、Mipmap 生成与硬件压缩

运行时直接解析的 `.glb` 贴图默认以未压缩的原始像素格式载入显存，且不包含 Mipmap。高分辨率贴图一方面会迅速耗尽显卡显存并触发系统内存换页，另一方面在中远距采样时会导致墙面与法线贴图出现高频闪烁和走样。

客户端在导入阶段自动执行三步处理：

- **分辨率限幅**：地图场景与主车座舱贴图上限为 `1024 px`，背景车辆、两轮车与行人贴图上限为 `512 px`。
- **自动生成 Mipmap**：为所有反照率、法线与粗糙度贴图生成完整 Mipmap 链，消除中远距建筑与路面的纹理闪烁。
- **硬件纹理压缩（S3TC）**：将贴图压缩为 GPU 原生解码格式，显存占用降低 4 至 6 倍。处理后的车辆与座舱原型自动写入本地 `.cache/` 缓存，仅在首次加载新模型或缓存版本升级时执行一次预处理，后续启动直接复用缓存。

### 2. 非金属材质修正与透明通道标准化

按照 glTF 2.0 规范，材质若省略 `metallicFactor` 字段，解析器默认按 `1.0`（纯金属）处理。部分建模与道路软件导出的砖墙、混凝土、石材、木饰面与路面材质会省略该字段，导致非金属表面在 PBR 渲染下漫反射归零，在建筑墙面呈现大面积黑色噪点。

导入器在转换地图时执行材质规范化：

- 识别非金属建筑、路面与环境材质，将异常缺省的 `metallic` 归零，恢复正常漫反射与粗糙度表现。
- 将容易产生颗粒噪点的抖动透明模式（`ALPHA_HASH`）统一转换为边界清晰的 `ALPHA_SCISSOR`。

### 3. 高模阴影代理与远距裁剪

精细车辆模型（如主车座舱或高模背景车）单车常包含数十万至数百万三角形。若直接用高模网格参与太阳多级联阴影投射，每帧渲染面数会成倍放大。

客户端采用视觉外观与阴影投射分离的策略：

- 高模车辆与行人完整保留精细视觉网格，同时关闭本体高模的阴影投射，改由挂载在车身底部的轻量不可见阴影代理盒（`SHADOWS_ONLY`）投射地面阴影。
- 背景车的车内细节装饰网格自动配置近距可见范围裁剪（约 `14 m`），避免远距浪费像素着色与绘制调用。
- 路面、地形与小型路边杂物自动关闭冗余阴影投射。

## 场景地图包制作与导出建议

外部地图包通常包含 OpenDRIVE 路网（`.xodr`）与三维场景网格（`.glb`），制作与导出时建议遵循以下约定：

### 地图资产字段

模型和材质可使用任意显示名。地图导入器读取 glTF 的 `extras`，在 [SceneAsset](../../../client/scripts/scene_asset.gd) 中保存角色、表面属性与信号数据。程序化道路直接从路网横断面和设施记录设置这些字段。场景包把表面、灯头和路灯锚点编译为绑定表，节点路径只用于在该包中定位对象。

| 所属对象 | 字段 | 用法 |
| --- | --- | --- |
| 节点或网格 | `movara_role` | 例如 `road`、`sidewalk`、`curb`、`gutter`、`ground`、`marking`、`signal_post`、`signal`、`streetlight`、`vegetation`、`building`、`model` |
| 表面 | `movara_cover` | 布尔值，指定是否接受积雪和沙尘覆盖。路面默认开启 |
| 灯片 | `movara_signal` | 灯色、相位组、明暗状态和配对编号 |
| 材质 | `movara_material` | `glass`、`metal`、`dielectric` 选择对应的规范化规则。`unknown` 保留原参数 |

同一灯头下的亮、暗网格共用灯色和 `pair_id`。同色多灯时分别分配编号。缺少相位组的外部灯头按法线和几何方向确定轴向。重复灯片和无效字段在转换时报告。以下是一个亮灯节点的 `extras`。

```json
{
  "movara_role": "signal",
  "movara_signal": {
    "color": "Green",
    "group": "NorthSouth",
    "powered": true,
    "pair_id": "2"
  }
}
```

只有生成器标明为 RoadRunner 的旧地图在缺少显式字段时使用[外部模型适配器](../../../client/scripts/scene_model_adapter.gd)识别导出标签。材质推断仅用于缺少金属度系数与金属粗糙度贴图的已知材质族。其他来源需提供字段才能自动参与道路碰撞或灯光绑定。普通静态模型可直接从[道路编辑器](road_editor.md#导入可编辑副本)导入。

建议按街区、建筑单体或区块拆分大型网格，便于视锥裁剪和距离裁剪。材质建议采用标准 PBR 和 1K 或 2K 贴图。

## 车辆与行人模型导出建议

车辆原型导入时解析配置中的外部选择器，记录方向盘、仪表指针、后视镜外壳、近景部件及每个材质槽的玻璃、车漆、镜面和灯光绑定。实例沿用这些字段。修改车辆配置将使原型缓存失效。

1. **坐标系与朝向**：
   - 统一导出为 glTF 2.0 二进制格式（`.glb`），模型底部贴近地面原点。
   - 客户端在加载边界统一完成坐标系归一化与车灯/尺寸配置映射，无需为不同来源资产单独编写业务脚本。
2. **引擎导出时的 GPU 材质烘焙**：
   - 若从 Unreal Engine 5（如 CARLA UE5 资产库）通过命令行脚本批量导出 `.glb`，必须启用正常 GPU 渲染管线烘焙材质输入，禁止传入 `-NullRHI` 参数。禁用 GPU RHI 会导致材质烘焙跳过并产出无贴图白模。
3. **骨骼动画资产**：
   - CARLA 行人使用独立的待机、行走和奔跑剪辑。骑行者共用导入后的行人骨架，客户端按车座、手柄和脚踏位置求解四肢姿态。

## 人形资产导入与验证

在仓库根目录执行 `just import-humanoids`。`just run-client` 和 `just verify-godot` 会在启动前自动执行这一步。直接从 Godot 启动时，首次使用或更换素材后需先执行导入命令。客户端从 `.cache/humanoids/` 加载已转换的场景，源文件保持原样。

导入器优先读取 `.local/assets/manifest.json`，其次读取 `assets/manifest.json`。CARLA 行人条目使用 `source: "CARLA UE5"` 和 `category: "pedestrian"`。`model` 为相对清单目录的 GLB 路径。`motion_set` 取 `gen2`、`gen2_child`、`gen3` 或 `gen3_child`。各组剪辑文件名见 [humanoid_clips.gd](../../../client/tools/humanoid_clips.gd)，目录为清单旁的 `carla/animations/`。缺少动作文件或骨架不符合要求时导入失败。模型、动作、转换脚本的修改时间或大小变化，以及引擎版本变化，都会触发重新转换。

转换器按 `SkeletonProfileHumanoid` 统一骨名和参考姿态的旋转轴，保留角色的关节位置、骨长和辅助骨。转换时同步更新蒙皮逆绑定矩阵、动画轨道路径与局部旋转。髋部只保留相对平均高度的起伏，水平位移由仿真控制。客户端直接混合 `idle`、`walk` 和 `run` 三个动作。

没有可用的 CARLA 行人源模型时，导入器处理 AWSIM 的 `human_casual` 和 `human_elegant`，由客户端生成程序化步态。执行 `just import-humanoids --include-fbx` 可同时处理两类素材。旧版 `humanCasual.fbx` 引用的独立贴图缺失时，Godot 会报告对应文件的读取错误。客户端使用模型旁 `textures/` 内的 BaseMap 和 Normal 图集。

执行 `just verify-humanoids` 重新加载本地已转换的场景，检查蒙皮绑定、CARLA 参考姿态和轨道目标，播放三种步态，并验证可用自行车上的骑行者脚部跟随踏板移动。此检查至少需要一个本地行人模型。

## 客户端画质与阴影档位

客户端在顶部偏好设置菜单及命令面板（`preferences.graphics`）中提供实时生效的图形设置，配置自动保存在本机 `client.json` 中，不进入核心状态与科研数据：

| 配置项 | 可选档位 | 说明 |
| :--- | :--- | :--- |
| **画质预设（Graphics Quality）** | `Low` / `Medium`（默认）/ `High` / `Ultra` | 联动控制抗锯齿（FXAA 与 0×/2×/4× MSAA）、辉光效果、环境装饰裁剪距离与默认阴影质量 |
| **阴影质量（Shadow Quality）** | `Off` / `Low` / `Medium`（默认）/ `High` | 可在选定画质后独立微调，实时控制太阳阴影开关、2 级或 4 级联分段、阴影覆盖距离（`85–220 m`）与阴影图集分辨率（`1024–4096`） |

所有画质档位均保持 S3TC 贴图压缩与 Mipmap 链开启，确保高画质下仍维持合理的显存占用与画面纯净度。
