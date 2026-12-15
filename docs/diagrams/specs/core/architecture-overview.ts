import { card, col, edge, flowDiagram, grid, group, row } from '../../lib/index.ts';

const bindingPill = { height: 40, tone: 'accent' as const, titleSize: 14 };
const coreModule = { height: 80, titleSize: 16 };

export default flowDiagram({
    out: { zh: 'docs/zh/figures/core/architecture-overview.svg' },
    width: 1200,
    title: { zh: 'Movara 仿真执行与运行宿主' },
    layout: col({ gap: 64 }, [
        row({ gap: 26, equalWidth: true, equalHeight: true }, [
            group('mode_headless', {
                title: '无头批跑',
                child: col({ gap: 16 }, [
                    card('py_app', {
                        height: 66,
                        tone: 'primaryStrong',
                        title: 'Rust 实验程序',
                        lines: ['批量评估 · 对照实验 · 检查点分叉'],
                    }),
                    card('bind_py', { ...bindingPill, title: '进程内调用' }),
                ]),
            }),
            group('mode_standalone', {
                title: '本机交互',
                child: col({ gap: 16 }, [
                    card('web_app', {
                        height: 66,
                        tone: 'primaryStrong',
                        title: '浏览器或桌面工作台',
                        lines: ['场景编辑 · 交通配置 · 实验与回放'],
                    }),
                    card('web_adapter', { ...bindingPill, title: 'movara-server · HTTP 与 WebSocket' }),
                ]),
            }),
            group('mode_lan', {
                title: '局域网多终端',
                child: col({ gap: 16 }, [
                    row({ gap: 12, equalWidth: true, equalHeight: true }, [
                        card('lan_host', {
                            height: 66,
                            tone: 'default',
                            title: '主试端',
                            titleSize: 15,
                            lines: ['监控 · 事件触发'],
                        }),
                        card('lan_client', {
                            height: 66,
                            tone: 'default',
                            title: '被试端',
                            titleSize: 15,
                            lines: ['车前 · 座舱'],
                        }),
                    ]),
                    card('bind_server', { ...bindingPill, title: 'movara-server · 会话与订阅' }),
                ]),
            }),
        ]),
        group('core', {
            tone: 'container',
            title: 'movara-runtime · 调度与记录     ／     movara-core · 世界与逻辑步',
            child: grid({ columns: 3, gapX: 22, gapY: 18, rowHeight: 80 }, [
                card('m_map', {
                    ...coreModule,
                    tone: 'primary',
                    title: '内部路网与空间查询',
                    lines: ['道路几何 · 车道拓扑 · 高程 · 信号'],
                }),
                card('m_agents', {
                    ...coreModule,
                    tone: 'primary',
                    title: '微观车流与行人引擎',
                    lines: ['IDM/MOBIL · 路口冲突 · 过街与横穿'],
                }),
                card('m_exec', {
                    ...coreModule,
                    tone: 'primary',
                    title: '执行引擎与双推进模式',
                    lines: ['锁步/实时 · 运动学 · 位姿同步 · 接触'],
                }),
                card('m_info', {
                    ...coreModule,
                    tone: 'muted',
                    title: '感知、通信与局部记忆',
                    lines: ['视域遮挡 · 消息延迟 · 记忆隔离'],
                }),
                card('m_rec', {
                    ...coreModule,
                    tone: 'muted',
                    title: '录制、回放与检查点',
                    lines: ['独立随机源 · 检查点 · 分支 · 打标'],
                }),
                card('m_scenario', {
                    ...coreModule,
                    tone: 'accent',
                    title: '环境与场景事件',
                    lines: ['天气 · 附着 · 事件触发'],
                }),
            ]),
        }),
    ]),
    edges: [
        edge('mode_headless.bottom', 'core.top', {
            vertical: true,
            label: '直接执行',
            labelOffset: { dx: 48, dy: 4 },
        }),
        edge('mode_standalone.bottom', 'core.top', {
            vertical: true,
            label: '创建与控制',
            labelOffset: { dx: 102, dy: 4 },
        }),
        edge('mode_lan.bottom', 'core.top', {
            vertical: true,
            label: '状态与命令同步',
            labelOffset: { dx: 58, dy: 4 },
        }),
    ],
});
