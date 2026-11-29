import { card, col, customSvg, edge, flowDiagram, group, row, spacer } from '../../lib/index.ts';

const boxCard = { height: 84, titleSize: 16 };

export default flowDiagram({
    out: { zh: 'docs/zh/figures/agents/agents-diagram-1.svg' },
    width: 1200,
    title: { zh: '主体状态、行为与运动反馈' },
    layout: col({ gap: 28 }, [
        row({ width: 1128, gap: 0 }, [
            card('ext_ctrl', {
                x: 839,
                width: 306,
                height: 48,
                tone: 'accent',
                title: '客户端 / Python API 临时控制',
                titleSize: 14.5,
            }),
        ]),
        row({ gap: 48, equalWidth: true, equalHeight: true }, [
            group('g_world', {
                title: '世界状态',
                child: col({ gap: 28 }, [
                    customSvg('car_visual', {
                        width: 304,
                        height: 98,
                        render: () => `
                            <rect x="0" y="0" width="304" height="98" rx="10" fill="#e5ecef"/>
                            <path d="M18 46 L286 46" fill="none" stroke="#ffffff" stroke-width="2" stroke-dasharray="6 5"/>
                            <g transform="translate(152 46)">
                                <rect x="-28" y="-14" width="56" height="28" rx="7" fill="#177c79"/>
                                <path d="M9 -10 L19 -8 V8 L9 10 Z" fill="#cce4e1"/>
                                <path d="M-14 -9 V9" stroke="#cce4e1" stroke-width="2"/>
                            </g>
                            <text x="152" y="86" font-size="13.5" fill="#607585" text-anchor="middle">实际位姿与运动</text>
                        `,
                    }),
                    card('entity_state', {
                        ...boxCard,
                        tone: 'primaryStrong',
                        title: '实体状态',
                        lines: ['World 当前版本'],
                    }),
                ]),
            }),
            group('g_agent', {
                title: 'Agent',
                child: col({ gap: 36 }, [
                    card('obs_mem', {
                        ...boxCard,
                        tone: 'default',
                        title: '观测与持续记忆',
                        lines: ['按允许信息范围构造输入'],
                    }),
                    card('behavior', {
                        ...boxCard,
                        tone: 'primaryStrong',
                        title: '行为模型',
                        lines: ['主体独立的私有状态'],
                    }),
                ]),
            }),
            group('g_ctrl', {
                title: '控制与运动',
                child: col({ gap: 36 }, [
                    card('resolve', {
                        ...boxCard,
                        tone: 'default',
                        title: '动作解析',
                        lines: ['合并候选控制输入'],
                    }),
                    card('motion_model', {
                        ...boxCard,
                        tone: 'primaryStrong',
                        title: '运动模型',
                        lines: ['能力约束与实际运动'],
                    }),
                ]),
            }),
        ]),
        row({ width: 1128, gap: 0 }, [
            card('next_state', {
                alignCenterWith: 'motion_model',
                width: 304,
                height: 82,
                tone: 'primaryStrong',
                title: '下一阶段实体状态',
                titleSize: 16,
                lines: ['位姿 · 运动 · 执行反馈'],
            }),
        ]),
        spacer(0, 40),
    ]),
    edges: [
        edge('ext_ctrl.bottom', 'resolve.top', { vertical: true, tone: 'accent' }),
        edge('entity_state.right', 'obs_mem.left', { routing: 'ortho' }),
        edge('obs_mem.bottom', 'behavior.top', { vertical: true }),
        edge('behavior.right', 'resolve.left', { routing: 'ortho' }),
        edge('resolve.bottom', 'motion_model.top', { vertical: true }),
        edge('motion_model.bottom', 'next_state.top', { vertical: true }),
        edge('next_state.left', 'behavior.bottom', {
            routing: 'ortho',
            viaY: 572,
            dashed: true,
            label: '反馈用于后续决策',
            labelOffset: { dy: -10 },
        }),
        edge('next_state.bottom', 'entity_state.bottom', {
            routing: 'ortho',
            viaY: 642,
            dashed: true,
            label: '提交后更新世界状态',
            labelOffset: { dy: -10 },
        }),
    ],
});
