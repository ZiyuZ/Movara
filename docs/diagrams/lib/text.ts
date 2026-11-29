export function escapeXml(text: string): string {
    return text
        .replaceAll('&', '&amp;')
        .replaceAll('<', '&lt;')
        .replaceAll('>', '&gt;')
        .replaceAll('"', '&quot;');
}

export function estimateTextWidth(text: string, fontSize: number, mono = false): number {
    let width = 0;
    for (const ch of text) {
        const code = ch.codePointAt(0) ?? 0;
        if (code >= 0x2e80) {
            width += fontSize * 1.04;
        } else if (ch === ' ') {
            width += fontSize * (mono ? 0.6 : 0.34);
        } else {
            width += fontSize * (mono ? 0.62 : 0.6);
        }
    }
    return width;
}

export function wrapText(text: string, maxWidth: number, fontSize: number, mono = false): string[] {
    if (maxWidth <= 0 || estimateTextWidth(text, fontSize, mono) <= maxWidth) {
        return [text];
    }
    const lines: string[] = [];
    let current = '';
    for (const ch of text) {
        const next = current + ch;
        if (current.length > 0 && estimateTextWidth(next, fontSize, mono) > maxWidth) {
            lines.push(current.trimEnd());
            current = ch === ' ' ? '' : ch;
        } else {
            current = next;
        }
    }
    if (current.trim().length > 0) {
        lines.push(current.trimEnd());
    }
    return lines;
}

export interface TextLineSpec {
    text: string;
    segments?: { text: string; color: string }[];
    fontSize: number;
    fontWeight?: number;
    color: string;
    mono?: boolean;
    lineHeight?: number;
}

/**
 * 在指定矩形区域内做精确的视觉居中/左对齐多行文本排版。
 * 通过统一计算文本块总高度并加基线视觉修正（+0.35 * fontSize），避免 SVG 基线偏移。
 */
export function renderTextBlock(
    box: { x: number; y: number; width: number; height: number },
    lines: TextLineSpec[],
    opts: {
        align?: 'left' | 'center' | 'right';
        valign?: 'top' | 'center' | 'bottom';
        padX?: number;
        padY?: number;
        gap?: number;
        fontFamily: string;
        monoFont: string;
    },
): { svg: string[]; overflows: string[] } {
    const align = opts.align ?? 'center';
    const valign = opts.valign ?? 'center';
    const padX = opts.padX ?? 16;
    const padY = opts.padY ?? 12;
    const gap = opts.gap ?? 6;
    const maxW = Math.max(20, box.width - padX * 2);

    const expanded: TextLineSpec[] = [];
    for (const line of lines) {
        if (line.segments && line.segments.length > 0) {
            const joined = line.segments.map((s) => s.text).join('');
            expanded.push({ ...line, text: joined });
            continue;
        }
        if (!line.text) continue;
        const wrapped = wrapText(line.text, maxW, line.fontSize, line.mono);
        for (const w of wrapped) {
            expanded.push({ ...line, text: w });
        }
    }
    if (expanded.length === 0) return { svg: [], overflows: [] };

    const heights = expanded.map((l) => l.lineHeight ?? Math.round(l.fontSize * 1.32));
    const totalH = heights.reduce((acc, h) => acc + h, 0) + gap * (expanded.length - 1);

    let cursorY: number;
    if (valign === 'top') {
        cursorY = box.y + padY;
    } else if (valign === 'bottom') {
        cursorY = box.y + box.height - padY - totalH;
    } else {
        cursorY = box.y + (box.height - totalH) / 2;
    }

    const anchor = align === 'center' ? 'middle' : align === 'right' ? 'end' : 'start';
    const textX = align === 'center'
        ? box.x + box.width / 2
        : align === 'right'
            ? box.x + box.width - padX
            : box.x + padX;

    const svg: string[] = [];
    const overflows: string[] = [];

    if (totalH > box.height - 6) {
        overflows.push(`垂直溢出: 内容高 ${Math.round(totalH)}px > 盒高 ${Math.round(box.height)}px (${expanded[0].text})`);
    }

    for (let i = 0; i < expanded.length; i++) {
        const l = expanded[i];
        const h = heights[i];
        const centerY = cursorY + h / 2;
        const baselineY = Number((centerY + l.fontSize * 0.35).toFixed(1));
        const estW = estimateTextWidth(l.text, l.fontSize, l.mono);
        if (estW > maxW + 4) {
            overflows.push(`水平溢出: "${l.text}" (${Math.round(estW)}px > ${Math.round(maxW)}px)`);
        }
        const fontAttr = l.mono ? ` font-family="${opts.monoFont}"` : '';
        const weightAttr = l.fontWeight ? ` font-weight="${l.fontWeight}"` : '';
        const inner = l.segments && l.segments.length > 0
            ? l.segments.map((s) => `<tspan fill="${s.color}">${escapeXml(s.text)}</tspan>`).join('')
            : escapeXml(l.text);
        svg.push(
            `<text x="${Number(textX.toFixed(1))}" y="${baselineY}" font-size="${l.fontSize}" fill="${l.color}" text-anchor="${anchor}"${weightAttr}${fontAttr}>${inner}</text>`,
        );
        cursorY += h + gap;
    }

    return { svg, overflows };
}
