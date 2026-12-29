import { expect, test } from 'bun:test'
import { fitPanelFont, panelSpace } from '../src/viewport/panelText'
import { signPrintSource } from '../src/viewport/signFaces'

test('a long legend is typeset at a smaller point size without condensing the letters', () => {
    const ctx = {
        font: '',
        measureText(text: string) {
            return { width: Number(this.font.match(/([.\d]+)px/)![1]) * text.length } as TextMetrics
        },
    }
    const box = fitPanelFont(ctx, '下一班车', 60, 180, 'sans-serif')
    expect(box.width).toBe(180)
    expect(ctx.font).toBe('600 45px sans-serif')
    fitPanelFont(ctx, '终点', 60, 180, 'sans-serif', 700)
    expect(ctx.font).toBe('700 60px sans-serif')
})

test('an LED display preserves physical aspect for landscape, portrait and dispatch panels', () => {
    for (const [px, py, width, height] of [
        [1152, 570, 2.48, 1.212], [540, 960, 1.075, 1.935], [640, 300, 2.05, 1.36],
    ]) {
        const { w, h, sx, sy } = panelSpace(px, py, width / height)
        expect(w * sx).toBeCloseTo(px, 5)
        expect(h * sy).toBeCloseTo(py, 5)
        expect((sx * width) / px).toBeCloseTo((sy * height) / py, 8)
    }
})

test('project sign faces use km/h keys and permit only bounded embedded PNGs', () => {
    const png = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII='
    const speed = { kind: 'speed_limit', mps: 13.88889 } as const
    expect(signPrintSource(speed, { 'speed_limit:50': png })).toBe(png)
    expect(signPrintSource(speed, { 'speed_limit:30': png })).toBeUndefined()
    expect(signPrintSource({ kind: 'parking' }, { parking: png })).toBe(png)
    for (const bad of [
        'https://example.org/50.png', 'data:image/svg+xml,<svg/>', 'data:image/png;base64,!!!',
        'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAIAAAACAA',
        'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAAB',
        png.repeat(20_000),
    ]) expect(signPrintSource(speed, { 'speed_limit:50': bad })).toBeUndefined()
})
