import './typography.css'

if (import.meta.env.MODE === 'demo') {
    void import('./wasm/boot').then(({ boot }) => boot())
} else {
    void import('./main').then(({ mount }) => mount())
}
