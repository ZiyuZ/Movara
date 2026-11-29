import { sequenceDiagram } from '../../lib/index.ts';

export default sequenceDiagram({
    out: { zh: 'docs/zh/figures/core/ego-jolt-sync.svg' },
    width: 1200,
    title: { zh: '双时钟同步时序：Jolt 主车物理、方向盘 FFB 与 Rust 核心' },
    participants: [
        { id: 'wheel', title: '罗技方向盘硬件', subtitle: 'DirectInput 8 (dinput8.dll)', tone: 'accent' },
        { id: 'godot', title: 'Godot 4 + Jolt 物理', subtitle: '60-120 Hz 物理子步', tone: 'container' },
        { id: 'gdext', title: 'movara-gdext', subtitle: 'CoordTransform', tone: 'primary' },
        { id: 'core', title: 'movara-core', subtitle: '20-50 Hz 逻辑步与 FFB', tone: 'primary' },
    ],
    items: [
        {
            kind: 'band',
            tone: 'accent',
            title: '高频物理循环（60-120 Hz）',
            items: [
                { kind: 'message', from: 'wheel', to: 'godot', label: '1. 读取方向盘转角、油门与刹车踏板', tone: 'accent' },
                { kind: 'action', participant: 'godot', title: 'Jolt 解算四轮悬挂与轮胎摩擦', tone: 'default', width: 224 },
                { kind: 'message', from: 'godot', to: 'wheel', label: '2. 经 DirectInput 下发回正力矩、阻尼与震动', tone: 'accent' },
            ],
        },
        {
            kind: 'band',
            tone: 'primary',
            title: '核心逻辑步边界（20-50 Hz）',
            items: [
                { kind: 'message', from: 'godot', to: 'gdext', label: '3. 提交主车 Y-up 位姿与速度' },
                { kind: 'message', from: 'gdext', to: 'core', label: '转为 Z-up 外部接管位姿' },
                {
                    kind: 'action',
                    participant: 'core',
                    title: '推进 NPC 车流与核心行人',
                    subtitle: '区间接触 · 违规判定 · 录制',
                    tone: 'default',
                    width: 220,
                },
                { kind: 'message', from: 'core', to: 'gdext', label: '4. 返回全场景快照与碰撞/重置事件', dashed: true },
                { kind: 'message', from: 'gdext', to: 'godot', label: '转为 Y-up 渲染快照', dashed: true },
                {
                    kind: 'action',
                    participant: 'godot',
                    title: '碰撞 / 重置 / 交还 AI 时重置 Jolt 刚体',
                    tone: 'accent',
                    width: 290,
                },
            ],
        },
    ],
});
