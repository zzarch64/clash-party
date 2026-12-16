import { EventEmitter } from 'events'
import { connect as connectSocket } from 'net'
import { Worker } from 'worker_threads'
import path from 'path'

type Response = { id: number; ok: boolean; result?: unknown; error?: string }
type EventMessage = { event: string; data?: unknown }

const headless = process.env.NOAHS_ARK_HEADLESS === '1'
const port = Number(process.env.NOAHS_ARK_CONTROL_PORT || 0)
const token = process.env.NOAHS_ARK_TOKEN || ''

const events = new EventEmitter()
let nextId = 1
let socket: import('net').Socket | null = null
let buffer = ''
const pending = new Map<
  number,
  { resolve: (value: Response) => void; reject: (error: Error) => void }
>()
let connectPromise: Promise<void> | null = null
let syncWorker: Worker | null = null

export function isHeadless(): boolean {
  return headless || !port
}

export function onEvent(listener: (event: string, data: unknown) => void): void {
  events.on('event', listener)
}

function headlessResult(cmd: string, args: unknown): unknown {
  if (cmd === 'dialog.message') {
    const options = (args || {}) as { defaultId?: number }
    return { response: options.defaultId ?? 0, checkboxChecked: false }
  }
  if (cmd === 'dialog.open') return { canceled: true, filePaths: [] }
  if (cmd === 'dialog.save') return { canceled: true, filePath: '' }
  if (cmd === 'shortcut.register') return true
  if (cmd === 'window.isAlwaysOnTop') return false
  if (cmd === 'screen.displays') {
    return [
      {
        bounds: { x: 0, y: 0, width: 1920, height: 1080 },
        workArea: { x: 0, y: 0, width: 1920, height: 1080 },
        scaleFactor: 1
      }
    ]
  }
  return null
}

function handleLine(line: string): void {
  if (!line.trim()) return
  let message: Response & EventMessage
  try {
    message = JSON.parse(line) as Response & EventMessage
  } catch {
    return
  }
  if (typeof message.id === 'number') {
    const waiter = pending.get(message.id)
    if (!waiter) return
    pending.delete(message.id)
    waiter.resolve(message)
    return
  }
  if (message.event) events.emit('event', message.event, message.data ?? {})
}

async function connect(): Promise<void> {
  if (isHeadless()) return
  if (socket && !socket.destroyed) return
  if (connectPromise) return connectPromise
  connectPromise = new Promise<void>((resolve, reject) => {
    const client = connectSocket(port, '127.0.0.1')
    const fail = (error: Error): void => {
      connectPromise = null
      reject(error)
    }
    client.once('error', fail)
    client.once('connect', () => {
      client.off('error', fail)
      socket = client
      buffer = ''
      client.on('data', (chunk: Buffer) => {
        buffer += chunk.toString('utf8')
        let newline = buffer.indexOf('\n')
        while (newline !== -1) {
          const line = buffer.slice(0, newline)
          buffer = buffer.slice(newline + 1)
          handleLine(line)
          newline = buffer.indexOf('\n')
        }
      })
      client.on('close', () => {
        socket = null
        connectPromise = null
        for (const waiter of pending.values())
          waiter.reject(new Error('Desktop shell disconnected'))
        pending.clear()
      })
      resolve()
    })
  })
  return connectPromise
}

async function send(cmd: string, args?: unknown): Promise<Response> {
  if (isHeadless()) return { id: 0, ok: true, result: headlessResult(cmd, args) }
  await connect()
  const id = nextId++
  const response = new Promise<Response>((resolve, reject) => {
    pending.set(id, { resolve, reject })
  })
  socket?.write(`${JSON.stringify({ id, cmd, token, args: args ?? {} })}\n`)
  return response
}

let chain: Promise<unknown> = Promise.resolve()

export function call<T>(cmd: string, args?: unknown): Promise<T> {
  const run = chain.then(() => send(cmd, args))
  chain = run.then(
    () => undefined,
    () => undefined
  )
  return run.then((response) => {
    if (!response.ok) throw new Error(response.error || `Desktop shell command failed: ${cmd}`)
    return response.result as T
  })
}

function ensureSyncWorker(): Worker {
  if (syncWorker) return syncWorker
  syncWorker = new Worker(path.join(path.dirname(process.argv[1] || ''), 'sync-worker.cjs'))
  return syncWorker
}

export function syncCall<T>(cmd: string, args?: unknown): T {
  if (isHeadless()) return headlessResult(cmd, args) as T
  const read = (): T => {
    const sab = new SharedArrayBuffer(8 + 512 * 1024)
    const header = new Int32Array(sab, 0, 2)
    Atomics.store(header, 0, 0)
    ensureSyncWorker().postMessage({ cmd, args: args ?? {}, token, port, sab })
    const status = Atomics.wait(header, 0, 0, 300000)
    if (status === 'timed-out' || Atomics.load(header, 0) !== 1) {
      throw new Error(`Timed out waiting for ${cmd}`)
    }
    const length = Atomics.load(header, 1)
    const parsed = JSON.parse(
      Buffer.from(new Uint8Array(sab, 8, length)).toString('utf8')
    ) as Response
    if (!parsed.ok) throw new Error(parsed.error || cmd)
    return parsed.result as T
  }
  return read()
}

void connect().catch((error) => {
  console.warn('Waiting for the desktop shell', error)
})
