// Canvas fillText(..., maxWidth) can silently condense an entire line.
// Reduce the type size on both axes, keeping the requested font and weight.
export function fitPanelFont(
    ctx: Pick<CanvasRenderingContext2D, 'font' | 'measureText'>,
    text: string,
    size: number,
    maxWidth: number,
    family: string,
    weight = 600,
) {
    ctx.font = `${weight} ${size}px ${family}`
    let box = ctx.measureText(text)
    // Font hinting may change the width by a fraction at the new size.
    for (let i = 0; i < 2 && maxWidth > 0 && box.width > maxWidth; i++) {
        size *= maxWidth / box.width
        ctx.font = `${weight} ${size}px ${family}`
        box = ctx.measureText(text)
    }
    return box
}

/** Expand the layout to fit the physical panel. The inverse of the GLB
 * plane's stretch makes a square in these coordinates square in metres. */
export function panelSpace(width: number, height: number, aspect: number) {
    const w = Math.max(width, height * aspect)
    const h = Math.max(height, width / aspect)
    return { w, h, sx: width / w, sy: height / h }
}
