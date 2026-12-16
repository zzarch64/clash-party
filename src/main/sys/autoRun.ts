import { mkdir, readFile, rm, writeFile } from 'fs/promises'
import { exec, execFile } from 'child_process'
import { existsSync } from 'fs'
import { promisify } from 'util'
import path from 'path'
import { app } from 'electron'
import { dataDir, exePath, homeDir } from '../utils/dirs'
import { managerLogger } from '../utils/logger'

const appName = 'noahs-ark'
// 1.8.2 及更早版本的开机任务不直接启动应用，而是让数据目录里的 mihomo-party-run.exe 去启动当时的 exe。
// exe 改名或换了安装位置后，这个程序找不到文件，就会在每次开机时弹出 "file does not exist"。
const legacyRunnerName = 'mihomo-party-run.exe'
// 1.x 通过 AppleScript 往 System Events 写登录项，这些旧条目不受 Service Management 管理，
// 升级后必须单独清理，否则会与新登录项同时生效导致开机启动两次。
const darwinLegacyLoginItemNames = ["Noah's Ark", 'Clash Party', 'Mihomo Party']

// 旧登录项清理属于尽力而为：条目不存在、或系统未授予自动化权限时都直接忽略。
async function removeDarwinLegacyLoginItems(): Promise<void> {
  const names = [
    ...new Set([path.basename(exePath().split('.app')[0]), ...darwinLegacyLoginItemNames])
  ]
  const condition = names.map((name) => `name is ${JSON.stringify(name)}`).join(' or ')
  const script = `tell application "System Events" to delete (every login item where ${condition})`
  try {
    await promisify(execFile)('/usr/bin/osascript', ['-e', script])
  } catch (error) {
    await managerLogger.info('No legacy macOS login item removed', error)
  }
}

const windowsRunKey = 'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run'

// 旧版用计划任务开机启动，创建和删除都会弹出 UAC。便携版只使用当前用户的注册表项。
// 删除已有任务时不提权：删不掉就留下，不再弹管理员窗口。
async function deleteScheduledTask(): Promise<void> {
  try {
    await promisify(exec)(`%SystemRoot%\\System32\\schtasks.exe /delete /tn "${appName}" /f`, {
      windowsHide: true
    })
  } catch (error) {
    await managerLogger.info('Scheduled task was not removed without elevation', error)
  }
}

// 删除旧版的启动程序。便携版不再改写计划任务。
export async function cleanupLegacyAutoRun(): Promise<void> {
  if (process.platform !== 'win32') return
  // 便携版和安装版的数据目录不同，旧程序也可能留在安装版的数据目录里
  const runners = [...new Set([dataDir(), path.join(app.getPath('appData'), appName)])]
    .map((dir) => path.join(dir, 'tasks', legacyRunnerName))
    .filter((runner) => existsSync(runner))
  for (const runner of runners) {
    try {
      await rm(runner, { force: true })
      await managerLogger.info(`Removed legacy auto-run runner: ${runner}`)
    } catch (error) {
      await managerLogger.warn('Failed to remove legacy auto-run runner:', error)
    }
  }
}

export async function checkAutoRun(): Promise<boolean> {
  if (process.platform === 'win32') {
    try {
      const { stdout } = await promisify(execFile)('reg', ['query', windowsRunKey, '/v', appName])
      return stdout.includes(appName)
    } catch {
      return false
    }
  }

  if (process.platform === 'darwin') {
    return app.getLoginItemSettings().openAtLogin
  }

  if (process.platform === 'linux') {
    return existsSync(path.join(homeDir, '.config', 'autostart', `${appName}.desktop`))
  }
  return false
}

export async function enableAutoRun(): Promise<void> {
  if (process.platform === 'win32') {
    await deleteScheduledTask()
    const regValue = `"${exePath()}"`
    await promisify(execFile)('reg', [
      'add',
      windowsRunKey,
      '/v',
      appName,
      '/t',
      'REG_SZ',
      '/d',
      regValue,
      '/f'
    ])
    await managerLogger.info('Registry auto-run entry created')
  }
  if (process.platform === 'darwin') {
    await removeDarwinLegacyLoginItems()
    app.setLoginItemSettings({ openAtLogin: true })
    const { openAtLogin, status } = app.getLoginItemSettings()
    if (!openAtLogin) {
      throw new Error(`Failed to register login item${status ? ` (${status})` : ''}`)
    }
  }
  if (process.platform === 'linux') {
    let desktop = `
[Desktop Entry]
Name=Noah's Ark
Exec=${exePath()} %U
Terminal=false
Type=Application
Icon=noahs-ark
StartupWMClass=noahs-ark
Comment=Noah's Ark
Categories=Utility;
`

    if (existsSync(`/usr/share/applications/${appName}.desktop`)) {
      desktop = await readFile(`/usr/share/applications/${appName}.desktop`, 'utf8')
    }
    const autostartDir = path.join(homeDir, '.config', 'autostart')
    if (!existsSync(autostartDir)) {
      await mkdir(autostartDir, { recursive: true })
    }
    const desktopFilePath = path.join(autostartDir, `${appName}.desktop`)
    await writeFile(desktopFilePath, desktop)
  }
}

export async function disableAutoRun(): Promise<void> {
  if (process.platform === 'win32') {
    await deleteScheduledTask()
    try {
      await promisify(execFile)('reg', ['delete', windowsRunKey, '/v', appName, '/f'])
    } catch {
      // 注册表项可能不存在
    }
  }
  if (process.platform === 'darwin') {
    app.setLoginItemSettings({ openAtLogin: false })
    await removeDarwinLegacyLoginItems()
  }
  if (process.platform === 'linux') {
    const desktopFilePath = path.join(homeDir, '.config', 'autostart', `${appName}.desktop`)
    await rm(desktopFilePath)
  }
}
