import { card, col, edge, flowDiagram, group, row } from '../../lib/index.ts';

const layerPill = { height: 38, titleSize: 12.5 };
const outCard = { height: 92, titleSize: 15 };

export default flowDiagram({
    out: { zh: 'docs/zh/figures/agents/pedestrian-pipeline.svg' },
    width: 1200,
    title: { zh: '核心行人导航与刺激事件闭环' },
    layout: row({ gap: 52, align: 'stretch' }, [
        col({ gap: 22, width: 274 }, [
            group('triggers', {
                title: '触发来源',
                child: col({ gap: 12 }, [
                    card('tr_2d', { height: 46, tone: 'primary', title: '2D 控制台手动触发', titleSize: 13.5 }),
                    card('tr_py', { height: 46, tone: 'muted', title: 'Python 条件脚本 / 定时命令', titleSize: 13.5 }),
                ]),
            }),
            group('layers', {
                tone: 'container',
                title: '路网语义区域',
                child: col({ gap: 10 }, [
                    card('ly_sw', { ...layerPill, tone: 'primary', title: 'Sidewalk（人行道）' }),
                    card('ly_cw', { ...layerPill, tone: 'primary', title: 'Crosswalk（斑马线 · 绑信号）' }),
                    card('ly_rd', { ...layerPill, tone: 'accent', title: 'Roadway（车行道 · 违规解锁）' }),
                ]),
            }),
        ]),
        group('ped_core', {
            width: 472,
            tone: 'container',
            title: 'movara-core · 行人决策与运动引擎',
            child: col({ gap: 18 }, [
                card('p_norm', {
                    height: 94,
                    tone: 'primary',
                    title: '常规守规路径（Sidewalk | Crosswalk）',
                    titleSize: 14.5,
                    lines: [
                        '沿人行道导航 · 斑马线按信号通行',
                        '过街前检测来车距离与 TTC',
                    ],
                }),
                card('p_event', {
                    height: 94,
                    tone: 'accent',
                    stroke: '#93661f',
                    title: '刺激事件接管（违规横穿 / 鬼探头）',
                    titleSize: 14.5,
                    lines: [
                        { text: '临时开启 Roadway 掩码与跨路目标点', color: '#243747' },
                        '按主车 TTC 触发冲出 · 结束后交还常规策略',
                    ],
                }),
                card('p_motion', {
                    height: 94,
                    tone: 'muted',
                    title: '群体避障与运动推进',
                    titleSize: 14.5,
                    lines: [
                        '输出世界速度向量 (vx, vy) 与朝向',
                        '区间接触检测 · 违规事件 · 录制',
                    ],
                }),
            ]),
        }),
        group('ped_views', {
            width: 278,
            title: '多端输出',
            child: col({ gap: 18 }, [
                card('pv_3d', {
                    ...outCard,
                    tone: 'primary',
                    title: 'Godot 3D 视景',
                    lines: ['AnimationTree 骨骼混合', '地形贴地 · LookAt'],
                }),
                card('pv_2d', {
                    ...outCard,
                    tone: 'muted',
                    title: 'Godot 2D 态势画布',
                    lines: ['轮廓 · 速度箭头 · 轨迹'],
                }),
                card('pv_py', {
                    ...outCard,
                    tone: 'muted',
                    title: 'Python 无头接口',
                    lines: ['批量状态快照与事件流'],
                }),
            ]),
        }),
    ]),
    edges: [
        edge('triggers.right', 'ped_core.left', { horizontal: true, tone: 'accent' }),
        edge('layers.right', 'ped_core.left', { horizontal: true }),
        edge('ped_core.right', 'ped_views.left', { horizontal: true }),
    ],
});
