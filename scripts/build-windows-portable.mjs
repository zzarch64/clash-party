import { spawnSync } from 'child_process'
import { platform } from 'os'

if (platform() === 'win32') {
  const built = spawnSync('pnpm', ['exec', 'tauri', 'build', '--no-bundle'], {
    stdio: 'inherit',
    shell: true
  })
  if (built.status !== 0) process.exit(built.status || 1)
  const assembled = spawnSync(process.execPath, ['scripts/assemble-portable.mjs'], {
    stdio: 'inherit'
  })
  process.exit(assembled.status || 0)
}

const cargo = spawnSync(
  'cargo',
  [
    'xwin',
    'build',
    '--release',
    '--manifest-path',
    'src-tauri/Cargo.toml',
    '--target',
    'x86_64-pc-windows-msvc'
  ],
  { stdio: 'inherit' }
)

if (cargo.status !== 0) {
  console.error(
    'Windows x64 cross-compilation is unavailable in this environment. Build NoahsArk.exe on Windows with `pnpm exec tauri build --bundles none --target x86_64-pc-windows-msvc`, then run `node scripts/assemble-portable.mjs`.'
  )
  process.exit(cargo.status || 1)
}

const assembled = spawnSync('node', ['scripts/assemble-portable.mjs'], {
  stdio: 'inherit',
  env: { ...process.env, CARGO_BUILD_TARGET: 'x86_64-pc-windows-msvc' }
})
process.exit(assembled.status || 0)
