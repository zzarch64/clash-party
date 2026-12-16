import { EventEmitter } from 'events'
import path from 'path'
import { call, isHeadless, onEvent } from './control'
import { broadcast, ensureUiServer } from './ui-server'
import { app } from './app'

interface Bounds {
  x: number
  y: number
  width: number
  height: number
}

type OpenHandler = (details: { url: string }) => { action: string }

const windows = new Map<string, BrowserWindow>()

export function getWindow(label: string): BrowserWindow | undefined {
  return windows.get(label)
}

export function getWebContents(label: string): WebContents | undefined {
  return windows.get(label)?.webContents
}

export function allWindows(): BrowserWindow[] {
  return [...windows.values()]
}

export class WebContents extends EventEmitter {
  url = ''
  crashed = false
  destroyed = false
  private cssSeq = 0
  openHandler: OpenHandler | null = null

  constructor(private readonly label: string) {
    super()
  }

  isDestroyed(): boolean {
    return this.destroyed
  }

  isCrashed(): boolean {
    return this.crashed
  }

  isLoadingMainFrame(): boolean {
    return false
  }

  getURL(): string {
    return this.url
  }

  isDevToolsOpened(): boolean {
    return false
  }

  openDevTools(): void {
    return undefined
  }

  closeDevTools(): void {
    return undefined
  }

  close(): void {
    this.destroyed = true
  }

  focus(): void {
    void call('window.focus', { label: this.label })
  }

  async insertCSS(css: string): Promise<string> {
    const key = `${this.label}-${++this.cssSeq}`
    broadcast(this.label, { type: 'insert-css', key, css })
    return key
  }

  async removeInsertedCSS(key: string): Promise<void> {
    broadcast(this.label, { type: 'remove-css', key })
  }

  setWindowOpenHandler(handler: OpenHandler): void {
    this.openHandler = handler
  }

  send(channel: string, ...args: unknown[]): void {
    broadcast(this.label, { type: 'event', channel, args })
  }

  reload(): void {
    void call('window.reload', { label: this.label })
  }

  loadURL(url: string): Promise<void> {
    return this.navigate(url)
  }

  async loadFile(file: string): Promise<void> {
    const server = await ensureUiServer(path.dirname(file))
    const name = path.basename(file)
    const overlay = this.label === 'main' && process.platform === 'win32' ? '1' : '0'
    const url = `${server.origin}/${name}?token=${encodeURIComponent(server.token)}&window=${encodeURIComponent(this.label)}&platform=${process.platform}&overlay=${overlay}`
    return this.navigate(url)
  }

  private async navigate(url: string): Promise<void> {
    this.url = url
    if (isHeadless()) {
      this.emit('did-finish-load')
      this.emit('ready-to-show')
      getWindow(this.label)?.emit('ready-to-show')
      return
    }
    await new Promise<void>((resolve, reject) => {
      const timer = setTimeout(() => {
        cleanup()
        reject(new Error(`Timed out loading ${url}`))
      }, 20000)
      const finish = (): void => {
        cleanup()
        resolve()
      }
      const fail = (): void => {
        cleanup()
        reject(new Error(`Failed to load ${url}`))
      }
      const cleanup = (): void => {
        clearTimeout(timer)
        this.off('did-finish-load', finish)
        this.off('did-fail-load', fail)
      }
      this.once('did-finish-load', finish)
      this.once('did-fail-load', fail)
      void call('window.navigate', { label: this.label, url }).catch((error) => {
        cleanup()
        reject(error instanceof Error ? error : new Error(String(error)))
      })
    })
  }
}

function allocateLabel(): string {
  const main = windows.get('main')
  if (!main || main.isDestroyed()) return 'main'
  const floating = windows.get('floating')
  if (!floating || floating.isDestroyed()) return 'floating'
  return `window-${Date.now()}`
}

export class BrowserWindow extends EventEmitter {
  webContents: WebContents
  private readonly label: string
  private destroyed = false
  private visible = false
  private maximized = false
  private minimized = false
  private fullScreen = false
  private alwaysOnTop = false
  private bounds: Bounds
  readonly contentView = {
    addChildView: (): void => undefined,
    removeChildView: (): void => undefined
  }

  constructor(options: Record<string, unknown> = {}) {
    super()
    this.label = allocateLabel()
    this.bounds = {
      x: typeof options.x === 'number' ? options.x : 0,
      y: typeof options.y === 'number' ? options.y : 0,
      width: typeof options.width === 'number' ? options.width : 800,
      height: typeof options.height === 'number' ? options.height : 600
    }
    this.alwaysOnTop = options.alwaysOnTop === true
    this.webContents = new WebContents(this.label)
    windows.set(this.label, this)
    if (!isHeadless()) {
      void call('window.create', {
        label: this.label,
        width: this.bounds.width,
        height: this.bounds.height,
        x: options.x,
        y: options.y,
        visible: false,
        frame: options.frame !== false,
        transparent: options.transparent === true,
        resizable: options.resizable !== false,
        alwaysOnTop: this.alwaysOnTop,
        skipTaskbar: options.skipTaskbar === true,
        title: this.label === 'floating' ? "Noah's Ark" : "Noah's Ark"
      }).catch((error) => {
        console.warn('Failed to create window', error)
      })
    }
    app.emit('browser-window-created', {}, this)
  }

  isDestroyed(): boolean {
    return this.destroyed
  }

  isVisible(): boolean {
    return this.visible && !this.destroyed
  }

  isMaximized(): boolean {
    return this.maximized
  }

  isMinimized(): boolean {
    return this.minimized
  }

  isFullScreen(): boolean {
    return this.fullScreen
  }

  isAlwaysOnTop(): boolean {
    return this.alwaysOnTop
  }

  getContentBounds(): Bounds {
    return { ...this.bounds }
  }

  getBounds(): Bounds {
    return { ...this.bounds }
  }

  show(): void {
    this.visible = true
    this.emit('show')
    void call('window.show', { label: this.label })
  }

  hide(): void {
    this.visible = false
    void call('window.hide', { label: this.label })
  }

  focus(): void {
    void call('window.focus', { label: this.label })
  }

  focusOnWebView(): void {
    this.focus()
  }

  maximize(): void {
    this.maximized = true
    void call('window.maximize', { label: this.label })
    this.emit('maximize')
  }

  unmaximize(): void {
    this.maximized = false
    void call('window.unmaximize', { label: this.label })
    this.emit('unmaximize')
  }

  setAlwaysOnTop(flag: boolean): void {
    this.alwaysOnTop = flag
    void call('window.setAlwaysOnTop', { label: this.label, flag })
  }

  setTitleBarOverlay(overlay: { color?: string; symbolColor?: string; height?: number }): void {
    void call('window.setOverlay', { label: this.label, ...overlay })
  }

  loadURL(url: string): Promise<void> {
    return this.webContents.loadURL(url)
  }

  loadFile(file: string): Promise<void> {
    return this.webContents.loadFile(file)
  }

  close(): void {
    this.requestClose()
  }

  requestClose(): void {
    const event = {
      defaultPrevented: false,
      preventDefault(): void {
        this.defaultPrevented = true
      }
    }
    this.emit('close', event)
    if (!event.defaultPrevented) this.destroy()
  }

  destroy(): void {
    if (this.destroyed) return
    this.destroyed = true
    this.visible = false
    this.webContents.destroyed = true
    windows.delete(this.label)
    this.emit('closed')
    void call('window.destroy', { label: this.label })
  }

  applyBounds(bounds: Partial<Bounds> & { maximized?: boolean; visible?: boolean }): void {
    this.bounds = {
      x: bounds.x ?? this.bounds.x,
      y: bounds.y ?? this.bounds.y,
      width: bounds.width ?? this.bounds.width,
      height: bounds.height ?? this.bounds.height
    }
    if (typeof bounds.maximized === 'boolean') this.maximized = bounds.maximized
    if (typeof bounds.visible === 'boolean') this.visible = bounds.visible
  }
}

export class BaseWindow extends BrowserWindow {}

export class WebContentsView {
  webContents = new WebContents('substore')

  setBounds(): void {
    return undefined
  }

  setVisible(): void {
    return undefined
  }

  setBackgroundColor(): void {
    return undefined
  }
}

function asBounds(data: unknown): Partial<Bounds> & { maximized?: boolean; visible?: boolean } {
  const value = (data || {}) as Record<string, unknown>
  return {
    x: typeof value.x === 'number' ? value.x : undefined,
    y: typeof value.y === 'number' ? value.y : undefined,
    width: typeof value.width === 'number' ? value.width : undefined,
    height: typeof value.height === 'number' ? value.height : undefined,
    maximized: typeof value.maximized === 'boolean' ? value.maximized : undefined,
    visible: typeof value.visible === 'boolean' ? value.visible : undefined
  }
}

onEvent((event, data) => {
  if (event !== 'window') return
  const payload = (data || {}) as { label?: string; name?: string }
  const window = payload.label ? windows.get(payload.label) : undefined
  if (!window) return
  if (payload.name === 'close') {
    window.requestClose()
    return
  }
  if (payload.name === 'resize' || payload.name === 'move') {
    window.applyBounds(asBounds(data))
    window.emit(payload.name === 'resize' ? 'resize' : 'move')
    return
  }
  if (payload.name === 'focus') window.emit('focus')
})

export function markWindowLoaded(label: string): void {
  const window = windows.get(label)
  if (!window) return
  window.webContents.emit('did-finish-load')
  window.webContents.emit('ready-to-show')
  window.emit('ready-to-show')
}
