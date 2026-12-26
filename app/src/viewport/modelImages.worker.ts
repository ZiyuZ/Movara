self.onmessage = async ({
    data: { id, bytes, mime },
}: MessageEvent<{
    id: number
    bytes: ArrayBuffer
    mime: string
}>) => {
    try {
        const bitmap = await createImageBitmap(new Blob([bytes], { type: mime }), {
            premultiplyAlpha: 'none',
            colorSpaceConversion: 'none',
        })
        self.postMessage({ id, bitmap }, { transfer: [bitmap] })
    } catch (error) {
        self.postMessage({ id, error: String(error) })
    }
}
