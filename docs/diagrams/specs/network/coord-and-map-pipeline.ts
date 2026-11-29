import { card, col, edge, flowDiagram, group, row, spacer } from '../../lib/index.ts';

const fileCard = { height: 76, titleSize: 15 };
const godotCard = { height: 74, titleSize: 15 };

export default flowDiagram({
    out: { zh: 'docs/zh/figures/network/coord-and-map-pipeline.svg' },
    width: 1200,
    title: { zh: '坐标系转换与 RoadRunner 地图包加载管线' },
    layout: col({ gap: 0 }, [
        row({ gap: 46, align: 'stretch' }, [
        group('src_pkg', {
            width: 266,
            title: '外部地图包',
            child: col({ gap: 16 }, [
                card('f_xodr', {
                    ...fileCard,
                    tone: 'primaryStrong',
                    title: '路网文件 (.xodr)',
                    lines: ['道路几何 · 车道 · 路口 · 信号'],
                }),
                card('f_geo', {
                    ...fileCard,
                    tone: 'primary',
                    title: '语义清单 (.geojson)',
                    lines: ['人行道 · 斑马线 · 等待区'],
                }),
                card('f_vis', {
                    ...fileCard,
                    tone: 'accent',
                    title: '视觉场景 (.glb / .ply)',
                    lines: ['glTF 网格或 3DGS 点云'],
                }),
            ]),
        }),
        col({ gap: 28, width: 386 }, [
            group('core_world', {
                tone: 'container',
                title: 'movara-core · 右手 Z-up',
                subtitle: '+X 东 · +Y 北 · +Z 上',
                child: col({ gap: 12 }, [
                    card('c_parse', {
                        height: 46,
                        tone: 'primary',
                        titleSize: 13.5,
                        title: 'OpenDRIVE 解析与原点归一化',
                    }),
                    card('c_out', {
                        height: 46,
                        tone: 'muted',
                        titleSize: 13.5,
                        title: '车道拓扑 · 空间查询 · 实体位姿',
                    }),
                ]),
            }),
            card('coord_tx', {
                height: 108,
                tone: 'accent',
                stroke: '#93661f',
                title: 'CoordTransform (movara-gdext)',
                titleSize: 15,
                lines: [
                    { text: 'Core (x, y, z)  <->  Godot (x, z, -y)', color: '#243747', size: 13.5, mono: true },
                    { text: '位置 · 线速度 · 角速度 · 四元数', size: 12.5 },
                ],
            }),
        ]),
        group('godot_world', {
            width: 384,
            tone: 'container',
            title: 'Godot 4 客户端 · 右手 Y-up',
            subtitle: '+X 右 · +Y 上 · -Z 前',
            child: col({ gap: 16 }, [
                card('g_2d', {
                    ...godotCard,
                    tone: 'primary',
                    title: '2D 态势画布',
                    lines: ['车道中心线 · 信号状态 · 车人轮廓'],
                }),
                card('g_proxy', {
                    ...godotCard,
                    tone: 'muted',
                    title: '静态视觉与碰撞代理',
                    lines: ['路面碰撞体 · 护栏 · Shadow Catcher'],
                }),
                card('g_dyn', {
                    ...godotCard,
                    tone: 'muted',
                    title: '动态 3D 车人与信号灯',
                    lines: ['主车 · NPC · 骨骼行人'],
                }),
            ]),
        }),
        ]),
        spacer(0, 74),
    ]),
    edges: [
        edge('f_xodr.right', 'core_world.left', { horizontal: true }),
        edge('f_geo.right', 'core_world.left:72%', { routing: 'ortho', viaX: 326 }),
        edge('core_world.bottom', 'coord_tx.top', { vertical: true, tone: 'accent' }),
        edge('core_world.right:50%', 'godot_world.left', {
            horizontal: true,
            dashed: true,
            label: '2D 投影',
            labelOffset: { dy: -8 },
        }),
        edge('coord_tx.right', 'godot_world.left', { horizontal: true }),
        edge('f_vis.right', 'godot_world.bottom:50%', {
            routing: 'ortho',
            outOffset: 42,
            viaY: 476,
            tone: 'accent',
            dashed: true,
            label: 'GLTFDocument / 3DGS 运行期加载',
            labelOffset: { dx: -20, dy: -8 },
        }),
    ],
});
