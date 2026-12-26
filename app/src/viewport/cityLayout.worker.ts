import { Vector3 } from 'three'
import { cityLayout, type LayoutInput } from './cityLayout'

import { bakeVisibility, type Building } from './skyVisibility'
type Job = (LayoutInput & { full: boolean }) | { buildings: Building[]; ground: number }
self.onmessage = ({ data }: MessageEvent<Job>) => {
    if ('buildings' in data) {
        const probes = bakeVisibility(data.buildings, data.ground)
        self.postMessage({ probes }, { transfer: [probes.data.buffer] })
        return
    }
    const layout = cityLayout({ ...data, center: new Vector3().copy(data.center) }, data.full)
    const transfer = [...Object.values(layout.batches), ...layout.trees].flatMap((b) => [
        b.matrices.buffer,
        b.colors.buffer,
    ])
    const probes = bakeVisibility(layout.site.plots, data.view.bounds_min.z - data.center.y)
    transfer.push(probes.data.buffer)
    self.postMessage({ layout, probes }, { transfer })
}
