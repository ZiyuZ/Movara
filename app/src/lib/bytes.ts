export function downloadSize(received: number, total: number) {
    const mb = (n: number) => (n / 1_000_000).toFixed(2)
    return (total ? mb(received) + ' / ' + mb(total) : mb(received)) + ' MB'
}
