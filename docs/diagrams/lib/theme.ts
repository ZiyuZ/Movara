export type Lang = 'zh' | 'en';
export type LocalizedText = string | { zh: string; en?: string };
export type Tone = 'default' | 'primary' | 'primaryStrong' | 'accent' | 'muted' | 'container';

export interface ToneStyle {
    fill: string;
    stroke: string;
    strokeWidth: number;
    titleColor: string;
    textColor: string;
}

export const THEME = {
    canvasFill: '#f8fafc',
    canvasRadius: 16,
    fontFamily: 'Microsoft YaHei, Noto Sans CJK SC, Segoe UI, sans-serif',
    monoFont: 'Consolas, SFMono-Regular, Liberation Mono, monospace',
    titleColor: '#243747',
    subtitleColor: '#607585',
    groupTitleColor: '#607585',
    edgeLabelColor: '#607585',
    arrowPrimary: '#177c79',
    arrowAccent: '#93661f',
    arrowMuted: '#607585',
    lifelineStroke: '#c5d5dc',
    tones: {
        default: {
            fill: '#ffffff',
            stroke: '#d2dde3',
            strokeWidth: 1.2,
            titleColor: '#243747',
            textColor: '#607585',
        },
        primary: {
            fill: '#e8f2f1',
            stroke: '#b5d6d3',
            strokeWidth: 1.2,
            titleColor: '#243747',
            textColor: '#607585',
        },
        primaryStrong: {
            fill: '#e8f2f1',
            stroke: '#177c79',
            strokeWidth: 1.4,
            titleColor: '#243747',
            textColor: '#607585',
        },
        accent: {
            fill: '#faf4e8',
            stroke: '#e2d2b6',
            strokeWidth: 1.3,
            titleColor: '#93661f',
            textColor: '#607585',
        },
        muted: {
            fill: '#f8fafc',
            stroke: '#d2dde3',
            strokeWidth: 1.2,
            titleColor: '#243747',
            textColor: '#607585',
        },
        container: {
            fill: '#ffffff',
            stroke: '#177c79',
            strokeWidth: 1.8,
            titleColor: '#177c79',
            textColor: '#607585',
        },
    } satisfies Record<Tone, ToneStyle>,
};

export function resolveText(input: LocalizedText | undefined, lang: Lang): string {
    if (!input) return '';
    if (typeof input === 'string') return input;
    return (lang === 'en' ? input.en : input.zh) ?? input.zh;
}
