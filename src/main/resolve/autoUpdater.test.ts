import path from 'path'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const h = vi.hoisted(() => ({
  spawn: vi.fn(),
  unref: vi.fn(),
  openPath: vi.fn(),
  quit: vi.fn(),
  checkAdminPrivileges: vi.fn(),
  getAppConfig: vi.fn(),
  getControledMihomoConfig: vi.fn(),
  existsSync: vi.fn(),
  info: vi.fn(),
  warn: vi.fn(),
  error: vi.fn(),
  get: vi.fn()
}))

vi.mock('electron', () => ({
  app: { getVersion: () => '2.0.0', quit: h.quit },
  shell: { openPath: h.openPath }
}))
vi.mock('child_process', () => ({ spawn: h.spawn, exec: vi.fn(), execSync: vi.fn() }))
vi.mock('fs', () => ({ existsSync: h.existsSync }))
vi.mock('fs/promises', () => ({ copyFile: vi.fn(), rm: vi.fn(async () => {}), writeFile: vi.fn() }))
vi.mock('os', () => ({ default: { release: () => '10.0.22631' } }))
vi.mock('i18next', () => ({ default: { t: (key: string) => key } }))
vi.mock('../window', () => ({ mainWindow: null }))
vi.mock('../utils/logger', () => ({
  appLogger: { info: h.info, warn: h.warn, error: h.error }
}))
vi.mock('../utils/dirs', () => ({
  dataDir: () => '/updates',
  exeDir: () => '/app',
  exePath: () => '/app/app.exe',
  isPortable: () => false,
  resourcesFilesDir: () => '/resources'
}))
vi.mock('../config', () => ({
  getAppConfig: h.getAppConfig,
  getControledMihomoConfig: h.getControledMihomoConfig
}))
vi.mock('../core/manager', () => ({ checkAdminPrivileges: h.checkAdminPrivileges }))
vi.mock('../utils/chromeRequest', () => ({ get: h.get }))

let autoUpdater: typeof import('./autoUpdater')
const platformDescriptor = Object.getOwnPropertyDescriptor(process, 'platform')

function setPlatform(platform: NodeJS.Platform): void {
  Object.defineProperty(process, 'platform', { value: platform, configurable: true })
}

function portableArchive(version: string): string {
  return path.join('/updates', `clash-party-windows-${version}-${process.arch}-portable.7z`)
}

beforeEach(async () => {
  vi.resetModules()
  vi.resetAllMocks()
  setPlatform('win32')
  h.existsSync.mockReturnValue(true)
  h.getAppConfig.mockResolvedValue({})
  h.getControledMihomoConfig.mockResolvedValue({ 'mixed-port': 7890 })
  h.checkAdminPrivileges.mockResolvedValue(true)
  h.spawn.mockReturnValue({ unref: h.unref })
  h.unref.mockReturnValue(undefined)
  h.openPath.mockResolvedValue('')
  h.quit.mockReturnValue(undefined)
  h.info.mockResolvedValue(undefined)
  h.warn.mockResolvedValue(undefined)
  h.error.mockResolvedValue(undefined)
  autoUpdater = await import('./autoUpdater')
})

afterEach(() => {
  if (platformDescriptor) {
    Object.defineProperty(process, 'platform', platformDescriptor)
  }
})

describe('downloadAndInstallUpdate on Windows', () => {
  it('extracts the portable archive without requesting administrator rights', async () => {
    await autoUpdater.downloadAndInstallUpdate('1.2.3')

    const [command, args, options] = h.spawn.mock.calls[0]
    expect(command).toBe('cmd')
    expect(args[1]).toContain('7za.exe')
    expect(args[1]).toContain(portableArchive('1.2.3'))
    expect(String(args[1])).not.toMatch(/RunAs/i)
    expect(options).toMatchObject({ shell: true, detached: true })
    expect(h.unref).toHaveBeenCalledTimes(1)
    expect(h.quit).toHaveBeenCalledTimes(1)
    expect(h.openPath).not.toHaveBeenCalled()
  })

  it('does not launch an installer when extracting the archive fails', async () => {
    h.spawn.mockImplementation(() => {
      throw new Error('spawn failed')
    })

    await expect(autoUpdater.downloadAndInstallUpdate('1.2.3')).rejects.toThrow('spawn failed')
    expect(h.openPath).not.toHaveBeenCalled()
    expect(h.quit).not.toHaveBeenCalled()
  })
})
