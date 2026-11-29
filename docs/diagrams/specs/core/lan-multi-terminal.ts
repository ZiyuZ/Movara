import { card, col, edge, flowDiagram, group, row } from '../../lib/index.ts';

const termCard = { width: 300, height: 128, titleSize: 16 };

export default flowDiagram({
    out: { zh: 'docs/zh/figures/core/lan-multi-terminal.svg' },
    width: 1200,
    title: { zh: '局域网多终端同世界同步拓扑' },
    layout: row({ gap: 80, align: 'stretch' }, [
        col({ gap: 26, width: 300 }, [
            card('t_host', {
                ...termCard,
                tone: 'default',
                stroke: '#177c79',
                title: '主试机 · 2D 控制台',
                lines: [
                    '全局启停 · 角色分配 · 天气光照',
                    '触发急刹/切入/鬼探头',
                    { text: '上行：管理命令  |  下行：态势帧', color: '#177c79', size: 12 },
                ],
            }),
            card('t_py', {
                ...termCard,
                tone: 'default',
                title: 'Python 实验节点',
                lines: [
                    '条件触发 · 外部策略接管',
                    '指标采集 · 外部设备打标',
                    { text: '上行：控制批次  |  下行：状态帧', color: '#607585', size: 12 },
                ],
            }),
        ]),
        group('server', {
            width: 368,
            tone: 'container',
            title: 'movara-server / 主试机核心',
            subtitle: '实时模式（20-50 Hz）',
            child: col({ gap: 16 }, [
                card('srv_world', {
                    height: 60,
                    tone: 'primary',
                    title: '逻辑时钟与世界状态',
                    titleSize: 15,
                    lines: ['录制 · 碰撞判定 · 信号与 NPC'],
                }),
                card('srv_net', {
                    height: 60,
                    tone: 'muted',
                    title: '二进制增量状态帧广播',
                    titleSize: 15,
                    lines: ['位姿 · 速度 · 信号 · 领域事件'],
                }),
                card('srv_iso', {
                    height: 50,
                    tone: 'accent',
                    title: '客户端会话与断线隔离',
                    titleSize: 14,
                }),
            ]),
        }),
        col({ gap: 26, width: 300 }, [
            card('t_ego', {
                ...termCard,
                tone: 'default',
                stroke: '#177c79',
                title: '被试机 A · 3D 驾驶席',
                lines: [
                    '本地 Jolt 物理 + DirectInput FFB',
                    '远端实体帧间插值',
                    { text: '上行：主车位姿  |  下行：周边帧', color: '#177c79', size: 12 },
                ],
            }),
            card('t_ped', {
                ...termCard,
                tone: 'default',
                stroke: '#177c79',
                title: '被试机 B · 3D 行人/副车端',
                lines: [
                    '第一人称过街或副车驾驶',
                    '本地座椅/FOV/后视镜配置',
                    { text: '上行：主体状态  |  下行：周边帧', color: '#177c79', size: 12 },
                ],
            }),
        ]),
    ]),
    edges: [
        edge('t_host.right:40%', 'server.left', { horizontal: true }),
        edge('server.left:28%', 't_host.right', { horizontal: true, dashed: true }),
        edge('t_py.right:40%', 'server.left', { horizontal: true }),
        edge('server.left:78%', 't_py.right', { horizontal: true, dashed: true }),
        edge('t_ego.left:40%', 'server.right', { horizontal: true }),
        edge('server.right:28%', 't_ego.left', { horizontal: true, dashed: true }),
        edge('t_ped.left:40%', 'server.right', { horizontal: true }),
        edge('server.right:78%', 't_ped.left', { horizontal: true, dashed: true }),
    ],
});
