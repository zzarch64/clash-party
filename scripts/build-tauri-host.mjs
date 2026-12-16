import { spawnSync } from 'child_process'
import { build } from 'esbuild'
import { cpSync, mkdirSync } from 'fs'
import path from 'path'
import { createRequire } from 'module'

const vite = spawnSync('pnpm', ['exec', 'vite', 'build'], { stdio: 'inherit' })
if (vite.status !== 0) process.exit(vite.status || 1)

const root = process.cwd()
const outDir = path.join(root, 'out', 'host')
mkdirSync(outDir, { recursive: true })

const asset = {
  name: 'asset-path',
  setup(builder) {
    builder.onResolve({ filter: /\?asset$/ }, (args) => {
      const specifier = args.path.replace(/\?asset$/, '')
      return { path: path.resolve(path.dirname(args.importer), specifier), namespace: 'asset' }
    })
    builder.onLoad({ filter: /.*/, namespace: 'asset' }, (args) => ({
      contents: `export default ${JSON.stringify(args.path)}`,
      loader: 'js'
    }))
  }
}

const nodeWorker = {
  name: 'node-worker',
  setup(builder) {
    builder.onResolve({ filter: /\?nodeWorker$/ }, (args) => ({
      path: path.resolve(path.dirname(args.importer), args.path.replace(/\?nodeWorker$/, '')),
      namespace: 'node-worker'
    }))
    builder.onLoad({ filter: /.*/, namespace: 'node-worker' }, async (args) => {
      const outfile = path.join(outDir, 'database-worker.cjs')
      await build({
        entryPoints: [args.path],
        outfile,
        bundle: true,
        platform: 'node',
        format: 'cjs',
        define: { __LEGACY_BUILD__: 'false' },
        logLevel: 'warning'
      })
      return {
        contents: `import { Worker } from 'node:worker_threads'
import path from 'node:path'
export default function createWorker(options = {}) {
  return new Worker(path.join(path.dirname(process.argv[1]), 'database-worker.cjs'), options)
}
`,
        loader: 'js'
      }
    })
  }
}

await build({
  entryPoints: [path.join(root, 'src/main/index.ts')],
  outfile: path.join(outDir, 'index.cjs'),
  bundle: true,
  platform: 'node',
  format: 'cjs',
  target: 'node22',
  define: { __LEGACY_BUILD__: 'false' },
  alias: {
    electron: path.join(root, 'src/host/electron-shim.ts'),
    'electron-window-state': path.join(root, 'src/host/window-state.ts')
  },
  external: ['sysproxy-rs', 'bufferutil', 'utf-8-validate'],
  plugins: [asset, nodeWorker],
  logLevel: 'warning',
  banner: {
    js: "process.env.NOAHS_ARK_HOST = 'tauri';"
  }
})

cpSync(path.join(root, 'src/host/sync-worker.cjs'), path.join(outDir, 'sync-worker.cjs'))

const require = createRequire(import.meta.url)
const sysproxy = path.dirname(require.resolve('sysproxy-rs'))
const sysproxyOut = path.join(outDir, 'node_modules', 'sysproxy-rs')
mkdirSync(sysproxyOut, { recursive: true })
cpSync(sysproxy, sysproxyOut, { recursive: true })

console.log(`Built Tauri host at ${outDir}`)
