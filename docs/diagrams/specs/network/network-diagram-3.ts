import { card, col, edge, flowDiagram, group, row, spacer } from '../../lib/index.ts';

const colCard = { height: 84, titleSize: 16 };

export default flowDiagram({
    out: { zh: 'docs/zh/figures/network/network-diagram-3.svg' },
    width: 1200,
    title: { zh: '地图工具、Agent 与世界状态的边界' },
    layout: col({ gap: 0 }, [
        row({ gap: 82, equalWidth: true, equalHeight: true }, [
            group('col_map', {
                title: '地图与通用工具',
                child: col({ gap: 42 }, [
                    card('ro_map', {
                        ...colCard,
                        tone: 'primaryStrong',
                        title: '只读地图',
                        lines: ['表面 · 区域 · 连接 · 规则'],
                    }),
                    card('map_query', {
                        ...colCard,
                        tone: 'default',
                        title: '几何与规则查询',
                        lines: ['投影 · 归属 · 边界 · 连接'],
                    }),
                    card('planner', {
                        ...colCard,
                        tone: 'default',
                        title: '规划工具',
                        lines: ['路网寻路 · 空间路径规划'],
                    }),
                ]),
            }),
            group('col_agent', {
                title: 'Agent 运行与策略',
                child: col({ gap: 42 }, [
                    card('agent_in', {
                        ...colCard,
                        tone: 'default',
                        title: '允许的输入',
                        lines: ['定位 · 观测 · 持续记忆'],
                    }),
                    card('agent_goal', {
                        ...colCard,
                        tone: 'default',
                        title: '目标与工具选择',
                        lines: ['偏好 · 约束 · 起终点'],
                    }),
                    card('agent_decide', {
                        ...colCard,
                        tone: 'primaryStrong',
                        title: '导航选择与行为决策',
                        lines: ['采用路线 · 路径 · 进度'],
                    }),
                ]),
            }),
            group('col_world', {
                title: '世界与运动执行',
                child: col({ gap: 168 }, [
                    card('world', {
                        ...colCard,
                        tone: 'primaryStrong',
                        title: 'World',
                        lines: ['实际状态与动态环境'],
                    }),
                    card('motion', {
                        ...colCard,
                        tone: 'default',
                        title: '运动执行',
                        lines: ['动作 · 能力约束 · 接触'],
                    }),
                ]),
            }),
        ]),
        spacer(0, 66),
    ]),
    edges: [
        edge('ro_map.bottom', 'map_query.top', { vertical: true }),
        edge('ro_map.left', 'planner.left', { routing: 'ortho', viaX: 20 }),
        edge('agent_in.bottom', 'agent_goal.top', { vertical: true }),
        edge('agent_goal.bottom', 'agent_decide.top', { vertical: true }),
        edge('world.left', 'agent_in.right', { horizontal: true, label: '信息适配', labelOffset: { dy: -10 } }),
        edge('agent_goal.left:35%', 'map_query.right', { horizontal: true, label: '查询条件', labelOffset: { dy: -10 } }),
        edge('map_query.right:72%', 'agent_goal.left', { horizontal: true, dashed: true, label: '查询结果', labelOffset: { dy: 18 } }),
        edge('agent_decide.left:72%', 'planner.right', { horizontal: true, label: '规划请求', labelOffset: { dy: 18 } }),
        edge('planner.right:35%', 'agent_decide.left', { horizontal: true, dashed: true, label: '候选路径', labelOffset: { dy: -10 } }),
        edge('agent_decide.right', 'motion.left', { horizontal: true, label: '动作', labelOffset: { dy: -10 } }),
        edge('motion.top', 'world.bottom', { vertical: true, label: '统一提交', labelOffset: { dx: 42, dy: 4 } }),
        edge('world.right', 'planner.bottom', {
            routing: 'ortho',
            outOffset: 24,
            viaY: 544,
            dashed: true,
            label: '按版本与信息权限提供动态上下文',
            labelOffset: { dy: -10 },
        }),
    ],
});
