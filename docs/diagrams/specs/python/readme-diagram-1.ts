import { card, col, edge, flowDiagram, group, row } from '../../lib/index.ts';

export default flowDiagram({
    out: { zh: 'docs/zh/figures/python/readme-diagram-1.svg' },
    width: 1200,
    title: { zh: 'Python API 双模式接入架构' },
    layout: row({ gap: 32, equalWidth: true, equalHeight: true }, [
        group('mode_pyo3', {
            tone: 'container',
            title: '模式一 · 进程内直连（PyO3）',
            child: col({ gap: 26 }, [
                card('py_script', {
                    height: 66,
                    tone: 'muted',
                    title: 'Python 实验脚本 / RL 循环',
                    lines: ['movara.Simulation.from_scene(path) · sim.step(...)'],
                }),
                card('py_bind', {
                    height: 48,
                    tone: 'accent',
                    title: 'movara-py (PyO3 + 连续数组)',
                    titleSize: 15,
                }),
                card('py_core', {
                    height: 68,
                    tone: 'primaryStrong',
                    title: 'movara-core（当前进程内）',
                    lines: ['步进释放 GIL · 内存检查点与分支'],
                }),
            ]),
        }),
        group('mode_lan', {
            tone: 'default',
            title: '模式二 · 局域网接入运行实例（LAN）',
            child: col({ gap: 56 }, [
                card('lan_script', {
                    height: 66,
                    tone: 'muted',
                    title: 'Python 控制与观测脚本',
                    lines: ['movara.connect(endpoint) · 事件触发 · 策略接管'],
                }),
                card('lan_server', {
                    height: 112,
                    tone: 'primaryStrong',
                    title: 'movara-server / Godot 4 实例',
                    lines: ['承载 movara-core', '共享逻辑时钟与世界状态'],
                }),
            ]),
        }),
    ]),
    edges: [
        edge('py_script.bottom', 'py_bind.top', { vertical: true }),
        edge('py_bind.bottom', 'py_core.top', { vertical: true }),
        edge('lan_script.bottom', 'lan_server.top', {
            vertical: true,
            label: '二进制状态帧与命令',
            labelOffset: { dx: 82, dy: 4 },
        }),
    ],
});
