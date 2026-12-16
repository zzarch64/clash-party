import { cpSync, existsSync, mkdirSync, readFileSync, rmSync } from 'fs'
import path from 'path'
import { spawnSync } from 'child_process'

const root = process.cwd()
const version = JSON.parse(readFileSync(path.join(root, 'package.json'), 'utf8')).version
const target = process.env.CARGO_BUILD_TARGET || ''
const targetDir = target
  ? path.join(root, 'src-tauri', 'target', target)
  : path.join(root, 'src-tauri', 'target')
const candidates = [
  path.join(targetDir, 'release', 'NoahsArk.exe'),
  path.join(targetDir, 'release', 'noahs-ark.exe'),
  path.join(targetDir, 'release', 'NoahsArk'),
  path.join(targetDir, 'release', 'noahs-ark'),
  path.join(targetDir, 'debug', 'NoahsArk.exe'),
  path.join(targetDir, 'debug', 'noahs-ark.exe'),
  path.join(targetDir, 'debug', 'NoahsArk'),
  path.join(targetDir, 'debug', 'noahs-ark')
]
const binary = candidates.find((candidate) => existsSync(candidate))
if (!binary) {
  console.error('No Tauri binary found. Run `pnpm exec tauri build --no-bundle` first.')
  process.exit(1)
}
const windows = binary.endsWith('.exe') || target.includes('windows')
const platform = windows ? 'windows' : process.platform
const exeName = windows ? 'NoahsArk.exe' : 'NoahsArk'

const folderName = `noahs-ark-${platform}-${process.arch}-portable`
const output = path.join(root, 'dist', folderName)
rmSync(output, { recursive: true, force: true })
mkdirSync(output, { recursive: true })
cpSync(binary, path.join(output, exeName))
if (process.platform !== 'win32') spawnSync('chmod', ['755', path.join(output, exeName)])

const host = path.join(root, 'out', 'host')
const core = path.join(output, 'core')
mkdirSync(path.join(core, 'node_modules'), { recursive: true })
for (const file of ['index.cjs', 'database-worker.cjs', 'sync-worker.cjs']) {
  cpSync(path.join(host, file), path.join(core, file))
}
cpSync(
  path.join(host, 'node_modules', 'sysproxy-rs'),
  path.join(core, 'node_modules', 'sysproxy-rs'),
  {
    recursive: true
  }
)
cpSync(path.join(root, 'extra'), path.join(output, 'resources'), { recursive: true })
cpSync(path.join(root, 'build', 'PORTABLE'), path.join(output, 'PORTABLE'))

const bundledNode = windows ? path.join(root, 'dist', 'node.exe') : process.execPath
const nodeName = windows ? 'node.exe' : 'node'
if (existsSync(bundledNode)) cpSync(bundledNode, path.join(output, nodeName))

const archiveBase = path.join(root, 'dist', `${folderName}`)
spawnSync(
  'tar',
  ['-C', path.dirname(output), '-czf', `${archiveBase}.tar.gz`, path.basename(output)],
  {
    stdio: 'inherit'
  }
)
const sevenZip = spawnSync('7z', ['a', '-t7z', `${archiveBase}.7z`, output], { stdio: 'inherit' })
if (sevenZip.status !== 0) {
  console.log('7z is not available; the .tar.gz archive was still created')
}
console.log(`${output} (${version})`)
