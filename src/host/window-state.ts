import { mkdirSync, writeFileSync } from 'fs'
import path from 'path'

interface Bounds {
  x?: number
  y?: number
  width?: number
  height?: number
}

export default function windowStateKeeper(options: { file?: string } = {}): {
  x?: number
  y?: number
  width: number
  height: number
  manage: (win: {
    on: (event: string, listener: () => void) => void
    getBounds?: () => Bounds
  }) => void
  saveState: (win: { getBounds?: () => Bounds }) => void
} {
  const file = options.file || 'window-state.json'
  const save = (bounds?: Bounds): void => {
    const dir = process.env.NOAHS_ARK_USER_DATA
    if (!dir || !bounds) return
    try {
      mkdirSync(dir, { recursive: true })
      writeFileSync(path.join(dir, file), JSON.stringify(bounds))
    } catch {
      // The floating window has its own restore path.
    }
  }
  return {
    x: undefined,
    y: undefined,
    width: 800,
    height: 600,
    manage(win) {
      const persist = (): void => save(win.getBounds?.())
      win.on('resize', persist)
      win.on('move', persist)
      win.on('close', persist)
    },
    saveState(win) {
      save(win.getBounds?.())
    }
  }
}
