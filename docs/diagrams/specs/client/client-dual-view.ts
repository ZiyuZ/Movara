import { card, col, edge, flowDiagram, group, row } from '../../lib/index.ts';

const tacCard = { height: 84, titleSize: 15 };
const visCard = { height: 82, titleSize: 15 };

export default flowDiagram({
    out: { zh: 'docs/zh/figures/client/client-dual-view.svg' },
    width: 1200,
    title: { zh: 'Godot 4 统一客户端双视角架构' },
    layout: row({ gap: 46, align: 'stretch' }, [
        group('bridge', {
            width: 292,
            title: '数据源桥接 (core_bridge)',
            child: col({ gap: 18 }, [
                card('b_local', {
                    height: 80,
                    tone: 'primaryStrong',
                    title: '单机模式：gdext 直连',
                    titleSize: 15,
                    lines: ['进程内快照 · CoordTransform'],
                }),
                card('b_lan', {
                    height: 80,
                    tone: 'muted',
                    title: '多终端模式：LAN 同步',
                    titleSize: 15,
                    lines: ['连接 movara-server 或主试机'],
                }),
                card('b_calib', {
                    height: 136,
                    tone: 'accent',
                    title: '端内本地标定（不入网）',
                    titleSize: 15,
                    lines: [
                        '方向盘/踏板校准与 FFB',
                        '座椅位置 · FOV · 三路后视镜',
                        '画质 · 副屏多窗口 HUD',
                    ],
                }),
            ]),
        }),
        col({ gap: 22, width: 790 }, [
            group('view_2d', {
                tone: 'container',
                title: '视角 A · 2D 全局态势控制台（tactical_2d）',
                headerRight: '切换 ⇄ 3D 视景',
                child: row({ gap: 18, equalWidth: true, equalHeight: true }, [
                    card('v2_canvas', {
                        ...tacCard,
                        tone: 'primary',
                        title: '矢量路网与态势画布',
                        lines: ['车道 · 信号 · 车人轮廓 · 信息边界'],
                    }),
                    card('v2_events', {
                        ...tacCard,
                        tone: 'muted',
                        title: '实验编排与事件触发',
                        lines: ['急刹 · 切入 · 违规横穿 · 鬼探头'],
                    }),
                    card('v2_ctrl', {
                        ...tacCard,
                        tone: 'muted',
                        title: '接管与回放控制',
                        lines: ['点选接管 · 终端角色 · 录制回放'],
                    }),
                ]),
            }),
            group('view_3d', {
                tone: 'container',
                title: '视角 B · 3D 驾驶与行人视景（sim_3d）',
                child: col({ gap: 18 }, [
                    row({ gap: 18, equalWidth: true, equalHeight: true }, [
                        card('v3_ego', {
                            height: 92,
                            tone: 'accent',
                            title: '人类驾驶主车（Jolt Physics）',
                            titleSize: 15,
                            lines: [
                                '四轮射线悬挂 · 轮胎摩擦 · FFB',
                                '每逻辑步回写位姿至 movara-core',
                            ],
                        }),
                        card('v3_npc', {
                            height: 92,
                            tone: 'primary',
                            title: 'NPC 车流 / 行人 / RL 展示',
                            titleSize: 15,
                            lines: [
                                '纯视觉替身（核心状态驱动）',
                                '地形贴地 · 骨骼动画 · 三路后视镜',
                            ],
                        }),
                    ]),
                    row({ gap: 18, equalWidth: true, equalHeight: true }, [
                        card('vis_gltf', {
                            ...visCard,
                            tone: 'muted',
                            title: '视觉模式 A：glTF 2.0',
                            lines: ['RoadRunner 网格 + PBR'],
                        }),
                        card('vis_3dgs', {
                            ...visCard,
                            tone: 'primaryStrong',
                            title: '视觉模式 B：3DGS',
                            lines: ['.ply/.spz + 深度遮挡 + 代理阴影'],
                        }),
                        card('vis_wm', {
                            ...visCard,
                            tone: 'muted',
                            dashed: true,
                            titleColor: '#607585',
                            title: '视觉模式 C：世界模型',
                            lines: ['外部推理视觉流扩展'],
                        }),
                    ]),
                ]),
            }),
        ]),
    ]),
    edges: [
        edge('bridge.right', 'view_2d.left', { horizontal: true }),
        edge('bridge.right:72%', 'view_3d.left', { horizontal: true }),
    ],
});
