import { mkdtempSync, rmSync, writeFileSync } from 'fs'
import { tmpdir } from 'os'
import { join } from 'path'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

let testDir = ''

const mocks = vi.hoisted(() => ({
  appConfig: {} as Record<string, unknown>,
  setPublicDNS: vi.fn(),
  recoverDNS: vi.fn(),
  patchMihomoConfig: vi.fn()
}))

vi.mock('../utils/dirs', () => ({
  controledMihomoConfigPath: () => join(testDir, 'mihomo.yaml')
}))
vi.mock('../utils/logger', () => ({
  createLogger: () => ({ info: vi.fn(), warn: vi.fn(), error: vi.fn() })
}))
vi.mock('../core/factory', () => ({ generateProfile: vi.fn() }))
vi.mock('../core/mihomoApi', () => ({
  patchMihomoConfig: mocks.patchMihomoConfig,
  startMihomoLogs: vi.fn()
}))
vi.mock('../core/dns', () => ({
  setPublicDNS: mocks.setPublicDNS,
  recoverDNS: mocks.recoverDNS
}))
vi.mock('../resolve/gistApi', () => ({ scheduleRuntimeConfigUpload: vi.fn() }))
vi.mock('./app', () => ({
  getAppConfig: () => Promise.resolve(mocks.appConfig),
  patchAppConfig: vi.fn()
}))

async function loadConfig(tunEnabled: boolean) {
  writeFileSync(
    join(testDir, 'mihomo.yaml'),
    `tun:\n  enable: ${tunEnabled}\ndns:\n  enable: true\n`
  )
  const mod = await import('./controledMihomo')
  await mod.getControledMihomoConfig(true)
  return mod
}

beforeEach(() => {
  testDir = mkdtempSync(join(tmpdir(), 'mihomo-party-controled-test-'))
  vi.clearAllMocks()
  mocks.appConfig = {}
  mocks.setPublicDNS.mockResolvedValue(undefined)
  mocks.recoverDNS.mockResolvedValue(undefined)
  mocks.patchMihomoConfig.mockResolvedValue(undefined)
})

afterEach(() => {
  rmSync(testDir, { recursive: true, force: true })
})

describe('TUN cannot be enabled', () => {
  it('ignores a request to enable TUN and does not change system DNS', async () => {
    const { patchControledMihomoConfig, getControledMihomoConfig } = await loadConfig(false)

    await patchControledMihomoConfig({ tun: { enable: true }, dns: { enable: true } })
    await new Promise((resolve) => setTimeout(resolve, 20))

    expect((await getControledMihomoConfig()).tun?.enable).toBe(false)
    expect(mocks.setPublicDNS).not.toHaveBeenCalled()
    expect(mocks.recoverDNS).not.toHaveBeenCalled()
  })

  it('turns a saved TUN config off and restores system DNS', async () => {
    const { patchControledMihomoConfig, getControledMihomoConfig } = await loadConfig(true)

    await patchControledMihomoConfig({ 'log-level': 'debug' })
    await vi.waitFor(() => expect(mocks.recoverDNS).toHaveBeenCalledOnce())

    expect(mocks.setPublicDNS).not.toHaveBeenCalled()
    expect((await getControledMihomoConfig()).tun?.enable).toBe(false)
  })

  it('still saves the config when restoring system DNS fails', async () => {
    const { patchControledMihomoConfig } = await loadConfig(true)
    mocks.recoverDNS.mockRejectedValueOnce(new Error('helper unavailable'))

    await expect(patchControledMihomoConfig({ 'log-level': 'info' })).resolves.toBeUndefined()
  })
})
