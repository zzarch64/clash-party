import { execFileSync } from 'child_process'
import { EventEmitter } from 'events'
import { call, isHeadless, onEvent, syncCall } from './control'
import { app } from './app'
import {
  BaseWindow,
  BrowserWindow,
  WebContentsView,
  getWindow,
  markWindowLoaded
} from './browser-window'
import { ipcMain } from './ipc'
import { Menu, Tray } from './menu'
import { nativeImage } from './images'
import { net, session } from './net'
import { safeStorage } from './safe-storage'
import { setUiMessageHandler } from './ui-server'

interface Display {
  bounds: { x: number; y: number; width: number; height: number }
  workArea: { x: number; y: number; width: number; height: number }
  scaleFactor: number
}

let displays: Display[] = [
  {
    bounds: { x: 0, y: 0, width: 1920, height: 1080 },
    workArea: { x: 0, y: 0, width: 1920, height: 1080 },
    scaleFactor: 1
  }
]

function refreshDisplays(): void {
  if (isHeadless()) return
  void call<Display[]>('screen.displays')
    .then((value) => {
      if (Array.isArray(value) && value.length > 0) displays = value
    })
    .catch(() => {})
}

function displayContains(
  display: Display,
  rect: { x: number; y: number; width: number; height: number }
): boolean {
  const x = rect.x + rect.width / 2
  const y = rect.y + rect.height / 2
  const bounds = display.bounds
  return (
    x >= bounds.x && y >= bounds.y && x < bounds.x + bounds.width && y < bounds.y + bounds.height
  )
}

export const screen = {
  getAllDisplays: () => displays,
  getPrimaryDisplay: () => displays[0],
  getDisplayMatching: (rect: { x: number; y: number; width: number; height: number }) =>
    displays.find((display) => displayContains(display, rect)) || displays[0]
}

const shortcuts = new Map<string, () => void>()

export const globalShortcut = {
  register(accelerator: string, callback: () => void): boolean {
    shortcuts.set(accelerator, callback)
    if (isHeadless()) return true
    try {
      return syncCall<boolean>('shortcut.register', { accelerator }) === true
    } catch (error) {
      console.warn('Failed to register shortcut', accelerator, error)
      return false
    }
  },
  unregister(accelerator: string): void {
    shortcuts.delete(accelerator)
    if (isHeadless()) return
    try {
      syncCall('shortcut.unregister', { accelerator })
    } catch {
      // The shortcut may already be gone.
    }
  },
  isRegistered(accelerator: string): boolean {
    return shortcuts.has(accelerator)
  }
}

function readClipboard(): string {
  try {
    if (process.platform === 'darwin') return execFileSync('pbpaste', { encoding: 'utf8' })
    if (process.platform === 'win32') {
      return execFileSync('powershell', ['-NoProfile', '-Command', 'Get-Clipboard'], {
        encoding: 'utf8',
        windowsHide: true
      })
    }
    try {
      return execFileSync('xclip', ['-selection', 'clipboard', '-o'], { encoding: 'utf8' })
    } catch {
      return execFileSync('wl-paste', ['--no-newline'], { encoding: 'utf8' })
    }
  } catch {
    return ''
  }
}

function writeClipboard(text: string): void {
  if (process.platform === 'darwin') {
    execFileSync('pbcopy', { input: text })
    return
  }
  if (process.platform === 'win32') {
    execFileSync(
      'powershell',
      ['-NoProfile', '-Command', `Set-Clipboard -Value ${JSON.stringify(text)}`],
      { windowsHide: true }
    )
    return
  }
  try {
    execFileSync('xclip', ['-selection', 'clipboard'], { input: text })
  } catch {
    execFileSync('wl-copy', { input: text })
  }
}

export const clipboard = {
  writeText: writeClipboard,
  readText: readClipboard
}

export const shell = {
  async openExternal(url: string): Promise<void> {
    if (isHeadless()) return
    await call('shell.open', { target: url })
  },
  async openPath(target: string): Promise<string> {
    if (isHeadless()) return ''
    await call('shell.open', { target })
    return ''
  }
}

const theme = {
  source: 'system' as 'system' | 'light' | 'dark'
}

export const nativeTheme = {
  get themeSource(): 'system' | 'light' | 'dark' {
    return theme.source
  },
  set themeSource(value: 'system' | 'light' | 'dark') {
    theme.source = value
    void call('theme.set', { theme: value }).catch(() => {})
  },
  get shouldUseDarkColors(): boolean {
    return theme.source === 'dark'
  }
}

export class Notification extends EventEmitter {
  constructor(private readonly options: { title?: string; body?: string }) {
    super()
  }

  show(): void {
    void call('notification.show', {
      title: this.options.title || "Noah's Ark",
      body: this.options.body || ''
    }).catch((error) => {
      console.warn('Notification failed', error)
    })
  }

  close(): void {
    this.emit('close')
  }
}

function messageOptions(args: unknown[]): Record<string, unknown> {
  if (args.length >= 2 && args[1] && typeof args[1] === 'object')
    return args[1] as Record<string, unknown>
  return (args[0] || {}) as Record<string, unknown>
}

async function showMessage(
  options: Record<string, unknown>
): Promise<{ response: number; checkboxChecked: boolean }> {
  if (isHeadless()) {
    console.warn(
      String(options.title || "Noah's Ark"),
      String(options.message || options.detail || '')
    )
    return { response: Number(options.defaultId ?? 0), checkboxChecked: false }
  }
  const result = await call<{ response: number; checkboxChecked?: boolean }>(
    'dialog.message',
    options
  )
  return { response: result?.response ?? 0, checkboxChecked: result?.checkboxChecked === true }
}

export const dialog = {
  showErrorBox(title: string, content: string): void {
    if (isHeadless()) {
      console.error(title, content)
      return
    }
    try {
      syncCall('dialog.message', { type: 'error', title, message: content, buttons: ['OK'] })
    } catch (error) {
      console.error(title, content, error)
    }
  },
  showMessageBox: (...args: unknown[]) => showMessage(messageOptions(args)),
  showMessageBoxSync: (...args: unknown[]) => {
    const options = messageOptions(args)
    if (isHeadless()) return { response: Number(options.defaultId ?? 0), checkboxChecked: false }
    const result = syncCall<{ response: number }>('dialog.message', options)
    return { response: result?.response ?? 0, checkboxChecked: false }
  },
  async showOpenDialog(options: Record<string, unknown> = {}) {
    if (isHeadless()) return { canceled: true, filePaths: [] as string[] }
    return call<{ canceled: boolean; filePaths: string[] }>('dialog.open', options)
  },
  showOpenDialogSync(options: Record<string, unknown> = {}): string[] | undefined {
    if (isHeadless()) return undefined
    const result = syncCall<{ canceled: boolean; filePaths: string[] }>('dialog.open', options)
    if (!result || result.canceled || !result.filePaths?.length) return undefined
    return result.filePaths
  },
  async showSaveDialog(options: Record<string, unknown> = {}) {
    if (isHeadless()) return { canceled: true, filePath: '' }
    return call<{ canceled: boolean; filePath?: string }>('dialog.save', options)
  }
}

export const powerMonitor = new EventEmitter()
export const systemPreferences = {
  getUserDefault: () => ''
}

const contextBridge = {
  exposeInMainWorld: () => {}
}
const ipcRenderer = {}
const webUtils = {
  getPathForFile: () => ''
}

setUiMessageHandler((label, message, socket) => {
  if (message.type === 'loaded') {
    markWindowLoaded(label)
    return
  }
  if (message.type === 'invoke') {
    const id = message.id
    void ipcMain
      .dispatch(
        String(message.channel),
        { sender: label },
        Array.isArray(message.args) ? message.args : []
      )
      .then((result) => {
        socket.send(JSON.stringify({ type: 'invoke-result', id, result }))
      })
      .catch((error: unknown) => {
        socket.send(
          JSON.stringify({
            type: 'invoke-result',
            id,
            error: error instanceof Error ? error.message : String(error)
          })
        )
      })
    return
  }
  if (message.type === 'send') {
    const channel = String(message.channel)
    const args = Array.isArray(message.args) ? message.args : []
    ipcMain.emit(channel, { sender: label }, ...args)
    getWindow(label)?.webContents.emit('ipc-message', {}, channel, ...args)
  }
})

onEvent((event, data) => {
  if (event === 'second-instance') {
    const argv = (data as { argv?: string[] }).argv || []
    app.emit('second-instance', {}, argv)
    return
  }
  if (event === 'shortcut') {
    const accelerator = (data as { accelerator?: string }).accelerator
    if (accelerator) shortcuts.get(accelerator)?.()
    return
  }
  if (event === 'open-url') {
    app.emit(
      'open-url',
      {
        preventDefault() {
          return undefined
        }
      },
      (data as { url?: string }).url
    )
  }
})

refreshDisplays()

export {
  app,
  BaseWindow,
  BrowserWindow,
  Menu,
  Tray,
  WebContentsView,
  contextBridge,
  ipcMain,
  ipcRenderer,
  nativeImage,
  net,
  safeStorage,
  session,
  webUtils
}
