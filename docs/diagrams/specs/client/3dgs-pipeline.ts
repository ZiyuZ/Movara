import { card, col, edge, flowDiagram, group, row } from '../../lib/index.ts';

const sourceCard = { width: 350, height: 112, align: 'left' as const, titleSize: 16 };
const synthStep = { height: 86, titleSize: 15 };

export default flowDiagram({
    out: { zh: 'docs/zh/figures/client/3dgs-pipeline.svg' },
    width: 1200,
    title: { zh: '3DGS 深度遮挡与代理路面渲染管线' },
    layout: row({ gap: 46, align: 'stretch' }, [
        col({ gap: 22, width: 350 }, [
            card('src_fg', {
                ...sourceCard,
                tone: 'default',
                stroke: '#177c79',
                titleColor: '#177c79',
                title: '层 1 · 动态前景（3D 网格）',
                lines: [
                    '主车 · NPC 车辆 · 骨骼行人 · 红绿灯',
                    { text: '输出：颜色缓冲 + 深度缓冲 (Z-Buffer)', color: '#243747', size: 12.5 },
                ],
            }),
            card('src_gs', {
                ...sourceCard,
                tone: 'accent',
                title: '层 2 · 静态视觉（3DGS 点云）',
                lines: [
                    '.ply / .spz / .sog 点云资产',
                    { text: '输出：CompositorEffect 排序街景', color: '#243747', size: 12.5 },
                ],
            }),
            card('src_proxy', {
                ...sourceCard,
                tone: 'primary',
                title: '层 3 · 不可见代理网格',
                lines: [
                    'RoadRunner 路面或深度图重建',
                    { text: '承担：Jolt 碰撞体与 Shadow Catcher', color: '#243747', size: 12.5 },
                ],
            }),
        ]),
        group('vulkan', {
            width: 376,
            tone: 'container',
            title: 'Godot 4 Forward+ (Vulkan) 合成',
            child: col({ gap: 22 }, [
                card('step_depth', {
                    ...synthStep,
                    tone: 'primary',
                    title: '1. 深度感知遮挡',
                    lines: ['高斯点深度与前景 Z-Buffer 对比合成'],
                }),
                card('step_shadow', {
                    ...synthStep,
                    tone: 'accent',
                    title: '2. Shadow Catcher 阴影',
                    lines: ['代理路面接收动态阴影并叠加至 3DGS'],
                }),
                card('step_light', {
                    ...synthStep,
                    tone: 'muted',
                    title: '3. 环境探针光照',
                    lines: ['采样 3DGS 的 SH 环境光与反射探针'],
                }),
            ]),
        }),
        group('output', {
            width: 310,
            title: '视口输出',
            child: col({ gap: 24 }, [
                card('out_main', {
                    height: 124,
                    tone: 'primaryStrong',
                    title: '主驾驶视窗',
                    lines: ['全分辨率 3DGS', '动态深度遮挡与实时阴影'],
                }),
                card('out_mirror', {
                    height: 124,
                    tone: 'muted',
                    title: '三路后视镜 SubViewport',
                    lines: ['降分辨率 (512×256) + 隔帧刷新', '支持降 LOD 或代理网格'],
                }),
            ]),
        }),
    ]),
    edges: [
        edge('src_fg.right', 'vulkan.left', { horizontal: true }),
        edge('src_gs.right', 'vulkan.left', { horizontal: true, tone: 'accent' }),
        edge('src_proxy.right', 'vulkan.left', { horizontal: true }),
        edge('step_depth.bottom', 'step_shadow.top', { vertical: true }),
        edge('step_shadow.bottom', 'step_light.top', { vertical: true }),
        edge('vulkan.right', 'output.left', { horizontal: true }),
    ],
});
