import { call, onEvent } from './control'
import { imagePayload, type NativeImageLike } from './images'

interface MenuNode {
  id: string
  label: string
  type: string
  enabled: boolean
  checked: boolean
  accelerator?: string
  children?: MenuNode[]
}

type MenuTemplate = {
  id?: string
  label?: string
  type?: string
  enabled?: boolean
  checked?: boolean
  accelerator?: string
  click?: () => void
  submenu?: MenuTemplate[] | Menu
  role?: string
}

const clicks = new Map<string, () => void>()
let sequence = 0
let activeTray: Tray | null = null

function rememberTray(tray: Tray): void {
  activeTray = tray
}

function serialize(template: MenuTemplate[]): MenuNode[] {
  return template.filter(Boolean).map((item) => {
    const id = item.id || `menu-${++sequence}`
    if (item.click) clicks.set(id, item.click)
    const submenu = Array.isArray(item.submenu)
      ? item.submenu
      : item.submenu instanceof Menu
        ? item.submenu.template
        : undefined
    return {
      id,
      label: item.label || '',
      type: item.type || (submenu ? 'submenu' : 'normal'),
      enabled: item.enabled !== false,
      checked: item.checked === true,
      accelerator: item.accelerator,
      children: submenu ? serialize(submenu) : undefined
    }
  })
}

export class Menu {
  template: MenuTemplate[]

  constructor(template: MenuTemplate[] = []) {
    this.template = template
  }

  static setApplicationMenu(): void {
    return undefined
  }

  static buildFromTemplate(template: MenuTemplate[]): Menu {
    return new Menu(template)
  }

  popup(): void {
    void call('menu.popup', { items: serialize(this.template) }).catch((error) => {
      console.warn('Failed to open menu', error)
    })
  }

  items(): MenuNode[] {
    return serialize(this.template)
  }
}

export class Tray {
  private destroyed = false
  private listeners = new Map<string, Array<() => void>>()
  private menu: Menu | null = null

  constructor(image: string | NativeImageLike) {
    rememberTray(this)
    void this.push(image)
  }

  private async push(image?: string | NativeImageLike): Promise<void> {
    if (this.destroyed) return
    const payload: Record<string, unknown> = {}
    if (image) Object.assign(payload, imagePayload(image))
    if (this.menu) payload.menu = this.menu.items()
    try {
      await call('tray.update', payload)
    } catch (error) {
      console.warn('Tray is unavailable', error)
    }
  }

  setImage(image: string | NativeImageLike): void {
    void this.push(image)
  }

  setToolTip(tooltip: string): void {
    void call('tray.tooltip', { tooltip }).catch(() => {})
  }

  setContextMenu(menu: Menu): void {
    this.menu = menu
    void this.push()
  }

  popUpContextMenu(menu?: Menu): void {
    const next = menu || this.menu
    if (menu) this.menu = menu
    next?.popup()
  }

  setIgnoreDoubleClickEvents(): void {
    return undefined
  }

  addListener(event: string, listener: () => void): void {
    rememberTray(this)
    const list = this.listeners.get(event) || []
    list.push(listener)
    this.listeners.set(event, list)
  }

  emitClick(action: string): void {
    for (const listener of this.listeners.get(action) || []) listener()
  }

  destroy(): void {
    this.destroyed = true
    if (activeTray === this) activeTray = null
    void call('tray.destroy').catch(() => {})
  }
}

onEvent((event, data) => {
  if (event === 'menu') {
    const id = (data as { id?: string }).id
    if (id) clicks.get(id)?.()
    return
  }
  if (event !== 'tray' || !activeTray) return
  const action = (data as { action?: string }).action || 'click'
  activeTray.emitClick(action)
})
