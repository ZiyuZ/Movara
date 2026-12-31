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
    ['20a · 大学方向', '20a · Towards Diepenbeek'],
    ['20a · 进城往火车站', '20a · Towards the railway station'],
    ['2 · 广场回转', '2 · Dusartplein turnaround'],
    ['R70 · 小环线', 'R70 · Along the inner ring'],
    ['Maastrichtersteenweg · 转入环线', 'From Maastrichtersteenweg to the R70'],
    ['N702 · 出城', 'N702 · Out of the centre'],
    ['N702 · 进城', 'N702 · Into the centre'],
    ['样段终点', 'End of preview'],
])

const viewpoints = new Map([
    ['Dusartplein · 站房和外檐', 'Dusartplein · Shelter and canopy'],
    ['候车室 · 无靠背长凳', 'Waiting room · Backless benches'],
    ['前门上车', 'Front door boarding'],
    ['R70 · 进站', 'R70 · Station approach'],
    ['公交岛 · 发车', 'Island platform · Departure'],
    ['广场和站区', 'The square and the station'],
    ['广场看站房', 'Shelter from the square'],
    ['老兵营门楼', 'Old barracks gatehouse'],
    ['露天咖啡座', 'Café terraces'],
    ['N702 · 大学方向', 'N702 · Towards the university'],
    ['Martelarenlaan · 旧监狱', 'Martelarenlaan · Former prison'],
    ['新校楼', 'New university building'],
    ['枢纽俯视', 'Station from above'],
])

export function viewpointTitle(name: string) {
    return i18n.language === 'zh' ? name : viewpoints.get(name) ?? name
}

export function planTitle(name: string) {
    return i18n.language === 'zh' ? name : examples.get(name) ?? name
}
