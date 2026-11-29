import { sequenceDiagram } from '../../lib/index.ts';

export default sequenceDiagram({
    out: { zh: 'docs/zh/figures/network/network-diagram-4.svg' },
    width: 1200,
    title: { zh: '地图查询、规划与动作执行时序' },
    participants: [
        { id: 'query', title: '地图 / 环境查询', tone: 'primaryStrong' },
        { id: 'plan', title: '规划工具', tone: 'primaryStrong' },
        { id: 'policy', title: 'Agent 策略', tone: 'container' },
        { id: 'motion', title: '运动执行', tone: 'primaryStrong' },
        { id: 'world', title: 'World', tone: 'primaryStrong' },
    ],
    items: [
        { kind: 'message', from: 'world', to: 'policy', label: '1. 固定版本的允许观测与状态' },
        { kind: 'message', from: 'policy', to: 'query', label: '2. 位置、轮廓及查询范围' },
        { kind: 'message', from: 'query', to: 'policy', label: '3. 表面、投影、边界、连接与规则', dashed: true },
        { kind: 'message', from: 'policy', to: 'plan', label: '4. 起终点、能力、约束与代价' },
        { kind: 'message', from: 'plan', to: 'policy', label: '5. 候选路径或未找到路径', dashed: true },
        { kind: 'action', participant: 'policy', title: '选择、微调或采用自有策略', tone: 'accent', width: 220 },
        { kind: 'message', from: 'policy', to: 'motion', label: '6. 当前区间的动作' },
        { kind: 'message', from: 'motion', to: 'world', label: '7. 实际运动与接触结果' },
    ],
});
