import { EventEmitter } from 'events'
import { homedir, tmpdir } from 'os'
import path from 'path'

const packaged = process.env.NOAHS_ARK_PACKAGED === '1'
const dev = process.env.NOAHS_ARK_DEV === '1' || !packaged
const exe = process.env.NOAHS_ARK_EXE || process.execPath
const version = process.env.NOAHS_ARK_VERSION || '2.0.5'

Reflect.set(process.versions, 'electron', process.versions.electron || '0.0.0')

function appDataDir(): string {
  if (process.platform === 'win32') {
    return process.env.APPDATA || path.join(homedir(), 'AppData', 'Roaming')
  }
  if (process.platform === 'darwin') return path.join(homedir(), 'Library', 'Application Support')
  return process.env.XDG_CONFIG_HOME || path.join(homedir(), '.config')
}

const paths = new Map<string, string>([
  ['home', homedir()],
  ['temp', tmpdir()],
  ['appData', appDataDir()],
  ['userData', path.join(appDataDir(), dev ? 'noahs-ark-dev' : 'noahs-ark')],
  ['sessionData', path.join(appDataDir(), dev ? 'noahs-ark-dev' : 'noahs-ark', 'cache')],
  ['exe', exe],
  ['documents', path.join(homedir(), 'Documents')],
  ['downloads', path.join(homedir(), 'Downloads')],
  ['desktop', path.join(homedir(), 'Desktop')],
  ['logs', path.join(appDataDir(), dev ? 'noahs-ark-dev' : 'noahs-ark', 'logs')]
])

if (packaged) {
  Reflect.set(process, 'resourcesPath', path.join(path.dirname(exe), 'resources'))
} else if (process.env.NOAHS_ARK_RESOURCES) {
  Reflect.set(process, 'resourcesPath', process.env.NOAHS_ARK_RESOURCES)
}

export const app = new EventEmitter() as EventEmitter & {
  isPackaged: boolean
  isReady: () => boolean
  whenReady: () => Promise<void>
  getPath: (name: string) => string
  setPath: (name: string, value: string) => void
  getVersion: () => string
  getName: () => string
  setName: (name: string) => void
  getLocale: () => string
  getAppPath: () => string
  quit: () => void
  exit: (code?: number) => void
  relaunch: () => void
  requestSingleInstanceLock: () => boolean
  setAppUserModelId: (id: string) => void
  setAsDefaultProtocolClient: (protocol: string, executable?: string, args?: string[]) => boolean
  getLoginItemSettings: () => { openAtLogin: boolean; status: string }
  setLoginItemSettings: (settings: { openAtLogin?: boolean }) => void
  disableHardwareAcceleration: () => void
  commandLine: { appendSwitch: (name: string, value?: string) => void }
  dock?: { isVisible: () => boolean; show: () => Promise<void>; hide: () => Promise<void> }
}

let ready = false
let didQuit = false
let relaunchOnQuit = false
const readyPromise = new Promise<void>((resolve) => {
  setImmediate(() => {
    ready = true
    resolve()
    app.emit('ready')
  })
})

Object.assign(app, {
  isPackaged: packaged,
  isReady: () => ready,
  whenReady: () => readyPromise,
  getPath: (name: string) => {
    const value = paths.get(name)
    if (!value) throw new Error(`Unknown path: ${name}`)
    return value
  },
  setPath: (name: string, value: string) => {
    paths.set(name, value)
    if (name === 'userData') process.env.NOAHS_ARK_USER_DATA = value
  },
  getVersion: () => version,
  getName: () => paths.get('name') || (dev ? 'noahs-ark-dev' : "Noah's Ark"),
  setName: (name: string) => {
    paths.set('name', name)
  },
  getLocale: () => Intl.DateTimeFormat().resolvedOptions().locale || 'en-US',
  getAppPath: () => (packaged ? path.dirname(exe) : process.cwd()),
  requestSingleInstanceLock: () => process.env.NOAHS_ARK_GOT_LOCK !== '0',
  setAppUserModelId: () => {},
  setAsDefaultProtocolClient: () => true,
  getLoginItemSettings: () => ({ openAtLogin: false, status: 'not-registered' }),
  setLoginItemSettings: () => {},
  disableHardwareAcceleration: () => {},
  commandLine: { appendSwitch: () => {} },
  quit: () => {
    if (didQuit) return
    const event = {
      defaultPrevented: false,
      preventDefault(): void {
        this.defaultPrevented = true
      }
    }
    app.emit('before-quit', event)
    if (event.defaultPrevented) return
    app.emit('will-quit')
    app.exit(0)
  },
  exit: (code = 0) => {
    if (didQuit) return
    didQuit = true
    void import('./control')
      .then(({ call, isHeadless }) => {
        if (isHeadless()) {
          process.exit(code)
          return
        }
        return call(relaunchOnQuit ? 'app.relaunch' : 'app.exit', {}).finally(() =>
          process.exit(code)
        )
      })
      .catch(() => process.exit(code))
    setTimeout(() => process.exit(code), 1500).unref()
  },
  relaunch: () => {
    relaunchOnQuit = true
  }
})

if (process.platform === 'darwin') {
  let visible = true
  app.dock = {
    isVisible: () => visible,
    show: async () => {
      visible = true
    },
    hide: async () => {
      visible = false
    }
  }
}
