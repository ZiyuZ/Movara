# 道路、路口与通行规则

一条主路经过两个路口时，作者可以一次移动整条路，也可以分别修改两个路口。试跑时，车辆要经过进口、合法的转向路径和出口。导出地图时，每个普通路口需要明确哪些道路在此结束、哪些道路负责连接。三种操作共用同一份源道路，采用不同的分段方式。

## 道路与路口

v3 工程在 `ProjectLayout` 中保存作者参数。[公开编辑命令](README.md#工程模型与编译方向) `LayoutEdit` 通过事务提交，内部 `HistoryOp` 负责撤销和重做。编译器把 `AuthoredLane` 的宽度控制点和多段渐变转换为物理路段，核心 `LaneSpec.taper` 仅描述当前路段的单个渐变。

导入含 `movara.transition` 的车道后，切片按新路段起点换算局部里程。保留零宽端的切片裁剪渐变范围，两端都有宽度的切片保留宽度曲线并移除渐变标记。带渐变的导入车道暂不参与自动平交。延长道路时按衔接端的有效横断面生成新路段，零宽车道在窄端结束，新路段独立计算车道连接。

| 对象 | 制作时保存 | 编译时生成 |
| --- | --- | --- |
| 道路 | 参考线、纵断面、横坡、横断面变化和设施里程 | 在路口边界、渐变端点等位置切出的物理路段，以及回到源道路的里程映射 |
| 横断面 | 各带的用途、宽度和标线记录 | 对应里程的铺装范围、相邻带共享的边界、行车与步行索引 |
| 路口 | 交点身份、各次经过的进口和出口、路权、转向限制与手工连接 | 进口截面、连接道路、过街落点、停止位置、冲突关系和信号绑定 |
| 并道 | 宽端、窄端、贯通方式、边界换道许可 | 必须换道的车辆、可开始换道的区间和可达出口 |

普通平交口在物理路网中打断穿越道路，转向和直行都经过具体的连接道。删除路口后，连续的源道路仍可生成完整路段。明确执行拆分道路时才创建新的源道路身份。导入的连接道路保留原有结构，不凭平面投影重合推断新的连接。

自动路口按参与的源道路分组。工程给同组交点分配编号，普通几何编辑按新旧交点互为唯一最近位置的关系沿用编号。删除前一个交点不会让后一个交点继承它的信号。等距或多个候选争用时，事务拒绝改动。仅有一个旧交点和一个新交点时，算法将其视作移动。要明确表达删除后另建，可分两次提交。拆分和合并会改变参与道路，按实际接入位置迁移设置。

路口内收、连接、横道、停止线和箭头先按源数据推导。手工设置覆盖对应对象。修改横断面时，预检同时核对进口、出口、手工连接和禁转，检查最后一个可用出口。即使转向名称不变，也要比较实际到达的车道。确认后的候选操作先在副本上编译，正式提交与撤销以整批为单位。

## 横断面与共享边界

`BoundaryKey` 由源道路、车道段、相对参考线的侧别和功能位置组成。`BoundaryInterval` 同时列出源标线记录、有效里程及两侧物理带。左右相对于物理道路参考线递增方向。中心、车行道外缘、同组车道分界、其他带的外缘分别标识。机动车道组之间可隔着其他用途的带。边界的位置、油漆样式、能否跨越和车辆最终驶向分别查询。

例如右侧两条机动车道收成一条，车行道外缘从第二车道移到第一车道之外。外缘仍是同一组车行道的外缘。两车道间的分界在窄端终止。人行道与机动车道共用一条几何边，步行路径有独立的索引。中央分隔带和非机动车道可保留各自用途。当前的功能位置只在源车道段和带组对应关系明确时稳定。新增一整组分隔带或重排横断面时，跨修订的手工绑定还需要独立持久标识和迁移确认。

## 分合流与放行

先确定哪条路径实际连续，再决定车辆如何进入这条路径。车道数量相同也可能有分流、禁转或仅限特定车辆的通道。局部变宽可以完全不改变去向。

| 场景 | 拓扑处理 | 运行处理 |
| --- | --- | --- |
| 公交停靠区局部变宽 | 同一条带的宽度变化 | 保留原通行方向 |
| 两条车道收成一条 | 宽端两条路径直达窄端，或指定内侧、外侧贯通 | 直达路径检查冲突。结束车道在允许区间内提前并入 |
| 一条道路分成两条独立道路 | 分别记录每条目标道路和可达车道 | 按行程选路。无交叉且满足接口条件时可考虑直接路口 |
| 存在交叉的转向 | 普通路口和连接道 | 结合路权、信号、横道和冲突区放行 |

提前并入沿源车道行驶方向计算。允许跨越的标线区间、完成换道所需的纵向距离、目标车道余量共同决定可启动范围。静态查询只回答是否存在路径。试跑还要考虑可见后车、前车间距和制动。驾驶模型的距离参数与工程设计速度对应的渐变线长度分别配置。

### 中国城市道路的规则依据

- [道路交通安全法第四十五、四十七条](https://www.samr.gov.cn/zw/zfxxgk/fdzdgknr/bgt/art/2023/art_79dc72ea621f4a9b8adec327abf5d0e1.html)和[实施条例第四十四、五十一至五十三、五十七条](https://www.samr.gov.cn/zw/zfxxgk/fdzdgknr/bgt/art/2023/art_92d27a3736be4585af2357930349374c.html)区分普通变道、车道减少时排队或缓行、路口通行和转向示意。普通变道需避免妨碍相关车道正常行驶。拥堵缩道时各车道逐辆交替。车辆遇行人正在通过横道时应停车让行。仿真验收应分别记录相邻车制动、各入口通过顺序、停止位置和行人冲突。
- [GB 55011—2021《城市道路交通工程项目规范》发布公告](https://www.mohurd.gov.cn/gongkai/zc/wjk/art/2021/art_17339_761190.html)与[GB 5768.3—2025《道路交通标志和标线 第 3 部分》标准信息](https://openstd.samr.gov.cn/bzgk/std/newGbInfo?hcno=A9BE85F3DDD0EC531B98C84B3312E240&refer=outter)用于确定规范版本。工程审查需另行核对适用条文与当地要求。
- [武汉市 DB 4201/T 702—2024 附录 C.2.8.2](https://scjgj.wuhan.gov.cn/jggg/tzgg/202407/P020250107541705744201.pdf#page=79)针对车道数变化列出渐变线长度、边缘实线、过渡标线和预告标志。表 C.2.4 对设计速度不超过 40、60、80、至少 100 km/h 分别给出 25、60、85、100 米。设计速度达到 60 km/h 时终点标线延长 40 米，较低时延长 20 米。预告标志位置还要检查停车视距。渐变长度初筛（`review/tapers` 接口）只使用这份地方标准指定的速度档位。
- [湖北省施工图审查资料的交叉口进口展宽示例](https://zjt.hubei.gov.cn/zfxxgk/zc/qtzdgkwj/202504/P020250616635431532630.pdf#page=104)将进口展宽段和渐变段分开计算。渐变段按设计速度的 70% 行驶 3 秒估算，再按道路等级核对最小长度。60 km/h 的示例得到 35 米。该数值用于进口展宽，适用场景与前述车道数变化标线不同。

### 通行权限预览

`SceneBuild::preview_lane_access` 接收同一工程修订、每条源车道各一份通行规则和待检查的交通参与者类别。规则里的里程相对车道段起点。区间从起点开始生效，终点恢复原先在那里生效的规则。工作台将道路里程与段内里程相互转换。

预览在工程副本上计算修改后的路网。返回值包含所选源车道对应的有向车道段，以及直接涉及这些车道段的转向。检查一条转向时，进口、连接路径与出口都要允许该类别全程通过。物理拓扑、信号当前灯色和车辆实际选路各自独立。该统计只描述上述路径的通行权限，远端目的地的可达性需要另行查询路线。

预览中的路径索引只对本次修订有效。请求引用旧修订、重复车道或未知类别时返回错误。重复查看现有规则可以得到相同的前后状态，提交按钮只在规则有变化时可用。

## OpenDRIVE 交换约定

[ASAM OpenDRIVE](https://www.asam.net/standards/detail/opendrive/) 定义静态道路网络，文件扩展名为 `.xodr`。道路层以 [1.9 版规范](https://publications.pages.asam.net/standards/ASAM_OpenDRIVE/ASAM_OpenDRIVE_Specification/v1.9.0/specification/index.html)为交换目标。工程另存控制点、自动生成关系、手工覆盖和撤销历史。实验事件、参与者行为、动态放行状态和记录归实验与运行层。

- [车道层](https://publications.pages.asam.net/standards/ASAM_OpenDRIVE/ASAM_OpenDRIVE_Specification/v1.9.0/specification/11_lanes/11_02_lane_layers.html)分为永久层和可选的临时层。每层独立记录车道段、偏移和连接目标。核对施工范围时，取两层车道段、偏移和宽度曲线的所有分段点，在每个区间内检查左右外缘之差的端点和极值。
- [车道段](https://publications.pages.asam.net/standards/ASAM_OpenDRIVE/ASAM_OpenDRIVE_Specification/v1.9.0/specification/11_lanes/11_04_lane_sections.html)描述沿参考线变化的横断面。[车道几何](https://publications.pages.asam.net/standards/ASAM_OpenDRIVE/ASAM_OpenDRIVE_Specification/v1.9.0/specification/11_lanes/11_07_lane_geometry.html)可用相对宽度或绝对横向边界描述。同侧全部使用边界时，在相邻边界的全部分段点上平移三次多项式并相减。右侧反向取差。校验端点和内部极值，导出统一使用宽度。
- [车道连接](https://publications.pages.asam.net/standards/ASAM_OpenDRIVE/ASAM_OpenDRIVE_Specification/v1.9.0/specification/11_lanes/11_06_lane_link.html)的前驱和后继按参考线方向定义。一个端点可以连接多个车道，按目标层分别保存。只有唯一且无临时分支的永久接缝才参与共享宽度编辑。物理连接处两端都要有非零宽度。渐变尖端不能直接填写车道连接。可行驶曲线与物理带的宽度应分别处理。
- [普通路口](https://publications.pages.asam.net/standards/ASAM_OpenDRIVE/ASAM_OpenDRIVE_Specification/v1.9.0/specification/12_junctions/12_02_common_junctions.html)使用连接道路表达转向。[直接路口](https://publications.pages.asam.net/standards/ASAM_OpenDRIVE/ASAM_OpenDRIVE_Specification/v1.9.0/specification/12_junctions/12_06_direct_junctions.html)适用于满足规范条件的无交叉分合流。直接路口的入口通过 `linkedRoad`、接触端和车道对指向出口，保留重叠长度 `overlapZone`。禁转作用于入口和出口之间的边。路段内部一般宽度变化保留在横断面中。
- [对象轮廓](https://publications.pages.asam.net/standards/ASAM_OpenDRIVE/ASAM_OpenDRIVE_Specification/v1.9.0/specification/13_objects/13_02_object_outline.html)可记录道路坐标角点、局部角点和局部曲线。圆柱体用半径表示。信号和对象可分别标记为临时或失效。模型保留失效记录，编译时排除失效设施及其信号引用。

导出以当前修订的物理路网为准，可通过工作台或 `GET /api/projects/{id}/export/xodr` 生成静态 OpenDRIVE 1.9 路网。

### 车道属性与坐标

[车道属性](https://publications.pages.asam.net/standards/ASAM_OpenDRIVE/ASAM_OpenDRIVE_Specification/v1.9.0/specification/11_lanes/11_08_lane_properties.html)按车道段起点的相对里程保存。每处通行限制给出完整名单及允许或禁止规则。旧式逐项记录在同一里程合并，允许和禁止混用时报错。`deny` 配合 `none` 恢复开放。材质保留表面名称、摩擦系数和粗糙度。附加文字规则保留原值。

Movara 用车道内外缘的高度点表示路缘坡道，沿程线性插值。相邻车道分别相对道路表面抬高。切段时在斜坡上补入切点高度，把仍有效的限制和材质移到新段起点。在临时层只改一侧时，另一侧继续使用永久层对应区间的参数。

[地图坐标参考](https://publications.pages.asam.net/standards/ASAM_OpenDRIVE/ASAM_OpenDRIVE_Specification/v1.9.0/specification/08_coordinate_systems/08_05_geo_referencing.html)保存在 `ProjectLayout.context`，编译时写入 `RoadLayout.context`。路网编译使用工程局部坐标。对齐外部资源时用 `MapOffset.world` 先绕竖轴旋转再平移，逆变换用 `MapOffset.local`。投影定义随文件交换，经纬度投影转换由调用者处理。

### 路口与设备引用

[虚拟路口](https://publications.pages.asam.net/standards/ASAM_OpenDRIVE/ASAM_OpenDRIVE_Specification/v1.9.0/specification/12_junctions/12_07_virtual_junctions.html)可以记录主路上的一段范围。[步行跨接](https://publications.pages.asam.net/standards/ASAM_OpenDRIVE/ASAM_OpenDRIVE_Specification/v1.9.0/specification/12_junctions/12_05_cross_paths.html)连接两处指定的步行落点。主路保持连续。指定过街道路时，编译器沿其步行带生成路径，跟随车道段接续与编号变化。两个方向共用路径几何，反向通行时倒序采样。只有同一条步行带上有唯一的同层投影时才修正偏离的落点，并记录原里程、新里程和偏差。插入支路后，路口范围及两端落点随所属路段更新。切口侵入过街范围时拒绝修改。包含机动车连接的虚拟路口仍需单独建模。

道路上的信号实体、其他道路的信号引用、[信号依赖](https://publications.pages.asam.net/standards/ASAM_OpenDRIVE/ASAM_OpenDRIVE_Specification/v1.9.0/specification/14_signals/14_03_signal_dependency.html)和[控制器](https://publications.pages.asam.net/standards/ASAM_OpenDRIVE/ASAM_OpenDRIVE_Specification/v1.9.0/specification/14_signals/14_06_controllers.html)按身份关联。路口的控制器绑定与优先关系随工程保存。缺少控制器定义时报告绑定位置。控制器指向不存在的信号时校验失败。实验相位与实时灯色由运行会话管理。

导入修正写入 `import_warnings`，保留原始 XML。例如信号灯指定的停止线 ID 已失效时，需有同路、同向、相距一米以内且明确反向依赖此灯的唯一静态信号。该信号还需有明确停止线身份，或与同图中已双向核对的停止线具有相同的目录编码。无法唯一确定时保留错误供定位。

[信号安装位置](https://publications.pages.asam.net/standards/ASAM_OpenDRIVE/ASAM_OpenDRIVE_Specification/v1.9.0/specification/14_signals/14_09_signal_positioning.html)与管制位置分别保存。管制位置确定适用车道和道路里程。实体可以跟随管制位置、安装在另一条道路上或使用惯性坐标。道路切段时分别迁移两处锚点，独立引用保持各自的位置。实体锚点落入拟删除的范围时，整次修改失败。

停车、让行、最高限速和解除限速优先使用[标志语义](https://publications.pages.asam.net/standards/ASAM_OpenDRIVE/ASAM_OpenDRIVE_Specification/v1.9.0/specification/14_signals/14_08_signal_semantics.html)。缺少显式语义时按已识别的地区目录解释。限速值仅见于主规则时，编辑只更新该值。目录与主规则都有限速时，需先核对单位和值再同步更新。停车和让行类型的切换要求已知目录编号。编辑保留附加条件、单位与顺序。

运行会话按汽车和自行车分别计算规则。限制对象由 `supplementaryProhibits` 指定，豁免对象由 `supplementaryAllows` 指定。雨、雪、雾满足其中一项即可，主体、天气和时段需同时符合。限速沿同一道路上具有唯一前驱的同向接续车道传播。道路边界或汇流处结束继承，解除限速标志恢复路网限速。多个主规则或暂时无法判断的附加条件保留用于交换，避免将有条件的主规则错误地施加给全部参与者。时段配置见[交通方案与标志日历](../workbench.md)。

静态板上的各个标志拥有独立编号和局部坐标。可变信息板记录显示区域、尺寸和索引。板面内容与切换时间由实验控制方案确定。导入板面不会增加路口灯组或给每个子标志各生成一个实体。

### 路面与设施

导入道路接入支路时，按路口实际占用的里程检查高程、横坡、横向形状和车道偏移。两路在同一高度的平台可以平交。路口以外的坡道和异形路面保留原有形状，切段后按新里程重算多项式和插值断面。连接道采用统一高度，路口范围内的活动坡面需先调整为平台。

横道有轮廓时，按对象局部坐标或道路坐标构造边界，保留曲线、内孔及实际落点。行人沿可容纳身体的通道绕开内孔，无法通过的狭口保持断开。无轮廓时才按对象尺寸生成矩形。内孔只说明此处不可通行，独立等待区及分段放行需要另外的步行落点与控制关系。

横向形状按道路里程分段，在同一横向位置插值。分带路面按各带的起点、宽度与坡度求高程。车道、标线和附属设施共用路面采样。仅有一条从起点开始的全零形状记录时，横向附加高度为零。存在真实坡面时检查整个路宽，包括两处控制断面之间的局部扩宽。

重复对象、局部轮廓与道路轮廓、停车位、骨架和边框属于源对象。跨路对象引用仅扩展适用范围。桥隧使用沿路区间和可选的适用车道，隧道还可记录照明和日光参数。道路分段时，完整保留的区间跟随新路段重新计算里程。切口穿过连续设施时拒绝修改，避免截断或生成重复实体。道岔伙伴引用道岔编号，站台区间引用道路编号，两种关系分别校验。

外部 OpenCRG 文件按引用保存，包含定位、比例和用途。导入器不会根据地图提供的路径自行读取文件。未加载外部网格时，路面采样使用工程内的解析几何。使用这类地图研究附着或路面起伏前，需核对资源及其坐标。

已识别的厂商标识随工程保存。旧版中心车道的附加数据移至对应的 `center` 组。厂商记录中的前驱、后继属于来源信息，通行关系以当前车道和路口连接为准。未知扩展保存在来源 XML 中，交换前查看导入与导出报告。
