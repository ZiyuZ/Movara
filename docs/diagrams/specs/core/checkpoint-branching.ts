import { card, col, edge, flowDiagram, group, row } from '../../lib/index.ts';

const branchCard = { width: 350, height: 64, titleSize: 14.5 };

export default flowDiagram({
    out: { zh: 'docs/zh/figures/core/checkpoint-branching.svg' },
    width: 1200,
    title: { zh: '检查点保存与多分支对照实验' },
    layout: group('branch_area', {
        title: '共同历史与干预分叉',
        child: row({ gap: 56, align: 'center' }, [
            card('hist', {
                width: 266,
                height: 80,
                tone: 'primary',
                title: 'Tick 0 → 200 · 共同历史',
                titleSize: 15,
                lines: ['分叉前状态与随机序列一致'],
            }),
            card('ckpt', {
                width: 236,
                height: 84,
                tone: 'accent',
                stroke: '#93661f',
                strokeWidth: 1.8,
                title: '检查点 @ Tick 200',
                titleSize: 15.5,
                lines: ['世界 · 记忆 · 随机源 · 队列'],
            }),
            col({ gap: 16, width: 350 }, [
                card('br_a', {
                    ...branchCard,
                    tone: 'primary',
                    title: '分支 A · 基线运行（无干预）',
                    lines: ['沿原配时与策略继续演化至 Tick 600'],
                }),
                card('br_b', {
                    ...branchCard,
                    tone: 'accent',
                    title: '分支 B · 注入信号干预（绿灯提前 3s）',
                    lines: ['各主体按新信号重新决策'],
                }),
                card('br_c', {
                    ...branchCard,
                    tone: 'accent',
                    dashed: true,
                    title: '分支 C · 切换策略或触发行人横穿',
                    lines: ['记录来源运行 ID 与分叉时刻'],
                }),
            ]),
        ]),
    }),
    edges: [
        edge('hist.right', 'ckpt.left', { horizontal: true }),
        edge('ckpt.right:30%', 'br_a.left', { routing: 'ortho' }),
        edge('ckpt.right:50%', 'br_b.left', { horizontal: true, tone: 'accent' }),
        edge('ckpt.right:70%', 'br_c.left', { routing: 'ortho', tone: 'accent', dashed: true }),
    ],
});
