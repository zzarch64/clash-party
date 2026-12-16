import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest'

const CORE_DIR = '/Applications/Clash Party.app/Contents/Resources/sidecar'

const mocks = vi.hoisted(() => ({
  execFile: vi.fn(),
  stat: vi.fn(),
  readFile: vi.fn(),
  existsSync: vi.fn(),
  checkAdminPrivileges: vi.fn(),
  getAppConfig: vi.fn(),
  appExit: vi.fn(),
  disableSysProxySync: vi.fn()
}))

vi.mock('child_process', () => ({ execFile: mocks.execFile, exec: vi.fn() }))
vi.mock('fs/promises', () => ({
  stat: mocks.stat,
  readFile: mocks.readFile,
  readdir: vi.fn(),
  rm: vi.fn()
}))
vi.mock('fs', () => ({ existsSync: mocks.existsSync }))
vi.mock('electron', () => ({
  app: { exit: mocks.appExit },
  dialog: {},
  ipcMain: { emit: vi.fn() }
}))
vi.mock('../sys/sysproxy', () => ({ disableSysProxySync: mocks.disableSysProxySync }))
vi.mock('../config', () => ({
  getAppConfig: mocks.getAppConfig,
  getControledMihomoConfig: vi.fn(),
  patchControledMihomoConfig: vi.fn()
}))
vi.mock('../utils/dirs', () => ({
  dataDir: () => '/data',
  mihomoCoreDir: () => CORE_DIR,
  mihomoCorePath: (core: string) => `${CORE_DIR}/${core}`
}))
vi.mock('../utils/logger', () => ({
  managerLogger: { info: vi.fn(), debug: vi.fn(), warn: vi.fn(), error: vi.fn() }
}))
vi.mock('../sys/autoRun', () => ({ checkAutoRun: vi.fn(), enableAutoRun: vi.fn() }))
vi.mock('../../shared/i18n', () => ({ default: { t: (key: string) => key } }))
vi.mock('./admin', () => ({ checkAdminPrivileges: mocks.checkAdminPrivileges }))
vi.mock('./mihomoApi', () => ({ getAxios: vi.fn() }))

const originalPlatform = process.platform

function setPlatform(platform: NodeJS.Platform): void {
  Object.defineProperty(process, 'platform', { value: platform })
}

beforeEach(() => {
  vi.resetModules()
  mocks.execFile.mockReset()
  mocks.stat.mockReset()
  mocks.readFile
    .mockReset()
    .mockRejectedValue(Object.assign(new Error('ENOENT'), { code: 'ENOENT' }))
  mocks.existsSync.mockReset()
  mocks.checkAdminPrivileges.mockReset()
  mocks.getAppConfig.mockReset().mockResolvedValue({ core: 'mihomo' })
  mocks.appExit.mockReset()
  mocks.disableSysProxySync.mockReset()
})

afterEach(() => {
  setPlatform(originalPlatform)
})

describe('grantTunPermissions', () => {
  it.each(['win32', 'darwin', 'linux'] as const)('does not elevate on %s', async (platform) => {
    setPlatform(platform)
    const { grantTunPermissions, requestTunPermissions } = await import('./permissions')

    await expect(grantTunPermissions()).rejects.toThrow('TUN mode is not available')
    await expect(requestTunPermissions()).rejects.toThrow('TUN mode is not available')
    expect(mocks.execFile).not.toHaveBeenCalled()
  })
})

describe('checkMihomoCorePermissions', () => {
  it('reports setuid root cores as authorized and others as not', async () => {
    setPlatform('darwin')
    const { checkMihomoCorePermissions } = await import('./permissions')

    mocks.stat.mockResolvedValueOnce({ mode: 0o104755, uid: 0 })
    expect(await checkMihomoCorePermissions()).toBe(true)
    mocks.stat.mockResolvedValueOnce({ mode: 0o100755, uid: 0 })
    expect(await checkMihomoCorePermissions()).toBe(false)
    mocks.stat.mockRejectedValueOnce(new Error('ENOENT'))
    expect(await checkMihomoCorePermissions()).toBe(false)
  })
})

describe('restartAsAdmin', () => {
  it('refuses to relaunch with administrator rights', async () => {
    setPlatform('win32')
    const { restartAsAdmin } = await import('./permissions')

    await expect(restartAsAdmin(true)).rejects.toThrow('does not request administrator')
    await expect(restartAsAdmin(false)).rejects.toThrow('does not request administrator')
    expect(mocks.execFile).not.toHaveBeenCalled()
    expect(mocks.appExit).not.toHaveBeenCalled()
    expect(mocks.disableSysProxySync).not.toHaveBeenCalled()
  })
})

describe('waitForAdminRestartSource', () => {
  const originalArgv = process.argv
  let killSpy: ReturnType<typeof vi.spyOn>

  function gone(): never {
    throw Object.assign(new Error('kill ESRCH'), { code: 'ESRCH' })
  }

  beforeEach(() => {
    setPlatform('win32')
    killSpy = vi.spyOn(process, 'kill')
  })

  afterEach(() => {
    killSpy.mockRestore()
    process.argv = originalArgv
  })

  it('blocks until the instance that asked for the restart has exited', async () => {
    process.argv = ['Clash Party.exe', '--admin-restart-for-tun', '--admin-restart-wait-pid=4321']
    // Still running for two checks (one of them without access), then gone.
    killSpy
      .mockImplementationOnce(() => true)
      .mockImplementationOnce(() => {
        throw Object.assign(new Error('kill EPERM'), { code: 'EPERM' })
      })
      .mockImplementation(gone)
    const { waitForAdminRestartSource } = await import('./permissions')

    waitForAdminRestartSource()
    expect(killSpy.mock.calls).toEqual([
      [4321, 0],
      [4321, 0],
      [4321, 0]
    ])
  })

  it('gives up after the timeout when the old instance never exits', async () => {
    process.argv = ['Clash Party.exe', '--admin-restart-wait-pid=4321']
    killSpy.mockImplementation(() => true)
    const now = vi.spyOn(Date, 'now')
    let clock = 0
    // Each look at the clock moves it forward 4 seconds: the 10 second limit is hit quickly.
    now.mockImplementation(() => (clock += 4000))
    const { waitForAdminRestartSource } = await import('./permissions')

    waitForAdminRestartSource()
    expect(killSpy.mock.calls.length).toBeGreaterThan(0)
    expect(killSpy.mock.calls.length).toBeLessThan(4)
    now.mockRestore()
  })

  it.each([
    ['no wait argument', ['Clash Party.exe', '--admin-restart-for-tun']],
    ['an invalid process id', ['Clash Party.exe', '--admin-restart-wait-pid=abc']],
    ['a zero process id', ['Clash Party.exe', '--admin-restart-wait-pid=0']]
  ])('does not wait with %s', async (_name, argv) => {
    process.argv = argv
    const { waitForAdminRestartSource } = await import('./permissions')

    waitForAdminRestartSource()
    expect(killSpy).not.toHaveBeenCalled()
  })

  it('does nothing on other platforms', async () => {
    setPlatform('darwin')
    process.argv = ['Clash Party', '--admin-restart-wait-pid=4321']
    const { waitForAdminRestartSource } = await import('./permissions')

    waitForAdminRestartSource()
    expect(killSpy).not.toHaveBeenCalled()
  })
})

describe('checkHighPrivilegeCore on Windows', () => {
  type ExecCallback = (error: Error | null, result?: { stdout: string; stderr: string }) => void

  function row(image: string, pid: number, session: number): string {
    return `"${image}","${pid}","${session === 0 ? 'Services' : 'Console'}","${session}","12,345 K"`
  }

  function mockCommands(tasklist: string[], getProcess: object[]): void {
    mocks.execFile.mockImplementation(
      (file: string, _args: string[], _options: unknown, cb: ExecCallback) => {
        const stdout = file === 'tasklist' ? tasklist.join('\r\n') : JSON.stringify(getProcess)
        cb(null, { stdout, stderr: '' })
      }
    )
  }

  function powershellCalls(): unknown[][] {
    return mocks.execFile.mock.calls.filter((call) => call[0] === 'powershell')
  }

  beforeEach(() => {
    setPlatform('win32')
    mocks.existsSync.mockReturnValue(true)
    mocks.checkAdminPrivileges.mockResolvedValue(false)
  })

  it("ignores another signed-in user's core", async () => {
    // A standard user cannot read the Path of an administrator's processes, which made
    // the administrator's normal core look like an elevated one in this session.
    mockCommands(
      [
        row('Clash Party.exe', process.pid, 2),
        row('mihomo.exe', 4321, 1),
        // A disconnected session has an empty session name.
        '"mihomo.exe","5678","","3","12,345 K"'
      ],
      [{ Name: 'mihomo', Id: 4321, Path: null }]
    )
    const { checkHighPrivilegeCore } = await import('./permissions')

    expect(await checkHighPrivilegeCore()).toBe(false)
    expect(powershellCalls()).toHaveLength(0)
  })

  it('still detects an elevated core in the current session', async () => {
    mockCommands(
      [
        row('Clash Party.exe', process.pid, 1),
        row('mihomo.exe', 4321, 1),
        row('mihomo.exe', 99, 2)
      ],
      [{ Name: 'mihomo', Id: 4321, Path: null }]
    )
    const { checkHighPrivilegeCore } = await import('./permissions')

    expect(await checkHighPrivilegeCore()).toBe(true)
    expect(powershellCalls()[0][1]).toContain(
      'Get-Process -Id 4321 -ErrorAction SilentlyContinue | Select-Object Name,Id,Path | ConvertTo-Json -Compress'
    )
  })

  it('still detects a core running in the services session', async () => {
    mockCommands(
      [row('Clash Party.exe', process.pid, 1), row('mihomo.exe', 4321, 0)],
      [{ Name: 'mihomo', Id: 4321, Path: null }]
    )
    const { checkHighPrivilegeCore } = await import('./permissions')

    expect(await checkHighPrivilegeCore()).toBe(true)
  })

  it('falls back to every core when its own session cannot be found', async () => {
    mockCommands([row('mihomo.exe', 4321, 1)], [{ Name: 'mihomo', Id: 4321, Path: null }])
    const { checkHighPrivilegeCore } = await import('./permissions')

    expect(await checkHighPrivilegeCore()).toBe(true)
  })

  it('gives the full process scan enough time on a slow machine (#2322)', async () => {
    mockCommands([row('Clash Party.exe', process.pid, 1)], [])
    const { checkHighPrivilegeCore } = await import('./permissions')

    await checkHighPrivilegeCore()
    const scan = mocks.execFile.mock.calls.find(
      (call) => call[0] === 'tasklist' && !(call[1] as string[]).includes('/FI')
    )
    expect((scan?.[2] as { timeout: number }).timeout).toBeGreaterThanOrEqual(10000)
  })

  describe("lightweight mode's core.pid (#2322)", () => {
    let killSpy: ReturnType<typeof vi.spyOn>

    afterEach(() => {
      killSpy.mockRestore()
    })

    function mockPidFileCore(pid: number, killError?: string): void {
      mocks.readFile.mockResolvedValue(`${pid}\n`)
      killSpy = vi.spyOn(process, 'kill').mockImplementation(() => {
        if (killError) throw Object.assign(new Error(killError), { code: killError })
        return true
      })
    }

    it('detects the elevated core even when the full process scan times out', async () => {
      // A standard user gets EPERM when probing an elevated process; it is alive, not gone.
      mockPidFileCore(13848, 'EPERM')
      mocks.execFile.mockImplementation(
        (_file: string, args: string[], _options: unknown, cb: ExecCallback) => {
          if (args.includes('/FI')) {
            cb(null, { stdout: '"mihomo-smart.exe","13848","Console","1","50,000 K"', stderr: '' })
          } else {
            cb(new Error('Command failed: tasklist /FO CSV /NH'))
          }
        }
      )
      const { checkHighPrivilegeCore } = await import('./permissions')

      expect(await checkHighPrivilegeCore()).toBe(true)
      expect(mocks.readFile).toHaveBeenCalledWith(expect.stringContaining('core.pid'), 'utf-8')
      expect(killSpy).toHaveBeenCalledWith(13848, 0)
      // the PID lookup must not give up sooner than the full list took on the reporter's machine
      const lookup = mocks.execFile.mock.calls.find((call) => (call[1] as string[]).includes('/FI'))
      expect((lookup?.[2] as { timeout: number }).timeout).toBeGreaterThanOrEqual(5000)
    })

    it('does not treat a PID reused by another program as the core', async () => {
      mockPidFileCore(13848, 'EPERM')
      mocks.execFile.mockImplementation(
        (_file: string, args: string[], _options: unknown, cb: ExecCallback) => {
          if (args.includes('/FI')) {
            cb(null, { stdout: '"svchost.exe","13848","Services","0","9,000 K"', stderr: '' })
          } else {
            cb(null, { stdout: row('Clash Party.exe', process.pid, 1), stderr: '' })
          }
        }
      )
      const { checkHighPrivilegeCore } = await import('./permissions')

      expect(await checkHighPrivilegeCore()).toBe(false)
    })

    it('ignores a core it can still signal (same privileges) or one that has exited', async () => {
      for (const killError of [undefined, 'ESRCH']) {
        mockPidFileCore(13848, killError)
        mockCommands([row('Clash Party.exe', process.pid, 1)], [])
        const { checkHighPrivilegeCore } = await import('./permissions')

        expect(await checkHighPrivilegeCore()).toBe(false)
        expect(
          mocks.execFile.mock.calls.some((call) => (call[1] as string[]).includes('/FI'))
        ).toBe(false)
        killSpy.mockRestore()
        mocks.execFile.mockClear()
      }
    })
  })
})
