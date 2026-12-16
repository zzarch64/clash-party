import path from 'path'
import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest'

const APP_DATA = 'C:\\Users\\me\\AppData\\Roaming'
const DATA_DIR = path.join(APP_DATA, 'mihomo-party')
const PORTABLE_DATA_DIR = 'D:\\Clash Party\\data'
const RUNNER = path.join(DATA_DIR, 'tasks', 'mihomo-party-run.exe')

const mocks = vi.hoisted(() => ({
  exec: vi.fn(),
  execFile: vi.fn(),
  existsSync: vi.fn(),
  rm: vi.fn(),
  writeFile: vi.fn(),
  dataDir: ''
}))

vi.mock('child_process', () => ({ exec: mocks.exec, execFile: mocks.execFile }))
vi.mock('fs', () => ({ existsSync: mocks.existsSync }))
vi.mock('fs/promises', () => ({
  mkdir: vi.fn(),
  readFile: vi.fn(),
  rm: mocks.rm,
  writeFile: mocks.writeFile
}))
vi.mock('electron', () => ({ app: { getPath: () => APP_DATA } }))
vi.mock('../utils/dirs', () => ({
  dataDir: () => mocks.dataDir,
  exePath: () => 'D:\\Clash Party\\Clash Party.exe',
  homeDir: 'C:\\Users\\me'
}))
vi.mock('../utils/logger', () => ({
  managerLogger: { info: vi.fn(), debug: vi.fn(), warn: vi.fn(), error: vi.fn() }
}))

type ExecCallback = (error: Error | null, result?: { stdout: string; stderr: string }) => void

function mockWindows(registry = false): void {
  mocks.exec.mockImplementation((command: string, ...rest: unknown[]) => {
    const cb = rest[rest.length - 1] as ExecCallback
    if (command.includes('RunAs')) cb(new Error('elevation must not be requested'))
    else cb(null, { stdout: '', stderr: '' })
  })
  mocks.execFile.mockImplementation((_file: string, args: string[], cb: ExecCallback) => {
    if (args[0] === 'query' && !registry) cb(new Error('not found'))
    else cb(null, { stdout: registry ? 'mihomo-party    REG_SZ    "x"' : '', stderr: '' })
  })
}

function commands(): string[] {
  return [
    ...mocks.exec.mock.calls.map((call) => call[0] as string),
    ...mocks.execFile.mock.calls.map((call) => (call[1] as string[]).join(' '))
  ]
}

const originalPlatform = process.platform

beforeEach(() => {
  vi.resetModules()
  for (const mock of Object.values(mocks)) if (typeof mock === 'function') mock.mockReset()
  mocks.dataDir = DATA_DIR
  mocks.rm.mockResolvedValue(undefined)
  mocks.writeFile.mockResolvedValue(undefined)
  Object.defineProperty(process, 'platform', { value: 'win32' })
})

afterEach(() => {
  Object.defineProperty(process, 'platform', { value: originalPlatform })
})

describe('checkAutoRun on Windows', () => {
  it('reports the current-user Run key as enabled', async () => {
    mockWindows(true)
    const { checkAutoRun } = await import('./autoRun')
    expect(await checkAutoRun()).toBe(true)
  })

  it('reports disabled when the Run key is absent', async () => {
    mockWindows(false)
    const { checkAutoRun } = await import('./autoRun')
    expect(await checkAutoRun()).toBe(false)
    expect(commands().some((command) => command.includes('schtasks'))).toBe(false)
  })
})

describe('cleanupLegacyAutoRun', () => {
  it('removes the old runner without asking for admin rights', async () => {
    mockWindows()
    mocks.existsSync.mockImplementation((file: string) => file === RUNNER)
    const { cleanupLegacyAutoRun } = await import('./autoRun')

    await cleanupLegacyAutoRun()
    expect(mocks.rm).toHaveBeenCalledWith(RUNNER, { force: true })
    expect(commands().some((command) => /RunAs|schtasks \/create/i.test(command))).toBe(false)
  })

  it('also removes the runner left in the installed data folder when running portable', async () => {
    mocks.dataDir = PORTABLE_DATA_DIR
    mockWindows()
    mocks.existsSync.mockImplementation((file: string) => file === RUNNER)
    const { cleanupLegacyAutoRun } = await import('./autoRun')

    await cleanupLegacyAutoRun()
    expect(mocks.rm).toHaveBeenCalledWith(RUNNER, { force: true })
  })
})

describe('enableAutoRun on Windows', () => {
  it('writes the current-user Run key and does not request elevation', async () => {
    mockWindows()
    const { enableAutoRun } = await import('./autoRun')

    await enableAutoRun()
    const regAdd = mocks.execFile.mock.calls.find((call) => call[1][0] === 'add')
    expect(regAdd?.[1]).toEqual(
      expect.arrayContaining([
        'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run',
        '/v',
        'mihomo-party',
        '/d',
        '"D:\\Clash Party\\Clash Party.exe"'
      ])
    )
    expect(commands().some((command) => command.includes('RunAs'))).toBe(false)
    expect(commands().some((command) => command.includes('/create'))).toBe(false)
    expect(commands().some((command) => command.includes('schtasks.exe /delete'))).toBe(true)
  })
})

describe('disableAutoRun on Windows', () => {
  it('removes the Run key without requesting elevation', async () => {
    mockWindows()
    const { disableAutoRun } = await import('./autoRun')

    await disableAutoRun()
    const regDelete = mocks.execFile.mock.calls.find((call) => call[1][0] === 'delete')
    expect(regDelete?.[1]).toEqual(
      expect.arrayContaining([
        'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run',
        '/v',
        'mihomo-party'
      ])
    )
    expect(commands().some((command) => command.includes('RunAs'))).toBe(false)
  })
})
