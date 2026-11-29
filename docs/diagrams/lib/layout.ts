import { resolveText, type Lang, type LocalizedText, type Tone } from './theme.ts';
import { estimateTextWidth, wrapText } from './text.ts';

export interface Box {
    x: number;
    y: number;
    width: number;
    height: number;
}

export interface TitleSegment {
    text: LocalizedText;
    color?: string;
}

export interface CardNode {
    kind: 'card';
    id?: string;
    x?: number;
    y?: number;
    alignCenterWith?: string;
    width?: number;
    height?: number;
    tone?: Tone;
    fill?: string;
    stroke?: string;
    strokeWidth?: number;
    dashed?: boolean;
    radius?: number;
    badge?: LocalizedText;
    title?: LocalizedText;
    titleSegments?: TitleSegment[];
    titleSize?: number;
    titleColor?: string;
    lines?: (LocalizedText | { text: LocalizedText; color?: string; size?: number; mono?: boolean; weight?: number })[];
    align?: 'left' | 'center' | 'right';
    valign?: 'top' | 'center' | 'bottom';
    padX?: number;
    padY?: number;
}

export interface CustomSvgNode {
    kind: 'customSvg';
    id?: string;
    x?: number;
    y?: number;
    width: number;
    height: number;
    /** 接收放置后的 box，返回内部 SVG 片段（坐标系为局部 0..width, 0..height） */
    render: (box: Box, lang: Lang) => string;
}

export interface GroupNode {
    kind: 'group';
    id?: string;
    x?: number;
    y?: number;
    width?: number;
    height?: number;
    tone?: Tone;
    fill?: string;
    stroke?: string;
    strokeWidth?: number;
    dashed?: boolean;
    radius?: number;
    title?: LocalizedText;
    subtitle?: LocalizedText;
    headerRight?: LocalizedText;
    pad?: number;
    padTop?: number;
    child: LayoutNode;
}

export interface StackNode {
    kind: 'row' | 'col';
    id?: string;
    x?: number;
    y?: number;
    width?: number;
    height?: number;
    gap?: number;
    align?: 'start' | 'center' | 'end' | 'stretch';
    equalWidth?: boolean;
    equalHeight?: boolean;
    children: LayoutNode[];
}

export interface GridNode {
    kind: 'grid';
    id?: string;
    x?: number;
    y?: number;
    width?: number;
    columns: number;
    gapX?: number;
    gapY?: number;
    rowHeight?: number;
    children: LayoutNode[];
}

export interface SpacerNode {
    kind: 'spacer';
    width?: number;
    height?: number;
}

export type LayoutNode = CardNode | CustomSvgNode | GroupNode | StackNode | GridNode | SpacerNode;

export interface PlacedItem {
    node: CardNode | CustomSvgNode | GroupNode;
    box: Box;
}

function measureCard(node: CardNode, lang: Lang, givenWidth?: number): { width: number; height: number } {
    const padX = node.padX ?? 16;
    const padY = node.padY ?? 12;
    const titleSize = node.titleSize ?? 16;
    const titleStr = resolveText(node.title, lang);
    const badgeStr = resolveText(node.badge, lang);
    const rawLines = (node.lines ?? []).map((item) => {
        if (typeof item === 'string' || ('zh' in item && !('text' in item))) {
            return { text: resolveText(item as LocalizedText, lang), size: 13, mono: false };
        }
        const obj = item as { text: LocalizedText; size?: number; mono?: boolean };
        return { text: resolveText(obj.text, lang), size: obj.size ?? 13, mono: obj.mono ?? false };
    });

    let maxLineW = 0;
    if (badgeStr) maxLineW = Math.max(maxLineW, estimateTextWidth(badgeStr, 13));
    if (titleStr) maxLineW = Math.max(maxLineW, estimateTextWidth(titleStr, titleSize));
    for (const l of rawLines) {
        maxLineW = Math.max(maxLineW, estimateTextWidth(l.text, l.size, l.mono));
    }

    const width = node.width ?? givenWidth ?? Math.max(160, Math.ceil(maxLineW + padX * 2 + 8));
    if (node.height !== undefined) {
        return { width, height: node.height };
    }

    const innerW = Math.max(40, width - padX * 2);
    let totalH = 0;
    let count = 0;
    const addBlock = (text: string, size: number, mono = false) => {
        if (!text) return;
        const wrapped = wrapText(text, innerW, size, mono);
        for (let i = 0; i < wrapped.length; i++) {
            totalH += Math.round(size * 1.32);
            count++;
        }
    };
    addBlock(badgeStr, 13);
    addBlock(titleStr, titleSize);
    for (const l of rawLines) addBlock(l.text, l.size, l.mono);
    if (count > 1) totalH += (count - 1) * 6;

    return { width, height: Math.max(54, Math.ceil(totalH + padY * 2)) };
}

export function measureNode(node: LayoutNode, lang: Lang, givenWidth?: number): { width: number; height: number } {
    if (node.kind === 'spacer') {
        return { width: node.width ?? 0, height: node.height ?? 0 };
    }
    if (node.kind === 'customSvg') {
        return { width: node.width, height: node.height };
    }
    if (node.kind === 'customSvg') {
        const box: Box = { x: px, y: py, width: node.width, height: node.height };
        placed.push({ node, box });
        if (node.id) byId.set(node.id, box);
        return box;
    }

    if (node.kind === 'card') {
        return measureCard(node, lang, givenWidth);
    }
    if (node.kind === 'group') {
        const pad = node.pad ?? 20;
        const headerH = node.title ? (node.subtitle ? 64 : 42) : 0;
        const padTop = node.padTop ?? (pad + headerH);
        const w = node.width ?? givenWidth;
        const innerW = w !== undefined ? w - pad * 2 : undefined;
        const childSize = measureNode(node.child, lang, innerW);
        return {
            width: w ?? childSize.width + pad * 2,
            height: node.height ?? childSize.height + padTop + pad,
        };
    }
    if (node.kind === 'grid') {
        const gapX = node.gapX ?? 20;
        const gapY = node.gapY ?? 18;
        const cols = node.columns;
        const totalW = node.width ?? givenWidth ?? 1000;
        const cellW = (totalW - gapX * (cols - 1)) / cols;
        const rows = Math.ceil(node.children.length / cols);
        let totalH = 0;
        for (let r = 0; r < rows; r++) {
            let rowH = node.rowHeight ?? 0;
            if (!rowH) {
                for (let c = 0; c < cols; c++) {
                    const child = node.children[r * cols + c];
                    if (child) {
                        rowH = Math.max(rowH, measureNode(child, lang, cellW).height);
                    }
                }
            }
            totalH += rowH;
        }
        if (rows > 1) totalH += gapY * (rows - 1);
        return { width: totalW, height: totalH };
    }
    if (node.kind === 'row') {
        const gap = node.gap ?? 20;
        const n = node.children.length;
        const w = node.width ?? givenWidth;
        if (node.equalWidth && w !== undefined && n > 0) {
            const cellW = (w - gap * (n - 1)) / n;
            let maxH = 0;
            for (const c of node.children) {
                maxH = Math.max(maxH, measureNode(c, lang, cellW).height);
            }
            return { width: w, height: node.height ?? maxH };
        }
        const sizes = node.children.map((c) => measureNode(c, lang));
        const maxW = node.equalWidth ? Math.max(...sizes.map((s) => s.width), 0) : 0;
        const sumW = node.equalWidth
            ? maxW * n + gap * Math.max(0, n - 1)
            : sizes.reduce((a, s) => a + s.width, 0) + gap * Math.max(0, n - 1);
        const maxH = Math.max(...sizes.map((s) => s.height), 0);
        return { width: w ?? sumW, height: node.height ?? maxH };
    }
    // col
    const gap = node.gap ?? 18;
    const w = node.width ?? givenWidth;
    const sizes = node.children.map((c) => measureNode(c, lang, w));
    const maxW = Math.max(...sizes.map((s) => s.width), 0);
    const sumH = sizes.reduce((a, s) => a + s.height, 0) + gap * Math.max(0, node.children.length - 1);
    return { width: w ?? maxW, height: node.height ?? sumH };
}

export function placeNode(
    node: LayoutNode,
    x: number,
    y: number,
    lang: Lang,
    placed: PlacedItem[],
    byId: Map<string, Box>,
    givenWidth?: number,
    givenHeight?: number,
): Box {
    const px = node.kind !== 'spacer' && node.x !== undefined ? node.x : x;
    const py = node.kind !== 'spacer' && node.y !== undefined ? node.y : y;

    if (node.kind === 'spacer') {
        return { x: px, y: py, width: node.width ?? 0, height: node.height ?? 0 };
    }

    if (node.kind === 'customSvg') {
        const box: Box = { x: px, y: py, width: node.width, height: node.height };
        placed.push({ node, box });
        if (node.id) byId.set(node.id, box);
        return box;
    }

    if (node.kind === 'card') {
        const measured = measureCard(node, lang, givenWidth);
        const w = node.width ?? givenWidth ?? measured.width;
        const h = node.height ?? givenHeight ?? measured.height;
        let finalX = px;
        if (node.alignCenterWith) {
            const ref = byId.get(node.alignCenterWith);
            if (ref) {
                finalX = ref.x + (ref.width - w) / 2;
            }
        }
        const box: Box = {
            x: finalX,
            y: py,
            width: w,
            height: h,
        };
        placed.push({ node, box });
        if (node.id) byId.set(node.id, box);
        return box;
    }

    if (node.kind === 'group') {
        const pad = node.pad ?? 20;
        const headerH = node.title ? (node.subtitle ? 64 : 42) : 0;
        const padTop = node.padTop ?? (pad + headerH);
        const measured = measureNode(node, lang, givenWidth);
        const width = node.width ?? givenWidth ?? measured.width;
        const height = node.height ?? givenHeight ?? measured.height;
        const box: Box = { x: px, y: py, width, height };
        placed.push({ node, box });
        if (node.id) byId.set(node.id, box);
        const availH = height - padTop - pad;
        const childNatural = measureNode(node.child, lang, width - pad * 2);
        // 若容器被拉伸（如 row equalHeight），将多余垂直空间均匀居中，保持上下留白一致
        const extraY = Math.max(0, availH - childNatural.height);
        const childStartY = node.child.kind === 'col' && node.child.children.length > 1
            ? py + padTop
            : py + padTop + extraY / 2;
        const childGivenH = node.child.kind === 'col' && node.child.children.length > 1 && extraY > 0
            ? availH
            : undefined;
        placeNode(node.child, px + pad, childStartY, lang, placed, byId, width - pad * 2, childGivenH);
        return box;
    }

    if (node.kind === 'grid') {
        const gapX = node.gapX ?? 20;
        const gapY = node.gapY ?? 18;
        const cols = node.columns;
        const totalW = node.width ?? givenWidth ?? 1000;
        const cellW = (totalW - gapX * (cols - 1)) / cols;
        const rows = Math.ceil(node.children.length / cols);
        let curY = py;
        for (let r = 0; r < rows; r++) {
            let rowH = node.rowHeight ?? 0;
            if (!rowH) {
                for (let c = 0; c < cols; c++) {
                    const child = node.children[r * cols + c];
                    if (child) rowH = Math.max(rowH, measureNode(child, lang, cellW).height);
                }
            }
            for (let c = 0; c < cols; c++) {
                const child = node.children[r * cols + c];
                if (!child) continue;
                placeNode(child, px + c * (cellW + gapX), curY, lang, placed, byId, cellW, rowH);
            }
            curY += rowH + gapY;
        }
        const box: Box = { x: px, y: py, width: totalW, height: Math.max(0, curY - py - gapY) };
        if (node.id) byId.set(node.id, box);
        return box;
    }

    if (node.kind === 'row') {
        const gap = node.gap ?? 20;
        const n = node.children.length;
        const totalW = node.width ?? givenWidth;
        const childSizes = node.children.map((c) => {
            const cw = node.equalWidth && totalW !== undefined && n > 0
                ? (totalW - gap * (n - 1)) / n
                : undefined;
            return measureNode(c, lang, cw);
        });
        const maxH = node.height ?? givenHeight ?? Math.max(...childSizes.map((s) => s.height), 0);
        const eqW = node.equalWidth
            ? (totalW !== undefined && n > 0
                ? (totalW - gap * (n - 1)) / n
                : Math.max(...childSizes.map((s) => s.width), 0))
            : undefined;
        let curX = px;
        for (let i = 0; i < n; i++) {
            const child = node.children[i];
            const cw = eqW ?? childSizes[i].width;
            const ch = node.equalHeight || node.align === 'stretch' ? maxH : childSizes[i].height;
            const cy = node.align === 'center'
                ? py + (maxH - ch) / 2
                : node.align === 'end'
                    ? py + (maxH - ch)
                    : py;
            const placedBox = placeNode(child, curX, cy, lang, placed, byId, cw, ch);
            curX += placedBox.width + gap;
        }
        const box: Box = { x: px, y: py, width: totalW ?? Math.max(0, curX - px - gap), height: maxH };
        if (node.id) byId.set(node.id, box);
        return box;
    }

    // col
    const baseGap = node.gap ?? 18;
    const totalW = node.width ?? givenWidth ?? measureNode(node, lang).width;
    const childSizes = node.children.map((c) => {
        const stretchW = node.align === 'stretch' || node.align === undefined ? totalW : undefined;
        return measureNode(c, lang, stretchW);
    });
    const sumChildH = childSizes.reduce((acc, s) => acc + s.height, 0);
    const gap = givenHeight !== undefined && node.children.length > 1 && givenHeight > sumChildH + baseGap * (node.children.length - 1)
        ? (givenHeight - sumChildH) / (node.children.length - 1)
        : baseGap;
    let curY = py;
    for (let i = 0; i < node.children.length; i++) {
        const child = node.children[i];
        const stretchW = node.align === 'stretch' || node.align === undefined ? totalW : undefined;
        const sz = childSizes[i];
        const cx = node.align === 'center'
            ? px + (totalW - sz.width) / 2
            : node.align === 'end'
                ? px + (totalW - sz.width)
                : px;
        const placedBox = placeNode(child, cx, curY, lang, placed, byId, stretchW);
        curY += placedBox.height + gap;
    }
    const box: Box = { x: px, y: py, width: totalW, height: Math.max(0, curY - py - gap) };
    if (node.id) byId.set(node.id, box);
    return box;
}
