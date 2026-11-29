import { THEME, resolveText, type Lang, type LocalizedText, type Tone } from './theme.ts';
import { escapeXml, renderTextBlock, type TextLineSpec } from './text.ts';
import { measureNode, placeNode, type Box, type LayoutNode, type PlacedItem } from './layout.ts';

export type AnchorSide = 'top' | 'bottom' | 'left' | 'right';

export interface EdgeSpec {
    from: string; // e.g. "core.bottom" or "core.right:35%"
    to: string;
    label?: LocalizedText;
    labelOffset?: { dx?: number; dy?: number };
    tone?: 'primary' | 'accent' | 'muted';
    dashed?: boolean;
    routing?: 'straight' | 'ortho';
    horizontal?: boolean;
    vertical?: boolean;
    outOffset?: number;
    viaX?: number;
    viaY?: number;
}

export interface TimelineSpec {
    ticks: { xPct: number; label: LocalizedText; align?: 'start' | 'middle' | 'end' }[];
}

export interface FlowDiagramSpec {
    kind: 'flow';
    out: { zh: string; en?: string };
    width?: number;
    pad?: number;
    title: LocalizedText;
    subtitle?: LocalizedText;
    timeline?: TimelineSpec;
    layout: LayoutNode;
    edges?: EdgeSpec[];
    footer?: LocalizedText;
}

export interface SequenceParticipant {
    id: string;
    title: LocalizedText;
    subtitle?: LocalizedText;
    tone?: Tone;
    width?: number;
}

export type SequenceItem =
    | {
        kind: 'band';
        title: LocalizedText;
        tone?: 'primary' | 'accent';
        items: SequenceItem[];
    }
    | {
        kind: 'message';
        from: string;
        to: string;
        label: LocalizedText;
        tone?: 'primary' | 'accent' | 'muted';
        dashed?: boolean;
    }
    | {
        kind: 'action';
        participant: string;
        title: LocalizedText;
        subtitle?: LocalizedText;
        tone?: Tone;
        width?: number;
    };

export interface SequenceDiagramSpec {
    kind: 'sequence';
    out: { zh: string; en?: string };
    width?: number;
    title: LocalizedText;
    subtitle?: LocalizedText;
    participants: SequenceParticipant[];
    items: SequenceItem[];
    footerCard?: { title: LocalizedText; text: LocalizedText };
}

export type DiagramSpec = FlowDiagramSpec | SequenceDiagramSpec;

function parseAnchor(ref: string, byId: Map<string, Box>): { x: number; y: number; side: AnchorSide } {
    const [id, sideRaw = 'right'] = ref.split('.');
    const box = byId.get(id);
    if (!box) {
        throw new Error(`找不到连线节点 ID: "${id}"（引用: "${ref}"）`);
    }
    const [sideName, pctRaw] = sideRaw.split(':');
    const side = sideName as AnchorSide;
    const ratio = pctRaw ? parseFloat(pctRaw) / 100 : 0.5;
    if (side === 'top') return { x: box.x + box.width * ratio, y: box.y, side };
    if (side === 'bottom') return { x: box.x + box.width * ratio, y: box.y + box.height, side };
    if (side === 'left') return { x: box.x, y: box.y + box.height * ratio, side };
    return { x: box.x + box.width, y: box.y + box.height * ratio, side };
}

function renderEdge(edge: EdgeSpec, byId: Map<string, Box>, lang: Lang): string[] {
    const a = parseAnchor(edge.from, byId);
    const b = parseAnchor(edge.to, byId);
    if (edge.horizontal) {
        b.y = a.y;
    }
    if (edge.vertical) {
        b.x = a.x;
    }
    // 终点向目标边框外侧回退 2px，避免箭头尖端刺入包围框
    const tipInset = 2;
    if (b.side === 'left') b.x -= tipInset;
    else if (b.side === 'right') b.x += tipInset;
    else if (b.side === 'top') b.y -= tipInset;
    else if (b.side === 'bottom') b.y += tipInset;

    const color = edge.tone === 'accent'
        ? THEME.arrowAccent
        : edge.tone === 'muted'
            ? THEME.arrowMuted
            : THEME.arrowPrimary;
    const marker = edge.tone === 'accent' ? 'url(#gold)' : 'url(#arr)';
    const dash = edge.dashed ? ' stroke-dasharray="6 4"' : '';

    // 约束正交折线最后一段入线段最小长度，防止拐角紧贴箭头三角形
    const minEndSeg = 26;
    const rawPts: [number, number][] = [[a.x, a.y]];
    let midX = (a.x + b.x) / 2;
    let midY = (a.y + b.y) / 2;

    if (edge.routing === 'ortho' || edge.viaX !== undefined || edge.viaY !== undefined) {
        if (edge.viaX !== undefined) {
            let vx = edge.viaX;
            if (b.side === 'left' && b.x - vx < minEndSeg) vx = b.x - minEndSeg;
            if (b.side === 'right' && vx - b.x < minEndSeg) vx = b.x + minEndSeg;
            rawPts.push([vx, a.y], [vx, b.y], [b.x, b.y]);
            midX = vx;
            midY = (a.y + b.y) / 2;
        } else if (edge.viaY !== undefined) {
            let vy = edge.viaY;
            if (b.side === 'top' && b.y - vy < minEndSeg) vy = b.y - minEndSeg;
            if (b.side === 'bottom' && vy - b.y < minEndSeg) vy = b.y + minEndSeg;
            if (edge.outOffset) {
                const sx = a.side === 'right' ? a.x + edge.outOffset : a.side === 'left' ? a.x - edge.outOffset : a.x;
                rawPts.push([sx, a.y], [sx, vy], [b.x, vy], [b.x, b.y]);
                midX = (sx + b.x) / 2;
                midY = vy;
            } else {
                rawPts.push([a.x, vy], [b.x, vy], [b.x, b.y]);
                midX = (a.x + b.x) / 2;
                midY = vy;
            }
        } else if ((a.side === 'left' || a.side === 'right') && (b.side === 'left' || b.side === 'right')) {
            let mx = (a.x + b.x) / 2;
            if (b.side === 'left' && b.x - mx < minEndSeg) mx = b.x - minEndSeg;
            if (b.side === 'right' && mx - b.x < minEndSeg) mx = b.x + minEndSeg;
            rawPts.push([mx, a.y], [mx, b.y], [b.x, b.y]);
            midX = mx;
        } else {
            let my = (a.y + b.y) / 2;
            if (b.side === 'top' && b.y - my < minEndSeg) my = b.y - minEndSeg;
            if (b.side === 'bottom' && my - b.y < minEndSeg) my = b.y + minEndSeg;
            rawPts.push([a.x, my], [b.x, my], [b.x, b.y]);
            midY = my;
        }
    } else {
        rawPts.push([b.x, b.y]);
    }

    // 去除相邻重合点，避免零长度末端导致 SVG 箭头方向退化或反向
    const pts: [number, number][] = [];
    for (const p of rawPts) {
        const prev = pts[pts.length - 1];
        if (!prev || Math.hypot(p[0] - prev[0], p[1] - prev[1]) > 0.5) {
            pts.push(p);
        }
    }

    const d = pts
        .map((p, idx) => `${idx === 0 ? 'M' : 'L'}${Number(p[0].toFixed(1))} ${Number(p[1].toFixed(1))}`)
        .join(' ');

    const out = [
        `<path d="${d}" fill="none" stroke="${color}" stroke-width="2" stroke-linecap="butt" stroke-linejoin="round"${dash} marker-end="${marker}"/>`,
    ];

    const label = resolveText(edge.label, lang);
    if (label) {
        const lx = midX + (edge.labelOffset?.dx ?? 0);
        const ly = midY + (edge.labelOffset?.dy ?? -10);
        out.push(
            `<text x="${Number(lx.toFixed(1))}" y="${Number(ly.toFixed(1))}" font-size="14.5" fill="${THEME.edgeLabelColor}" text-anchor="middle">${escapeXml(label)}</text>`,
        );
    }
    return out;
}

function renderFlowDiagram(spec: FlowDiagramSpec, lang: Lang): { svg: string; overflows: string[] } {
    const pad = spec.pad ?? 36;
    const width = spec.width ?? 1200;
    const contentW = width - pad * 2;
    const titleStr = resolveText(spec.title, lang);
    const subtitleStr = resolveText(spec.subtitle, lang);
    const footerStr = resolveText(spec.footer, lang);

    let topY = subtitleStr ? 104 : 80;
    const timelineElements: string[] = [];
    if (spec.timeline) {
        const axisY = topY + 38;
        const axisLeft = pad + 26;
        const axisRight = width - pad - 26;
        timelineElements.push(
            `<path d="M${axisLeft} ${axisY} L${axisRight} ${axisY}" fill="none" stroke="${THEME.lifelineStroke}" stroke-width="3.5" stroke-linecap="round"/>`,
            `<path d="M${axisLeft} ${axisY} L${axisRight} ${axisY}" fill="none" stroke="${THEME.arrowPrimary}" stroke-width="1.8" marker-end="url(#arr)"/>`,
        );
        for (const tick of spec.timeline.ticks) {
            const tx = axisLeft + (axisRight - axisLeft) * tick.xPct;
            const lbl = resolveText(tick.label, lang);
            const anchor = tick.align ?? 'middle';
            timelineElements.push(
                `<circle cx="${Number(tx.toFixed(1))}" cy="${axisY}" r="7" fill="${THEME.arrowPrimary}"/>`,
                `<text x="${Number(tx.toFixed(1))}" y="${axisY - 18}" font-size="16" fill="${THEME.arrowPrimary}" text-anchor="${anchor}" font-weight="600">${escapeXml(lbl)}</text>`,
            );
        }
        topY = axisY + 34;
    }

    const placed: PlacedItem[] = [];
    const byId = new Map<string, Box>();

    const rootBox = placeNode(spec.layout, pad, topY, lang, placed, byId, contentW);
    const footerH = footerStr ? 56 : 0;
    const height = Math.ceil(rootBox.y + rootBox.height + pad + footerH);

    const elements: string[] = [...timelineElements];
    const overflows: string[] = [];

    for (const item of placed) {
        const { node, box } = item;
        if (node.kind === 'customSvg') {
            elements.push(
                `<g transform="translate(${Number(box.x.toFixed(1))} ${Number(box.y.toFixed(1))})">${node.render(box, lang)}</g>`,
            );
            continue;
        }
        const tone = THEME.tones[node.tone ?? (node.kind === 'group' ? 'default' : 'default')];
        const fill = node.fill ?? tone.fill;
        const stroke = node.stroke ?? tone.stroke;
        const sw = node.strokeWidth ?? tone.strokeWidth;
        const rx = node.radius ?? (node.kind === 'group' ? 14 : 10);
        const dash = node.dashed ? ' stroke-dasharray="6 4"' : '';

        elements.push(
            `<rect x="${Number(box.x.toFixed(1))}" y="${Number(box.y.toFixed(1))}" width="${Number(box.width.toFixed(1))}" height="${Number(box.height.toFixed(1))}" rx="${rx}" fill="${fill}" stroke="${stroke}" stroke-width="${sw}"${dash}/>`,
        );

        if (node.kind === 'group') {
            const gTitle = resolveText(node.title, lang);
            const gSub = resolveText(node.subtitle, lang);
            const gRight = resolveText(node.headerRight, lang);
            const gTitleColor = node.tone === 'container' ? tone.titleColor : THEME.groupTitleColor;
            if (gTitle) {
                elements.push(
                    `<text x="${Number((box.x + 20).toFixed(1))}" y="${Number((box.y + 32).toFixed(1))}" font-size="16.5" fill="${gTitleColor}" text-anchor="start" font-weight="600">${escapeXml(gTitle)}</text>`,
                );
            }
            if (gRight) {
                elements.push(
                    `<text x="${Number((box.x + box.width - 20).toFixed(1))}" y="${Number((box.y + 32).toFixed(1))}" font-size="13" fill="${THEME.subtitleColor}" text-anchor="end">${escapeXml(gRight)}</text>`,
                );
            }
            if (gSub) {
                elements.push(
                    `<text x="${Number((box.x + 20).toFixed(1))}" y="${Number((box.y + 54).toFixed(1))}" font-size="13" fill="${THEME.subtitleColor}" text-anchor="start">${escapeXml(gSub)}</text>`,
                );
            }
        } else {
            const lines: TextLineSpec[] = [];
            const badge = resolveText(node.badge, lang);
            const title = resolveText(node.title, lang);
            if (badge) {
                lines.push({ text: badge, fontSize: 13, fontWeight: 600, color: tone.titleColor });
            }
            if (node.titleSegments && node.titleSegments.length > 0) {
                const segs = node.titleSegments.map((s) => ({
                    text: resolveText(s.text, lang),
                    color: s.color ?? node.titleColor ?? tone.titleColor,
                }));
                lines.push({
                    text: segs.map((s) => s.text).join(''),
                    segments: segs,
                    fontSize: node.titleSize ?? 16,
                    fontWeight: 600,
                    color: node.titleColor ?? tone.titleColor,
                });
            } else if (title) {
                lines.push({
                    text: title,
                    fontSize: node.titleSize ?? 16,
                    fontWeight: 600,
                    color: node.titleColor ?? tone.titleColor,
                });
            }
            for (const raw of node.lines ?? []) {
                if (typeof raw === 'string' || ('zh' in raw && !('text' in raw))) {
                    lines.push({
                        text: resolveText(raw as LocalizedText, lang),
                        fontSize: 13,
                        color: tone.textColor,
                    });
                } else {
                    const obj = raw as { text: LocalizedText; color?: string; size?: number; mono?: boolean; weight?: number };
                    lines.push({
                        text: resolveText(obj.text, lang),
                        fontSize: obj.size ?? 13,
                        fontWeight: obj.weight,
                        color: obj.color ?? tone.textColor,
                        mono: obj.mono,
                    });
                }
            }
            const res = renderTextBlock(box, lines, {
                align: node.align ?? 'center',
                valign: node.valign ?? 'center',
                padX: node.padX ?? 16,
                padY: node.padY ?? 12,
                fontFamily: THEME.fontFamily,
                monoFont: THEME.monoFont,
            });
            elements.push(...res.svg);
            overflows.push(...res.overflows);
        }
    }

    for (const edge of spec.edges ?? []) {
        elements.push(...renderEdge(edge, byId, lang));
    }

    if (footerStr) {
        elements.push(
            `<text x="${width / 2}" y="${height - 22}" font-size="14" fill="${THEME.subtitleColor}" text-anchor="middle">${escapeXml(footerStr)}</text>`,
        );
    }

    return {
        svg: wrapSvgDocument(width, height, titleStr, subtitleStr, elements),
        overflows,
    };
}

function renderSequenceDiagram(spec: SequenceDiagramSpec, lang: Lang): { svg: string; overflows: string[] } {
    const width = spec.width ?? 1200;
    const padX = 44;
    const titleStr = resolveText(spec.title, lang);
    const subtitleStr = resolveText(spec.subtitle, lang);
    const n = spec.participants.length;
    const colSpan = (width - padX * 2) / n;

    const centers = new Map<string, number>();
    const elements: string[] = [];
    const overflows: string[] = [];

    const headerY = 100;
    const headerH = 58;

    // 预计算参与方中心 X
    spec.participants.forEach((p, idx) => {
        const cx = padX + colSpan * (idx + 0.5);
        centers.set(p.id, cx);
    });

    // 先渲染步骤，确定生命线总高度
    let curY = headerY + headerH + 22;
    const bodyElements: string[] = [];

    const renderSeqItems = (items: SequenceItem[]) => {
        for (const item of items) {
            if (item.kind === 'band') {
                const bandTop = curY;
                const bTitle = resolveText(item.title, lang);
                curY += 34;
                const innerStart = bodyElements.length;
                renderSeqItems(item.items);
                curY += 10;
                const bandH = curY - bandTop;
                const isAccent = item.tone === 'accent';
                const fill = isAccent ? 'rgba(250,244,232,0.42)' : 'rgba(232,242,241,0.38)';
                const stroke = isAccent ? '#e2d2b6' : '#b5d6d3';
                const titleColor = isAccent ? THEME.arrowAccent : THEME.arrowPrimary;
                const bandSvg = [
                    `<rect x="30" y="${bandTop}" width="${width - 60}" height="${bandH}" rx="12" fill="${fill}" stroke="${stroke}"/>`,
                    `<text x="48" y="${bandTop + 24}" font-size="14" fill="${titleColor}" text-anchor="start" font-weight="600">${escapeXml(bTitle)}</text>`,
                ];
                bodyElements.splice(innerStart, 0, ...bandSvg);
                curY += 16;
            } else if (item.kind === 'message') {
                const x1 = centers.get(item.from);
                const x2 = centers.get(item.to);
                if (x1 === undefined || x2 === undefined) {
                    throw new Error(`时序图找不到参与者: ${item.from} -> ${item.to}`);
                }
                const y = curY + 18;
                const color = item.tone === 'accent'
                    ? THEME.arrowAccent
                    : item.tone === 'muted'
                        ? THEME.arrowMuted
                        : THEME.arrowPrimary;
                const marker = item.tone === 'accent' ? 'url(#gold)' : 'url(#arr)';
                const dash = item.dashed ? ' stroke-dasharray="6 4"' : '';
                const dir = x2 > x1 ? 1 : -1;
                bodyElements.push(
                    `<path d="M${x1} ${y} L${x2 - dir * 6} ${y}" fill="none" stroke="${color}" stroke-width="2" marker-end="${marker}"${dash}/>`,
                );
                const lbl = resolveText(item.label, lang);
                bodyElements.push(
                    `<text x="${(x1 + x2) / 2}" y="${y - 9}" font-size="13" fill="${THEME.titleColor}" text-anchor="middle">${escapeXml(lbl)}</text>`,
                );
                curY += 40;
            } else if (item.kind === 'action') {
                const cx = centers.get(item.participant);
                if (cx === undefined) {
                    throw new Error(`时序图找不到参与者: ${item.participant}`);
                }
                const aw = item.width ?? 220;
                const aSub = resolveText(item.subtitle, lang);
                const ah = aSub ? 52 : 34;
                const box: Box = { x: cx - aw / 2, y: curY, width: aw, height: ah };
                const tone = THEME.tones[item.tone ?? 'default'];
                bodyElements.push(
                    `<rect x="${box.x}" y="${box.y}" width="${box.width}" height="${box.height}" rx="8" fill="${tone.fill}" stroke="${tone.stroke}" stroke-width="${tone.strokeWidth}"/>`,
                );
                const lines: TextLineSpec[] = [
                    { text: resolveText(item.title, lang), fontSize: 13, fontWeight: 600, color: tone.titleColor },
                ];
                if (aSub) {
                    lines.push({ text: aSub, fontSize: 12, color: tone.textColor });
                }
                const res = renderTextBlock(box, lines, {
                    align: 'center',
                    valign: 'center',
                    padX: 12,
                    padY: 6,
                    gap: 4,
                    fontFamily: THEME.fontFamily,
                    monoFont: THEME.monoFont,
                });
                bodyElements.push(...res.svg);
                overflows.push(...res.overflows);
                curY += ah + 14;
            }
        }
    };

    renderSeqItems(spec.items);
    const lifelineEndY = curY + 6;

    // 绘制生命线（位于底层）
    for (const p of spec.participants) {
        const cx = centers.get(p.id)!;
        elements.push(
            `<path d="M${cx} ${headerY + headerH} L${cx} ${lifelineEndY}" stroke="${THEME.lifelineStroke}" stroke-width="2" stroke-dasharray="6 5"/>`,
        );
    }

    // 绘制参与方表头
    for (const p of spec.participants) {
        const cx = centers.get(p.id)!;
        const pw = p.width ?? Math.min(240, colSpan - 28);
        const box: Box = { x: cx - pw / 2, y: headerY, width: pw, height: headerH };
        const tone = THEME.tones[p.tone ?? 'primary'];
        elements.push(
            `<rect x="${box.x}" y="${box.y}" width="${box.width}" height="${box.height}" rx="10" fill="${tone.fill}" stroke="${tone.stroke}" stroke-width="${tone.strokeWidth}"/>`,
        );
        const lines: TextLineSpec[] = [
            { text: resolveText(p.title, lang), fontSize: 16, fontWeight: 600, color: tone.titleColor },
        ];
        const pSub = resolveText(p.subtitle, lang);
        if (pSub) lines.push({ text: pSub, fontSize: 12, color: tone.textColor });
        const res = renderTextBlock(box, lines, {
            align: 'center',
            valign: 'center',
            padX: 10,
            padY: 6,
            gap: 3,
            fontFamily: THEME.fontFamily,
            monoFont: THEME.monoFont,
        });
        elements.push(...res.svg);
        overflows.push(...res.overflows);
    }

    elements.push(...bodyElements);

    let totalH = lifelineEndY + 30;
    if (spec.footerCard) {
        const fBox: Box = { x: 44, y: lifelineEndY + 18, width: width - 88, height: 74 };
        elements.push(
            `<rect x="${fBox.x}" y="${fBox.y}" width="${fBox.width}" height="${fBox.height}" rx="10" fill="#ffffff" stroke="#d2dde3"/>`,
        );
        const res = renderTextBlock(
            fBox,
            [
                { text: resolveText(spec.footerCard.title, lang), fontSize: 15, fontWeight: 600, color: THEME.titleColor },
                { text: resolveText(spec.footerCard.text, lang), fontSize: 13.5, color: THEME.subtitleColor },
            ],
            {
                align: 'left',
                valign: 'center',
                padX: 22,
                padY: 10,
                gap: 6,
                fontFamily: THEME.fontFamily,
                monoFont: THEME.monoFont,
            },
        );
        elements.push(...res.svg);
        overflows.push(...res.overflows);
        totalH = fBox.y + fBox.height + 28;
    }

    return {
        svg: wrapSvgDocument(width, Math.ceil(totalH), titleStr, subtitleStr, elements),
        overflows,
    };
}

function wrapSvgDocument(
    width: number,
    height: number,
    title: string,
    subtitle: string,
    body: string[],
): string {
    const header = [
        `<text x="36" y="42" font-size="22" fill="${THEME.titleColor}" text-anchor="start" font-weight="600">${escapeXml(title)}</text>`,
    ];
    if (subtitle) {
        header.push(
            `<text x="36" y="70" font-size="15" fill="${THEME.subtitleColor}" text-anchor="start">${escapeXml(subtitle)}</text>`,
        );
    }
    return [
        `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}" role="img" aria-labelledby="title desc">`,
        `<title id="title">${escapeXml(title)}</title>`,
        `<desc id="desc">${escapeXml(subtitle || title)}</desc>`,
        `<defs>`,
        `<marker id="arr" markerUnits="userSpaceOnUse" markerWidth="11" markerHeight="9" refX="10" refY="4.5" orient="auto"><path d="M0 0.5L10.5 4.5L0 8.5Z" fill="${THEME.arrowPrimary}"/></marker>`,
        `<marker id="gold" markerUnits="userSpaceOnUse" markerWidth="11" markerHeight="9" refX="10" refY="4.5" orient="auto"><path d="M0 0.5L10.5 4.5L0 8.5Z" fill="${THEME.arrowAccent}"/></marker>`,
        `</defs>`,
        `<rect width="100%" height="100%" rx="${THEME.canvasRadius}" fill="${THEME.canvasFill}"/>`,
        `<g font-family="${THEME.fontFamily}">`,
        ...header,
        ...body,
        `</g>`,
        `</svg>`,
        '',
    ].join('\n');
}

export function renderDiagram(spec: DiagramSpec, lang: Lang): { svg: string; overflows: string[] } {
    if (spec.kind === 'sequence') {
        return renderSequenceDiagram(spec, lang);
    }
    return renderFlowDiagram(spec, lang);
}
