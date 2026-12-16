import { card, col, edge, flowDiagram, group, row } from '../../lib/index.ts';

const block = { height: 88, titleSize: 16 };
const across = { gap: 58, equalWidth: true, equalHeight: true };

export default flowDiagram({
    out: { zh: 'docs/zh/figures/core/road-revisions.svg' },
    width: 1140,
    title: { zh: '道路工程的修订与派生数据' },
    layout: col({ gap: 54 }, [
        row(across, [
            card('source', {
                ...block, title: '导入来源 · SourceDocument',
                lines: ['原始几何 · 来源记录'],
            }),
            card('project', {
                ...block, tone: 'primaryStrong', title: '工程修订 · RoadProject',
                lines: ['参考线 · 横断面 · 规则 · 编辑历史'],
            }),
            card('edits', {
                ...block, title: '编辑事务 · ProjectAction',
                lines: ['修改 · 撤销 · 重做'],
            }),
        ]),
        group('build', {
            title: '编译产物 · SceneBuild',
            child: row({ gap: 24, equalWidth: true, equalHeight: true }, [
                card('span', {
                    ...block, tone: 'primary', title: '解析布局与来源 · RoadSpan',
                    lines: ['物理切段 · 源里程 · 路缘归属'],
                }),
                card('topology', {
                    ...block, tone: 'primary', title: '引用关系 · SceneTopology',
                    lines: ['有效区间 · 进口 · 转向 · 过街 · 信号组'],
                }),
                card('net', {
                    ...block, tone: 'primary', title: '通行路网 · RoadNetwork',
                    lines: ['车道连接 · 步行空间 · 通行权限'],
                }),
            ]),
        }),
        row(across, [
            card('display', {
                ...block, title: '工作台',
                lines: ['地图图层 · 拾取 · 选中对象'],
            }),
            card('review', {
                ...block, tone: 'accent', title: '规则核对与路径查询',
                lines: ['候选连接 · 引用状态 · 可达路径'],
            }),
            card('world', {
                ...block, title: '运行实例',
                lines: ['仿真时刻 · 参与者 · 灯色 · 接触'],
            }),
        ]),
    ]),
    edges: [
        edge('source.right', 'project.left', { horizontal: true }),
        edge('edits.left', 'project.right', { horizontal: true }),
        edge('project.bottom', 'build.top', { vertical: true }),
        edge('build.bottom:15%', 'display.top', { vertical: true }),
        edge('build.bottom', 'review.top', { vertical: true }),
        edge('build.bottom:85%', 'world.top', { vertical: true }),
    ],
});
