import { card, col, edge, flowDiagram, row } from '../../lib/index.ts';

const stageCard = { height: 150, titleSize: 17 };

export default flowDiagram({
    out: { zh: 'docs/zh/figures/core/execution-diagram-1.svg' },
    width: 1200,
    title: { zh: '逻辑步五阶段执行流程' },
    timeline: {
        ticks: [
            { xPct: 0.02, label: '边界 k · t(k)', align: 'start' },
            { xPct: 0.96, label: '边界 k+1 · t(k+1)', align: 'end' },
        ],
    },
    layout: col({ gap: 28 }, [
        row({ gap: 22, equalWidth: true, equalHeight: true }, [
            card('s1', {
                ...stageCard,
                tone: 'default',
                stroke: '#177c79',
                strokeWidth: 1.5,
                badge: '阶段 1',
                title: '应用命令窗口',
                lines: ['信号 · 事件 · 增删主体', '同批动作与命令生效'],
            }),
            card('s2', {
                ...stageCard,
                tone: 'default',
                badge: '阶段 2',
                title: '观测与记忆',
                lines: ['接收到达的通信消息', '刷新 Agent 局部记忆'],
            }),
            card('s3', {
                ...stageCard,
                tone: 'primary',
                badge: '阶段 3',
                title: '决策与动作解析',
                lines: ['内置车流与行人策略', '合并外部与接管输入'],
            }),
            card('s4', {
                ...stageCard,
                tone: 'primary',
                badge: '阶段 4',
                title: '运动与区间接触',
                lines: ['运动学积分', '采纳 Jolt 主车位姿', '区间接触与违规判定'],
            }),
            card('s5', {
                ...stageCard,
                tone: 'default',
                stroke: '#177c79',
                strokeWidth: 1.5,
                badge: '阶段 5',
                title: '提交状态快照',
                lines: ['输出 StepResult 与事件', '写入录制与快照缓存'],
            }),
        ]),
        row({ gap: 22 }, [
            card('jolt_hint', {
                alignCenterWith: 's4',
                width: 212,
                height: 64,
                tone: 'accent',
                title: 'Godot Jolt (60-120 Hz)',
                titleSize: 14,
                lines: [{ text: '提交主车位姿与控制量', size: 12 }],
            }),
        ]),
    ]),
    edges: [
        edge('s1.right', 's2.left', { horizontal: true }),
        edge('s2.right', 's3.left', { horizontal: true }),
        edge('s3.right', 's4.left', { horizontal: true }),
        edge('s4.right', 's5.left', { horizontal: true }),
        edge('jolt_hint.top', 's4.bottom', { vertical: true, tone: 'accent', dashed: true }),
    ],
});
