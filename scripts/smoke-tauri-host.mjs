import { spawn } from 'child_process'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'fs'
import { tmpdir } from 'os'
import path from 'path'
import { setTimeout as delay } from 'timers/promises'

const root = process.cwd()
const home = mkdtempSync(path.join(tmpdir(), 'noahs-ark-smoke-'))
const exeDir = path.join(home, 'app')
const endpointFile = path.join(home, 'endpoint.json')
rmSync(exeDir, { recursive: true, force: true })
await import('fs').then(({ mkdirSync }) => mkdirSync(exeDir, { recursive: true }))
writeFileSync(path.join(exeDir, 'PORTABLE'), '')
writeFileSync(path.join(exeDir, 'NoahsArk'), '')

const child = spawn(process.execPath, [path.join(root, 'out/host/index.cjs')], {
  cwd: root,
  env: {
    ...process.env,
    NOAHS_ARK_HEADLESS: '1',
    NOAHS_ARK_PACKAGED: '1',
    NOAHS_ARK_DEV: '0',
    NOAHS_ARK_EXE: path.join(exeDir, 'NoahsArk'),
    NOAHS_ARK_VERSION: '2.0.5',
    NOAHS_ARK_ENDPOINT_FILE: endpointFile,
    NOAHS_ARK_RESOURCES: path.join(root, 'extra')
  },
  stdio: ['ignore', 'pipe', 'pipe']
})

let logs = ''
child.stdout.on('data', (chunk) => {
  logs += chunk.toString()
})
child.stderr.on('data', (chunk) => {
  logs += chunk.toString()
})

async function stop() {
  child.kill('SIGTERM')
  await delay(500)
  if (!child.killed) child.kill('SIGKILL')
  rmSync(home, { recursive: true, force: true })
}

try {
  let endpoint
  for (let attempt = 0; attempt < 80; attempt++) {
    try {
      endpoint = JSON.parse(readFileSync(endpointFile, 'utf8'))
      break
    } catch {
      await delay(250)
    }
  }
  if (!endpoint) throw new Error(`UI server did not start\n${logs.slice(-4000)}`)

  const page = await fetch(
    `${endpoint.origin}/index.html?token=${endpoint.token}&window=main&platform=linux`
  )
  if (!page.ok) throw new Error(`Renderer returned ${page.status}`)
  const html = await page.text()
  if (!html.includes("Noah's Ark") || !html.includes('host-bridge.js')) {
    throw new Error("Renderer shell is missing the Noah's Ark host bridge")
  }

  const socket = new WebSocket(
    `${endpoint.origin.replace('http', 'ws')}/ipc?token=${endpoint.token}&window=main`
  )
  const pending = new Map()
  let nextId = 1
  socket.addEventListener('message', (event) => {
    const message = JSON.parse(event.data)
    const waiter = pending.get(message.id)
    if (!waiter) return
    pending.delete(message.id)
    if (message.error) waiter.reject(new Error(message.error))
    else waiter.resolve(message.result)
  })
  await new Promise((resolve, reject) => {
    socket.addEventListener('open', resolve)
    socket.addEventListener('error', reject)
  })
  const invoke = (channel, ...args) =>
    new Promise((resolve, reject) => {
      const id = nextId++
      pending.set(id, { resolve, reject })
      socket.send(JSON.stringify({ type: 'invoke', id, channel, args }))
    })
  socket.send(JSON.stringify({ type: 'send', channel: 'rendererFirstContentReady', args: [] }))
  const version = await invoke('getVersion')
  const platform = await invoke('platform')
  const config = await invoke('getAppConfig')
  if (version !== '2.0.5') throw new Error(`Unexpected version ${version}`)
  if (platform !== 'linux') throw new Error(`Unexpected platform ${platform}`)
  if (!config || typeof config !== 'object') throw new Error('App config was not returned')
  console.log(`Smoke test passed (version ${version}, platform ${platform})`)
  socket.close()
  await stop()
} catch (error) {
  console.error(logs.slice(-4000))
  await stop()
  console.error(error)
  process.exit(1)
}
