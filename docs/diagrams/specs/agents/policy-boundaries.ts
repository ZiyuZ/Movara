import { card, col, edge, flowDiagram, group, row } from '../../lib/index.ts';

export default flowDiagram({
    out: { zh: 'docs/zh/figures/agents/policy-boundaries.svg' },
    width: 1200,
    title: { zh: '研究代码与仿真执行的职责边界' },
    layout: col({ gap: 44, align: 'center' }, [
        row({ width: 1020, gap: 52, equalWidth: true, equalHeight: true }, [
            group('py_env', {
                title: 'Python 研究环境',
                subtitle: '模型 · 规划 · 训练框架 · 私有记忆',
                child: card('py_api', {
                    height: 60,
                    tone: 'muted',
                    title: '查询与批量动作 · Python API (PyO3 / LAN)',
                    titleSize: 15,
                }),
            }),
            group('rust_ref', {
                tone: 'primary',
                title: '核心内置参考策略（Rust）',
                subtitle: '路线跟随 · 行人过街 · 违规事件状态机',
                child: card('rust_in', {
                    height: 60,
                    tone: 'default',
                    title: 'movara-core 进程内调用',
                    titleSize: 15,
                }),
            }),
        ]),
        card('boundary', {
            width: 920,
            height: 78,
            tone: 'default',
            stroke: '#177c79',
            strokeWidth: 1.5,
            title: '统一领域接口与边界校验',
            titleSize: 17,
            lines: ['目标与路线 · 短时轨迹 · 直接控制 · 外部物理同步'],
        }),
        card('core_exec', {
            width: 1020,
            height: 92,
            tone: 'primaryStrong',
            title: 'movara-core · 世界状态与逻辑时钟',
            titleSize: 17,
            lines: [
                '命令解析 → 运动与外部位姿同步 → 区间接触 → 新状态',
                '只读快照 · 领域事件 · 实际执行反馈',
            ],
        }),
    ]),
    edges: [
        edge('py_env.bottom', 'boundary.top:25%', { vertical: true }),
        edge('rust_ref.bottom', 'boundary.top:75%', { vertical: true }),
        edge('boundary.bottom', 'core_exec.top', { vertical: true, label: '校验能力与时序', labelOffset: { dx: 64, dy: 4 } }),
        edge('core_exec.left', 'py_env.left', { routing: 'ortho', viaX: 46, dashed: true }),
        edge('core_exec.right', 'rust_ref.right', { routing: 'ortho', viaX: 1154, dashed: true }),
    ],
});
