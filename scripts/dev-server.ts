// Run the Cargo server and replace it after successful, debounced Rust builds.
import { execFileSync, spawn, type ChildProcess } from 'node:child_process'
import { mkdtempSync, readdirSync, rmSync, statSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join, resolve } from 'node:path'

const root = resolve(dirname(Bun.main), '..')
const args = process.argv.slice(2)
let stopping = false

function requestStop() {
    stopping = true
}

function collectSources(): Map<string, bigint> {
    const files = ['Cargo.toml', 'Cargo.lock']
    const stack = ['crates']
    while (stack.length) {
        const dir = stack.pop()!
        let entries
        try {
            entries = readdirSync(dir, { withFileTypes: true })
        } catch {
            continue
        }
        for (const entry of entries) {
            if (entry.isDirectory()) {
                if (entry.name !== 'target' && entry.name !== '.cache' && entry.name !== '.git') {
                    stack.push(join(dir, entry.name))
                }
            } else if (
                entry.name.endsWith('.rs') ||
                entry.name === 'Cargo.toml' ||
                entry.name === 'Cargo.lock'
            ) {
                files.push(join(dir, entry.name))
            }
        }
    }
    const result = new Map<string, bigint>()
    for (const file of files) {
        try {
            result.set(file, statSync(file, { bigint: true }).mtimeNs)
        } catch {
            // Editors swap files during atomic saves.
        }
    }
    return result
}

function sameSources(a: Map<string, bigint>, b: Map<string, bigint>): boolean {
    if (a.size !== b.size) return false
    for (const [k, v] of a) if (b.get(k) !== v) return false
    return true
}

async function stopProcess(child: ChildProcess | null) {
    if (!child || child.exitCode !== null || child.signalCode !== null) return
    const exited = new Promise<void>((resolve) => child.once('exit', () => resolve()))
    if (child.pid) {
        try {
            process.kill(-child.pid, 'SIGTERM')
        } catch {
            return
        }
    }
    const timer = setTimeout(() => {
        if (child.pid && child.exitCode === null && child.signalCode === null) {
            try {
                process.kill(-child.pid, 'SIGKILL')
            } catch {
                // Already exited.
            }
        }
    }, 5000)
    await exited
    clearTimeout(timer)
}

async function supervise(stateDir: string): Promise<number> {
    const metadata = JSON.parse(
        execFileSync('cargo', ['metadata', '--format-version=1', '--no-deps', '--locked'], {
            encoding: 'utf8',
        }),
    ) as { target_directory: string }
    const binary = join(metadata.target_directory, 'debug', 'movara-server')
    const env = { ...process.env, MOVARA_DEV_RELOAD: join(stateDir, 'state.json') }

    const launch = (cmd: string, cmdArgs: string[]) => {
        console.log('[dev]', cmd, ...cmdArgs, ...args)
        return spawn(cmd, [...cmdArgs, ...args], {
            detached: true,
            stdio: 'inherit',
            env,
        })
    }

    let previous = collectSources()
    let deadline: number | null = null
    let build: ChildProcess | null = null
    let server: ChildProcess | null = launch('cargo', ['server'])

    try {
        while (!stopping) {
            if (server && (server.exitCode !== null || server.signalCode !== null)) {
                return server.exitCode ?? 1
            }
            const current = collectSources()
            if (!sameSources(current, previous)) {
                previous = current
                deadline = Date.now() + 350
            }
            if (build && (build.exitCode !== null || build.signalCode !== null)) {
                if (build.exitCode !== 0) {
                    console.error('[dev] Build failed. Keeping the running server.')
                } else if (deadline === null && !stopping) {
                    console.log('[dev] Build ready. Restarting server.')
                    await stopProcess(server)
                    if (stopping) break
                    server = launch(binary, [])
                }
                build = null
            }
            if (!build && deadline !== null && Date.now() >= deadline) {
                deadline = null
                build = spawn('cargo', ['build', '--locked', '--bin', 'movara-server'], {
                    detached: true,
                    stdio: 'inherit',
                    env,
                })
            }
            await Bun.sleep(120)
        }
    } finally {
        await stopProcess(build)
        await stopProcess(server)
    }
    return 0
}

process.chdir(root)
process.on('SIGINT', requestStop)
process.on('SIGTERM', requestStop)
const stateDir = mkdtempSync(join(tmpdir(), 'movara-dev-'))
let exitCode = 1
try {
    exitCode = await supervise(stateDir)
    process.exitCode = exitCode
} finally {
    if (exitCode === 0) {
        rmSync(stateDir, { recursive: true, force: true })
    } else {
        console.error(`[dev] Preserved handoff state at ${stateDir}`)
    }
}
