import { card, col, customSvg, edge, flowDiagram, group, row } from '../../lib/index.ts';

const flowCard = { height: 82, titleSize: 16 };

export default flowDiagram({
    out: { zh: 'docs/zh/figures/agents/motion-diagram-1.svg' },
    width: 1200,
    title: { zh: '从参考轨迹到实际运动' },
    layout: col({ gap: 38 }, [
        group('traj_visual', {
            title: '轨迹与实际状态示意',
            child: customSvg('traj_svg', {
                width: 1088,
                height: 174,
                render: () => `
                    <rect x="0" y="0" width="700" height="174" rx="12" fill="#e5ecef"/>
                    <path d="M24 128 C194 128 220 42 400 42 S560 66 668 22" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-dasharray="8 6"/>
                    <path d="M28 122 C198 122 224 34 400 34 S556 58 664 14" fill="none" stroke="#177c79" stroke-width="3" stroke-linecap="round" stroke-dasharray="8 6"/>
                    <path d="M28 136 C182 136 250 68 416 54 S570 76 664 38" fill="none" stroke="#93661f" stroke-width="3" stroke-linecap="round"/>
                    <circle cx="28" cy="122" r="4" fill="#177c79"/>
                    <circle cx="116" cy="115" r="4" fill="#177c79"/>
                    <circle cx="212" cy="80" r="4" fill="#177c79"/>
                    <circle cx="316" cy="43" r="4" fill="#177c79"/>
                    <circle cx="420" cy="35" r="4" fill="#177c79"/>
                    <circle cx="526" cy="45" r="4" fill="#177c79"/>
                    <circle cx="664" cy="14" r="4" fill="#177c79"/>
                    <g transform="translate(306 72) rotate(-13)">
                        <rect x="-26" y="-13" width="52" height="26" rx="7" fill="#93661f"/>
                        <path d="M8 -9L17 -7V7L8 9Z" fill="#f5e6cc"/>
                        <path d="M-13 -8V8" stroke="#f5e6cc" stroke-width="2"/>
                    </g>
                    <path d="M518 44 L518 66" fill="none" stroke="#607585" stroke-width="1.6" stroke-dasharray="4 3"/>
                    <text x="530" y="76" font-size="14" fill="#607585">跟踪偏差</text>
                    <path d="M750 54 L812 54" fill="none" stroke="#177c79" stroke-width="3" stroke-dasharray="6 5"/>
                    <text x="828" y="60" font-size="16" fill="#243747" font-weight="600">参考轨迹（采样计划）</text>
                    <path d="M750 100 L812 100" fill="none" stroke="#93661f" stroke-width="3"/>
                    <text x="828" y="106" font-size="16" fill="#243747" font-weight="600">实际运动轨迹</text>
                    <text x="750" y="148" font-size="13.5" fill="#607585">参考轨迹与实际运动共享同一世界坐标系</text>
                `,
            }),
        }),
        row({ gap: 56, equalWidth: true, equalHeight: true }, [
            card('m1', {
                ...flowCard,
                tone: 'default',
                title: '提交并解析轨迹',
                lines: ['确定完整控制组'],
            }),
            card('m2', {
                ...flowCard,
                tone: 'primaryStrong',
                title: '按逻辑时间取参考状态',
                lines: ['插值位置、速度与航向'],
            }),
            card('m3', {
                ...flowCard,
                tone: 'default',
                title: '轨迹跟踪器',
                lines: ['结合当前主体实际状态'],
            }),
        ]),
        row({ gap: 56, equalWidth: true, equalHeight: true }, [
            card('m6', {
                ...flowCard,
                tone: 'default',
                title: '实际状态与跟踪偏差',
                lines: ['输出反馈与新状态'],
            }),
            card('m5', {
                ...flowCard,
                tone: 'default',
                title: '运动模型与能力约束',
                lines: ['限幅与连续积分'],
            }),
            card('m4', {
                ...flowCard,
                tone: 'primaryStrong',
                title: '有效运动输入',
                lines: ['加速度 · 转向角'],
            }),
        ]),
    ]),
    edges: [
        edge('traj_visual.bottom:84%', 'm3.top', { vertical: true, dashed: true, label: '当前状态', labelOffset: { dx: 42, dy: 4 } }),
        edge('m1.right', 'm2.left', { horizontal: true }),
        edge('m2.right', 'm3.left', { horizontal: true }),
        edge('m3.bottom', 'm4.top', { vertical: true }),
        edge('m4.left', 'm5.right', { horizontal: true }),
        edge('m5.left', 'm6.right', { horizontal: true }),
    ],
});
