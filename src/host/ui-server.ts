import { createServer, type Server } from 'http'
import { existsSync, mkdirSync, readFileSync, statSync, writeFileSync } from 'fs'
import path from 'path'
import { randomBytes } from 'crypto'
import { WebSocketServer, type WebSocket } from 'ws'

export interface UiServer {
  origin: string
  token: string
  port: number
}

const sockets = new Map<string, Set<WebSocket>>()
let server: Server | null = null
let started: Promise<UiServer> | null = null
let ui: UiServer | null = null
let rendererDir = ''

type MessageHandler = (label: string, message: Record<string, unknown>, socket: WebSocket) => void
let onMessage: MessageHandler = () => {}

export function setUiMessageHandler(handler: MessageHandler): void {
  onMessage = handler
}

export function broadcast(label: string, message: unknown): void {
  const payload = JSON.stringify(message)
  for (const socket of sockets.get(label) || []) {
    if (socket.readyState === 1) socket.send(payload)
  }
}

const types: Record<string, string> = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.mjs': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.json': 'application/json',
  '.png': 'image/png',
  '.svg': 'image/svg+xml',
  '.ico': 'image/x-icon',
  '.woff': 'font/woff',
  '.woff2': 'font/woff2',
  '.ttf': 'font/ttf',
  '.map': 'application/json',
  '.wasm': 'application/wasm',
  '.txt': 'text/plain; charset=utf-8'
}

function contentType(filePath: string): string {
  return types[path.extname(filePath).toLowerCase()] || 'application/octet-stream'
}

export function ensureUiServer(directory: string): Promise<UiServer> {
  rendererDir = directory
  if (ui) return Promise.resolve(ui)
  if (started) return started
  started = new Promise<UiServer>((resolve, reject) => {
    const httpServer = createServer((request, response) => {
      const url = new URL(request.url || '/', 'http://127.0.0.1')
      if (request.method === 'GET') {
        const requested = decodeURIComponent(url.pathname)
        const relative = requested === '/' ? 'index.html' : requested.replace(/^\/+/, '')
        const filePath = path.resolve(rendererDir, relative)
        if (!filePath.startsWith(path.resolve(rendererDir)) || !existsSync(filePath)) {
          response.writeHead(404).end('Not found')
          return
        }
        if (statSync(filePath).isDirectory()) {
          response.writeHead(404).end('Not found')
          return
        }
        response.writeHead(200, {
          'content-type': contentType(filePath),
          'cache-control': 'no-cache'
        })
        response.end(readFileSync(filePath))
        return
      }
      response.writeHead(405).end()
    })
    const wss = new WebSocketServer({ noServer: true })
    httpServer.on('upgrade', (request, socket, head) => {
      const url = new URL(request.url || '/', 'http://127.0.0.1')
      if (url.pathname !== '/ipc') {
        socket.destroy()
        return
      }
      wss.handleUpgrade(request, socket, head, (client) => {
        const label = url.searchParams.get('window') || 'main'
        const requestToken = url.searchParams.get('token') || ''
        if (ui && requestToken !== ui.token) {
          client.close()
          return
        }
        let group = sockets.get(label)
        if (!group) {
          group = new Set()
          sockets.set(label, group)
        }
        group.add(client)
        onMessage(label, { type: 'loaded' }, client)
        client.on('message', (data) => {
          try {
            const message = JSON.parse(data.toString()) as Record<string, unknown>
            onMessage(label, message, client)
          } catch (error) {
            console.warn('Ignored invalid renderer message', error)
          }
        })
        client.on('close', () => group?.delete(client))
      })
    })
    httpServer.listen(0, '127.0.0.1', () => {
      const address = httpServer.address()
      if (!address || typeof address === 'string') {
        reject(new Error('UI server did not bind'))
        return
      }
      server = httpServer
      ui = {
        origin: `http://127.0.0.1:${address.port}`,
        token: randomBytes(16).toString('hex'),
        port: address.port
      }
      const endpointFile = process.env.NOAHS_ARK_ENDPOINT_FILE
      if (endpointFile) {
        mkdirSync(path.dirname(endpointFile), { recursive: true })
        writeFileSync(endpointFile, JSON.stringify(ui))
      }
      resolve(ui)
    })
    httpServer.on('error', reject)
  })
  return started
}

export function uiServer(): UiServer | null {
  return ui
}

export function stopUiServer(): void {
  for (const group of sockets.values()) {
    for (const socket of group) socket.close()
  }
  sockets.clear()
  server?.close()
  server = null
  ui = null
  started = null
}
