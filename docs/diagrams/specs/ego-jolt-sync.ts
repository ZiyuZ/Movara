import { sequenceDiagram } from '../lib/index.ts';

export default sequenceDiagram({
    out: { zh: 'docs/zh/core/figures/ego-jolt-sync.svg' },
    width: 1200,
    title: { zh: '双时钟同步时序：Jolt 主车物理、方向盘 FFB 与 Rust 核心' },
    subtitle: { zh: '高频物理子步保障驾驶手感与力反馈，核心逻辑步统一维护交通真值、接触与记录。' },
    participants: [
        { id: 'wheel', title: '罗技方向盘硬件', subtitle: 'DirectInput 8 (dinput8.dll)', tone: 'accent' },
        { id: 'godot', title: 'Godot 4 + Jolt 物理', subtitle: '60-120 Hz 物理子步与渲染', tone: 'container' },
        { id: 'gdext', title: 'movara-gdext', subtitle: 'CoordTransform 桥接', tone: 'primary' },
        { id: 'core', title: 'movara-core', subtitle: '20-50 Hz 逻辑步与 FFB', tone: 'primary' },
    ],
    items: [
        {
            kind: 'band',
            tone: 'accent',
            title: '高频循环（每 8-16 ms，60-120 Hz）：保障座舱流畅度与力反馈手感',
            items: [
                { kind: 'message', from: 'wheel', to: 'godot', label: '1. 读取方向盘转角、油门与刹车踏板', tone: 'accent' },
                { kind: 'action', participant: 'godot', title: 'Jolt 解算四轮悬挂与轮胎摩擦', tone: 'default', width: 224 },
                { kind: 'message', from: 'godot', to: 'wheel', label: '2. 经纯 Rust FFB 下发回正力矩、阻尼与路面震动', tone: 'accent' },
            ],
        },
        {
            kind: 'band',
            tone: 'primary',
            title: '逻辑步边界（每 20-50 ms，20-50 Hz）：核心统一裁决与状态提交',
            items: [
                { kind: 'message', from: 'godot', to: 'gdext', label: '3. 提交主车 Y-up 位姿与速度' },
                { kind: 'message', from: 'gdext', to: 'core', label: '转为 Z-up 外部接管位姿' },
                {
                    kind: 'action',
                    participant: 'core',
                    title: '推进 NPC 车流与核心行人',
                    subtitle: '执行区间接触、违规判定与录制',
                    tone: 'default',
                    width: 230,
                },
                { kind: 'message', from: 'core', to: 'gdext', label: '4. 返回全场景快照与碰撞/重置事件', dashed: true },
                { kind: 'message', from: 'gdext', to: 'godot', label: '转为 Y-up 渲染快照（NPC 插值展示）', dashed: true },
                {
                    kind: 'action',
                    participant: 'godot',
                    title: '收到碰撞/重置/交还 AI 时，同步重置 Jolt 刚体',
                    tone: 'accent',
                    width: 344,
                },
            ],
        },
    ],
    footerCard: {
        title: '强化学习与纯视觉展示模式切换',
        text: '无需人工驾驶时，关闭主车 Jolt 刚体物理，主车与 NPC 同样由 movara-core 运动学驱动，Godot 仅作为纯视觉替身渲染。',
    },
});
