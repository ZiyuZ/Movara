import { card, col, edge, flowDiagram, row } from '../../lib/index.ts';

const midCard = { height: 84, titleSize: 16 };

export default flowDiagram({
    out: { zh: 'docs/zh/figures/python/events-diagram-1.svg' },
    width: 1200,
    title: { zh: '事故事件的处理与下一步控制' },
    layout: col({ gap: 50, align: 'center' }, [
        row({ width: 740, gap: 60, equalWidth: true, equalHeight: true }, [
            card('contact', {
                height: 80,
                tone: 'primaryStrong',
                title: '接触、停驶与占用',
                titleSize: 16,
                lines: ['movara-core 产生接触事实'],
            }),
            card('event_batch', {
                height: 80,
                tone: 'primaryStrong',
                title: '带版本的事故事件',
                titleSize: 16,
                lines: ['对象 · 时刻 · 状态版本'],
            }),
        ]),
        row({ width: 1128, gap: 46, equalWidth: true, equalHeight: true }, [
            card('opt_pause', {
                ...midCard,
                tone: 'default',
                title: '内置场景选项',
                lines: ['事故后暂停等配置'],
            }),
            card('py_cb', {
                ...midCard,
                tone: 'default',
                title: 'Python 控制回调',
                lines: ['返回控制与干预命令'],
            }),
            card('obs_cb', {
                ...midCard,
                tone: 'muted',
                title: '客户端 / 观察回调',
                lines: ['展示 · 统计 · 外部通知'],
            }),
        ]),
        row({ width: 820, gap: 80, equalWidth: true, equalHeight: true }, [
            card('cmd_entry', {
                height: 80,
                tone: 'primaryStrong',
                title: '统一命令入口',
                titleSize: 16,
                lines: ['校验并应用边界修改'],
            }),
            card('next_step', {
                height: 80,
                tone: 'default',
                title: '下一逻辑步',
                titleSize: 16,
                lines: ['按确认后的运行状态推进'],
            }),
        ]),
    ]),
    edges: [
        edge('contact.right', 'event_batch.left', { horizontal: true }),
        edge('event_batch.bottom', 'opt_pause.top', { routing: 'ortho' }),
        edge('event_batch.bottom', 'py_cb.top', { routing: 'ortho' }),
        edge('event_batch.bottom', 'obs_cb.top', { routing: 'ortho', dashed: true }),
        edge('opt_pause.bottom', 'cmd_entry.top:28%', { routing: 'ortho' }),
        edge('py_cb.bottom', 'cmd_entry.top:72%', { routing: 'ortho' }),
        edge('cmd_entry.right', 'next_step.left', { horizontal: true }),
    ],
});
