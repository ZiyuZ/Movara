import { card, col, edge, flowDiagram, grid, group, row } from '../lib/index.ts';

// 复用相同风格的卡片模板与固定高度
const bindingPill = { height: 42, tone: 'accent' as const, titleSize: 14 };
const coreModule = { height: 84, titleSize: 16 };

export default flowDiagram({
    out: { zh: 'docs/zh/core/figures/architecture-overview.svg' },
    width: 1200,
    title: { zh: 'Movara 总体架构与三种运行形态' },
    subtitle: { zh: '同一 Rust 核心通过进程内绑定或局域网服务驱动 Godot 4 客户端与 Python 接口。' },
    layout: col({ gap: 72 }, [
        row({ gap: 26, equalWidth: true, equalHeight: true }, [
            group('mode_headless', {
                title: '形态一 · 无头批跑（锁步模式）',
                child: col({ gap: 16 }, [
                    card('py_app', {
                        height: 68,
                        tone: 'primaryStrong',
                        title: 'Python 实验与强化学习',
                        lines: ['批量评估 · 策略训练 · 检查点分叉'],
                    }),
                    card('bind_py', { ...bindingPill, title: 'movara-py (PyO3)' }),
                ]),
            }),
            group('mode_standalone', {
                title: '形态二 · 单机一体（默认）',
                child: col({ gap: 16 }, [
                    card('godot_app', {
                        height: 68,
                        tone: 'primaryStrong',
                        title: 'Godot 4 双视角客户端',
                        lines: ['2D 态势控制台 ⇄ 3D 驾驶/行人/3DGS'],
                    }),
                    card('bind_gdext', { ...bindingPill, title: 'movara-gdext (gdext)' }),
                ]),
            }),
            group('mode_lan', {
                title: '形态三 · 局域网多终端（实时模式）',
                child: col({ gap: 16 }, [
                    row({ gap: 12, equalWidth: true, equalHeight: true }, [
                        card('lan_host', {
                            height: 68,
                            tone: 'default',
                            title: '主试端 (2D)',
                            titleSize: 15,
                            lines: ['监控 · 事件触发'],
                        }),
                        card('lan_client', {
                            height: 68,
                            tone: 'default',
                            title: '被试端 (3D)',
                            titleSize: 15,
                            lines: ['驾驶席 · 行人端'],
                        }),
                    ]),
                    card('bind_server', { ...bindingPill, title: 'movara-server (LAN)' }),
                ]),
            }),
        ]),
        group('core', {
            tone: 'container',
            title: 'movara-core · Rust 核心（右手 Z-up 坐标系）',
            subtitle: '独立编译与测试，不依赖图形界面。世界状态、交通规则、行人导航与实验记录均由核心统一维护。',
            child: grid({ columns: 3, gapX: 22, gapY: 18, rowHeight: 84 }, [
                card('m_map', {
                    ...coreModule,
                    tone: 'primary',
                    title: '纯 Rust OpenDRIVE 与空间查询',
                    lines: ['道路几何 · 车道拓扑 · 高程 · 信号'],
                }),
                card('m_agents', {
                    ...coreModule,
                    tone: 'primary',
                    title: '微观车流与行人决策引擎',
                    lines: ['IDM/MOBIL · 路口冲突 · 过街与横穿'],
                }),
                card('m_exec', {
                    ...coreModule,
                    tone: 'primary',
                    title: '执行引擎与双推进模式',
                    lines: ['锁步/实时 · 运动学 · Jolt 同步 · 接触'],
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
                    title: '录制、回放与检查点分支',
                    lines: ['独立随机源 · 检查点 · 分支 · 打标'],
                }),
                card('m_ffb', {
                    ...coreModule,
                    tone: 'accent',
                    title: 'Windows DirectInput 力反馈',
                    lines: ['纯 Rust windows crate 调用 dinput8.dll'],
                }),
            ]),
        }),
    ]),
    edges: [
        edge('mode_headless.bottom', 'core.top', {
            vertical: true,
            label: '进程内直连',
            labelOffset: { dx: 48, dy: 4 },
        }),
        edge('mode_standalone.bottom', 'core.top', {
            vertical: true,
            label: '进程内直连 + CoordTransform',
            labelOffset: { dx: 102, dy: 4 },
        }),
        edge('mode_lan.bottom', 'core.top', {
            vertical: true,
            label: '二进制状态同步',
            labelOffset: { dx: 58, dy: 4 },
        }),
    ],
});
