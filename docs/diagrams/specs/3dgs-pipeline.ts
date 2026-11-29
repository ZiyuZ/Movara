import { card, col, edge, flowDiagram, group, row } from '../lib/index.ts';

// 复用相同尺寸的三层输入卡片与合成步骤卡片
const sourceCard = { width: 350, height: 122, align: 'left' as const, titleSize: 16 };
const synthStep = { height: 90, titleSize: 15 };

export default flowDiagram({
    out: { zh: 'client/docs/zh/figures/3dgs-pipeline.svg' },
    width: 1200,
    title: { zh: '3DGS 深度遮挡与不可见代理路面融合管线' },
    subtitle: { zh: '3DGS 点云只负责静态视觉外观，物理碰撞、深度遮挡与动态阴影通过三层管线解耦合成。' },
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
                    { text: '输出：前景颜色缓冲 + 深度缓冲 (Z-Buffer)', color: '#243747', size: 12.5 },
                ],
            }),
            card('src_gs', {
                ...sourceCard,
                tone: 'accent',
                title: '层 2 · 静态视觉（3DGS 点云）',
                lines: [
                    '.ply / .spz / .sog（支持空间分块流式加载）',
                    { text: '输出：经 CompositorEffect 排序的静态街景', color: '#243747', size: 12.5 },
                ],
            }),
            card('src_proxy', {
                ...sourceCard,
                tone: 'primary',
                titleColor: '#243747',
                title: '层 3 · 不可见代理网格（对齐坐标）',
                lines: [
                    '来源：RoadRunner 路面或深度图重建',
                    { text: '承担：Jolt 贴地、护栏碰撞与 Shadow Catcher', color: '#243747', size: 12.5 },
                ],
            }),
        ]),
        group('vulkan', {
            width: 376,
            tone: 'container',
            title: 'Godot 4 Forward+ (Vulkan) 合成',
            child: col({ gap: 24 }, [
                card('step_depth', {
                    ...synthStep,
                    tone: 'primary',
                    titleColor: '#243747',
                    title: '1. 深度感知遮挡测试',
                    lines: ['比较高斯点深度与前景 Z-Buffer', '建筑树木遮挡后方车，前方车遮挡背景'],
                }),
                card('step_shadow', {
                    ...synthStep,
                    tone: 'accent',
                    title: '2. Shadow Catcher 实时阴影',
                    lines: ['透明代理路面仅输出动态阴影衰减', '叠加至 3DGS 路面，消除车辆漂浮感'],
                }),
                card('step_light', {
                    ...synthStep,
                    tone: 'muted',
                    title: '3. 环境探针光照匹配',
                    lines: ['采样 3DGS 的 SH 环境光与反射探针', '统一动态车人与静态街景的色温明暗'],
                }),
            ]),
        }),
        group('output', {
            width: 310,
            title: '视口输出与性能控制',
            child: col({ gap: 20 }, [
                card('out_main', {
                    height: 102,
                    tone: 'primary',
                    titleColor: '#243747',
                    title: '主驾驶视窗（全分辨率）',
                    lines: [
                        '完整 3DGS + 动态遮挡 + 阴影',
                        { text: '目标 60+ FPS 流畅交互', color: '#177c79' },
                    ],
                }),
                card('out_mirror', {
                    height: 102,
                    tone: 'muted',
                    title: '三路后视镜 SubViewport',
                    lines: ['降分辨率 (512×256) + 隔帧刷新', '3DGS 模式可降 LOD 或用代理网格'],
                }),
                card('out_fallback', {
                    height: 76,
                    tone: 'accent',
                    title: '一键切换回 glTF 常规网格',
                    titleSize: 14,
                    lines: [{ text: '共用同一套 OpenDRIVE 与代理碰撞', size: 12 }],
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
