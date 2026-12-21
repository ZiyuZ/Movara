import { Vector3 } from 'three'
import { cityLayout, type LayoutInput } from './cityLayout'

type Job = LayoutInput & { full: boolean }
self.onmessage = ({ data }: MessageEvent<Job>) => {
    const layout = cityLayout({ ...data, center: new Vector3().copy(data.center) }, data.full)
    const transfer = [...Object.values(layout.batches), ...layout.trees].flatMap((b) => [
        b.matrices.buffer,
        b.colors.buffer,
    ])
    self.postMessage(layout, { transfer })
}
