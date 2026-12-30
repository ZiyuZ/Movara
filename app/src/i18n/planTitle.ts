import { i18n } from './index'

// Keep project data, route lookups and experiment identifiers in the source language.
const examples = new Map([
    ['前车急刹 · 反应 0.4 s', 'Hard braking · 0.4 s reaction'],
    ['前车急刹 · 反应 1.6 s', 'Hard braking · 1.6 s reaction'],
    ['连续追尾', 'Chain collision'],
    ['左侧切入急刹', 'Cut-in from the left and hard braking'],
    ['行人从右侧横穿', 'Pedestrian crossing from the right'],
    ['骑行者从右侧横穿', 'Cyclist crossing from the right'],
    ['无遮挡横穿', 'Crossing in clear view'],
    ['停靠车辆遮挡横穿', 'Crossing behind a parked vehicle'],
    ['雨夜遗撒物', 'Road debris on a rainy night'],
    ['高峰混行', 'Mixed traffic at rush hour'],
    ['同密度单列骑行', 'Single-file cycling at the same density'],
])

export function planTitle(name: string) {
    return i18n.language === 'zh' ? name : examples.get(name) ?? name
}
