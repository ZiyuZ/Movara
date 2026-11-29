import { card, col, edge, flowDiagram, row } from '../../lib/index.ts';

const topCard = { height: 82, titleSize: 16 };
const botCard = { height: 82, titleSize: 16 };

export default flowDiagram({
    out: { zh: 'docs/zh/figures/agents/trajectory-authoring.svg' },
    width: 1200,
    title: { zh: '轨迹编制、校验与执行' },
    layout: col({ gap: 48 }, [
        row({ gap: 44, equalWidth: true, equalHeight: true }, [
            card('start_state', {
                ...topCard,
                tone: 'default',
                title: '实际起始状态',
                lines: ['中心位姿 · 速度 · 状态版本'],
            }),
            card('draft', {
                ...topCard,
                tone: 'default',
                title: '编制草稿',
                lines: ['通过点 · 速度 · 到达时间'],
            }),
            card('constraints', {
                ...topCard,
                tone: 'accent',
                title: '约束与生成配置',
                lines: ['运动能力 · 规则 · 实验条件'],
            }),
        ]),
        row({ gap: 44 }, [
            card('gen_check', {
                alignCenterWith: 'draft',
                width: 346,
                height: 86,
                tone: 'primaryStrong',
                title: '生成与校验',
                titleSize: 17,
                lines: ['曲线 · 时间安排 · 约束检查'],
            }),
        ]),
        row({ gap: 44, equalWidth: true, equalHeight: true }, [
            card('diag', {
                ...botCard,
                tone: 'accent',
                title: '诊断与显式修订',
                lines: ['定位区段 · 调整条件后再生成'],
            }),
            card('full_traj', {
                ...botCard,
                tone: 'default',
                stroke: '#177c79',
                title: '带时间的完整轨迹',
                lines: ['采样位姿 · 速度 · 生效区间'],
            }),
            card('track', {
                ...botCard,
                tone: 'primaryStrong',
                title: '提交与实际跟踪',
                lines: ['边界校验 · 运动输入 · 偏差反馈'],
            }),
        ]),
    ]),
    edges: [
        edge('start_state.bottom', 'gen_check.left', { routing: 'ortho', viaY: 253 }),
        edge('draft.bottom', 'gen_check.top', { vertical: true }),
        edge('constraints.bottom', 'gen_check.right', { routing: 'ortho', viaY: 253 }),
        edge('gen_check.bottom:25%', 'diag.top', { routing: 'ortho', tone: 'accent' }),
        edge('gen_check.bottom', 'full_traj.top', { vertical: true, label: '通过检查', labelOffset: { dx: 44, dy: 4 } }),
        edge('full_traj.right', 'track.left', { horizontal: true }),
    ],
});
