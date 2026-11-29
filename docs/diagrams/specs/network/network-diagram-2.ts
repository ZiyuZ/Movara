import { card, col, flowDiagram, group, row } from '../../lib/index.ts';

const objCard = { height: 54, align: 'left' as const, titleSize: 15, padX: 18 };
const refCard = { height: 68, align: 'left' as const, titleSize: 16, padX: 22 };

function refItem(id: string, left: string, right: string, desc: string, primary: boolean) {
    return card(id, {
        ...refCard,
        tone: primary ? 'primary' : 'default',
        titleSegments: [
            { text: left, color: '#177c79' },
            { text: '   →   ', color: '#177c79' },
            { text: right, color: '#243747' },
        ],
        lines: [desc],
    });
}

export default flowDiagram({
    out: { zh: 'docs/zh/figures/network/network-diagram-2.svg' },
    width: 1200,
    title: { zh: '运行时地图的概念对象与引用关系' },
    layout: row({ gap: 36, align: 'stretch' }, [
        group('map_objs', {
            width: 340,
            tone: 'container',
            title: 'Map · 地图身份与版本',
            child: col({ gap: 14 }, [
                card('o_surf', { ...objCard, tone: 'default', title: 'Surface · 承载表面' }),
                card('o_area', { ...objCard, tone: 'default', title: 'Area · 通行区域' }),
                card('o_sec', { ...objCard, tone: 'default', title: 'Section · 通行区段' }),
                card('o_curve', { ...objCard, tone: 'default', title: 'ReferenceCurve · 参考曲线' }),
                card('o_conn', { ...objCard, tone: 'default', title: 'Connection · 连接关系' }),
                card('o_rule', { ...objCard, tone: 'default', title: 'Rule · 交通规则' }),
                card('o_obs', { ...objCard, tone: 'default', title: 'StaticObstacle · 静态障碍' }),
            ]),
        }),
        group('map_refs', {
            width: 752,
            title: '主要引用方向（持有方 → 被引用对象）',
            child: col({ gap: 14 }, [
                refItem('r1', 'Area', 'Surface', '关联一个或多个承载表面片段', true),
                refItem('r2', 'Section', 'Area', '所属带状通行区域与有效范围', false),
                refItem('r3', 'Section', 'ReferenceCurve', '中心参考曲线与车道边界', true),
                refItem('r4', 'Connection', 'Area / Section', '起止连接端点及局部适用范围', false),
                refItem('r5', 'Connection', 'ReferenceCurve', '可选的连接参考几何曲线', true),
                refItem('r6', 'Rule', 'Area / Connection', '作用空间范围、对象与适用条件', false),
            ]),
        }),
    ]),
});
