export { THEME, type Lang, type LocalizedText, type Tone } from './theme.ts';
export { type Box, type CardNode, type CustomSvgNode, type GridNode, type GroupNode, type LayoutNode, type SpacerNode, type StackNode, type TitleSegment } from './layout.ts';
export {
    renderDiagram,
    type DiagramSpec,
    type EdgeSpec,
    type FlowDiagramSpec,
    type SequenceDiagramSpec,
    type SequenceItem,
    type SequenceParticipant,
} from './render.ts';

import type { CardNode, CustomSvgNode, GridNode, GroupNode, LayoutNode, SpacerNode, StackNode } from './layout.ts';
import type { EdgeSpec, FlowDiagramSpec, SequenceDiagramSpec } from './render.ts';

export function card(id: string | undefined, opts: Omit<CardNode, 'kind' | 'id'>): CardNode {
    return { kind: 'card', id, ...opts };
}

export function customSvg(id: string | undefined, opts: Omit<CustomSvgNode, 'kind' | 'id'>): CustomSvgNode {
    return { kind: 'customSvg', id, ...opts };
}

export function group(id: string | undefined, opts: Omit<GroupNode, 'kind' | 'id'>): GroupNode {
    return { kind: 'group', id, ...opts };
}

export function row(opts: Omit<StackNode, 'kind' | 'children'>, children: LayoutNode[]): StackNode {
    return { kind: 'row', ...opts, children };
}

export function col(opts: Omit<StackNode, 'kind' | 'children'>, children: LayoutNode[]): StackNode {
    return { kind: 'col', ...opts, children };
}

export function grid(opts: Omit<GridNode, 'kind' | 'children'>, children: LayoutNode[]): GridNode {
    return { kind: 'grid', ...opts, children };
}

export function spacer(width = 0, height = 0): SpacerNode {
    return { kind: 'spacer', width, height };
}

export function edge(from: string, to: string, opts: Omit<EdgeSpec, 'from' | 'to'> = {}): EdgeSpec {
    return { from, to, ...opts };
}

export function flowDiagram(spec: Omit<FlowDiagramSpec, 'kind'>): FlowDiagramSpec {
    return { kind: 'flow', ...spec };
}

export function sequenceDiagram(spec: Omit<SequenceDiagramSpec, 'kind'>): SequenceDiagramSpec {
    return { kind: 'sequence', ...spec };
}
