import { card, col, edge, flowDiagram, group, row } from '../../lib/index.ts';

export default flowDiagram({
    out: { zh: 'docs/zh/figures/network/network-diagram-1.svg' },
    width: 1200,
    title: { zh: '物理空间、规划与主体行为' },
    layout: col({ gap: 44 }, [
        row({ gap: 48, equalWidth: true, equalHeight: true }, [
            group('g_space', {
                title: '地图与空间',
                child: col({ gap: 36 }, [
                    row({ gap: 22, equalWidth: true, equalHeight: true }, [
                        card('surface', {
                            height: 76,
                            tone: 'default',
                            title: '承载表面',
                            lines: ['地面 · 坡面 · 桥面'],
                        }),
                        card('obstacle', {
                            height: 76,
                            tone: 'default',
                            title: '障碍与主体几何',
                        }),
                    ]),
                    card('geom_query', {
                        height: 62,
                        tone: 'primaryStrong',
                        title: '空间几何查询',
                    }),
                ]),
            }),
            group('g_org', {
                title: '交通组织与规划',
                child: col({ gap: 36 }, [
                    row({ gap: 22, equalWidth: true, equalHeight: true }, [
                        card('areas', {
                            height: 76,
                            tone: 'default',
                            title: '通行区域与连接',
                        }),
                        card('rules', {
                            height: 76,
                            tone: 'default',
                            title: '交通规则',
                        }),
                    ]),
                    card('road_route', {
                        height: 62,
                        tone: 'primaryStrong',
                        title: '路网寻路',
                    }),
                ]),
            }),
        ]),
        row({ gap: 48 }, [
            card('space_plan', {
                alignCenterWith: 'geom_query',
                width: 340,
                height: 76,
                tone: 'primary',
                title: '空间路径规划',
                lines: ['表面 · 形状 · 运动能力'],
            }),
        ]),
        col({ gap: 38, align: 'center' }, [
            card('policy', {
                width: 380,
                height: 78,
                tone: 'primaryStrong',
                title: 'Agent 策略',
                lines: ['采用建议 · 局部微调 · 自有决策'],
            }),
            card('exec', {
                width: 380,
                height: 68,
                tone: 'default',
                title: '动作与运动执行',
            }),
            card('state', {
                width: 380,
                height: 78,
                tone: 'primary',
                title: '实际状态',
                lines: ['位姿 · 占用 · 接触'],
            }),
        ]),
    ]),
    edges: [
        // 顶组内 4 条全部垂直直线
        edge('surface.bottom', 'geom_query.top', { vertical: true }),
        edge('obstacle.bottom', 'geom_query.top', { vertical: true }),
        edge('areas.bottom', 'road_route.top', { vertical: true }),
        edge('rules.bottom', 'road_route.top', { vertical: true }),
        edge('geom_query.bottom', 'space_plan.top', { vertical: true }),
        edge('space_plan.bottom', 'policy.top:25%', {
            routing: 'ortho',
            viaY: 488,
            label: '候选空间路径',
            labelOffset: { dx: 6, dy: 20 },
        }),
        edge('road_route.bottom', 'policy.top:75%', {
            routing: 'ortho',
            viaY: 452,
            label: '参考路线',
            labelOffset: { dx: 24, dy: -8 },
        }),
        edge('rules.right', 'policy.right', {
            routing: 'ortho',
            viaX: 1168,
            tone: 'accent',
            label: '规则输入',
            labelOffset: { dx: -44, dy: 20 },
        }),
        edge('policy.bottom', 'exec.top', { vertical: true }),
        edge('exec.bottom', 'state.top', { vertical: true }),
        edge('state.left', 'geom_query.left', {
            routing: 'ortho',
            viaX: 20,
            dashed: true,
            label: '下一版本查询输入',
            labelOffset: { dx: 82, dy: 140 },
        }),
    ],
});
