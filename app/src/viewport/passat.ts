import { BufferGeometry, Float32BufferAttribute, Group, Mesh, Object3D, Vector3 } from 'three'

// Optional local Sketchfab 4c3c05da2a3e46539cf324e756cc5e32. Bind its original
// wheel pivots, seat and glass panels once, in Movara vehicle coordinates.
export function preparePassat(scene: Group) {
    const body = new Group()
    body.rotation.y = Math.PI / 2
    body.add(...scene.children)
    scene.add(body)
    scene.updateMatrixWorld(true)
    for (const code of ['FL', 'FR', 'RL', 'RR']) {
        const wheel = body.getObjectByName(code)
        if (!wheel) throw Error('Missing wheel ' + code)
        wheel.name =
            'Wheel_' +
            (code[0] === 'F' ? 'Front' : 'Rear') +
            '_' +
            (code[1] === 'L' ? 'Left' : 'Right')
    }
    const steering = body.getObjectByName('STWHEEL')
    if (!steering) throw Error('Missing steering wheel')
    const seat = new Object3D()
    seat.name = 'DriverSeat'
    steering.getWorldPosition(seat.position).add(new Vector3(-0.37, 0.3, 0))
    scene.add(seat)

    const lenses = new Map<string, number[]>()
    const v = new Vector3()
    body.traverse((node) => {
        if (!(node instanceof Mesh)) return
        const mat = node.material
        if (mat.name === 'COLIDER__0') node.visible = false
        if (mat.name === 'window') mat.name = 'MI_Glass'
        if (mat.name === 'primary') mat.name = 'paint'
        if (!node.name.startsWith('Glass')) return
        const channel =
            mat.name === 'brake'
                ? 'Brake'
                : mat.name === 'reverse'
                  ? 'Reverse'
                  : mat.name === 'front'
                    ? 'LowBeam'
                    : mat.name.startsWith('left')
                      ? 'LeftSignal'
                      : mat.name.startsWith('right')
                        ? 'RightSignal'
                        : undefined
        if (!channel) return
        const vertices = lenses.get(channel) ?? []
        const { index, attributes } = node.geometry
        const count = index?.count ?? attributes.position.count
        for (let i = 0; i < count; i++) {
            v.fromBufferAttribute(attributes.position, index ? index.getX(i) : i).applyMatrix4(
                node.matrixWorld,
            )
            vertices.push(v.x, v.y, v.z)
        }
        lenses.set(channel, vertices)
    })
    const panels = new Map<string, BufferGeometry>()
    for (const [name, vertices] of lenses)
        panels.set(
            name,
            new BufferGeometry().setAttribute('position', new Float32BufferAttribute(vertices, 3)),
        )
    return panels
}
