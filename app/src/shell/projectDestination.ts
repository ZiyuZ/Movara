// Only names in the opened document can select a camera or a guided run.
// A stale link must never silently select another plan after a reorder.
export function destination(params: URLSearchParams) {
    const views = params.getAll('view')
    const routes = params.getAll('route')
    const tours = params.getAll('tour')
    if (!views.length && !routes.length && tours.length === 1 && tours[0] === '1')
        return { kind: 'tour' } as const
    if (views.length + routes.length !== 1) return
    const name = views[0] ?? routes[0]
    if (!name) return
    return { kind: views.length ? 'view' : 'route', name } as const
}

export function namedIndex(items: readonly { name: string }[] | undefined, name: string) {
    if (!items) return -1
    let found = -1
    for (const [index, item] of items.entries()) {
        if (item.name !== name) continue
        if (found !== -1) return -1
        found = index
    }
    return found
}
