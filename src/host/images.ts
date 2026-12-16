import { readFileSync, existsSync } from 'fs'
import path from 'path'

export interface NativeImageLike {
  isEmpty(): boolean
  getSize(): { width: number; height: number }
  resize(options: { width?: number; height?: number; quality?: string }): NativeImageLike
  toDataURL(): string
  toPNG(): Buffer
  setTemplateImage(flag: boolean): void
  addRepresentation(options: { scaleFactor?: number; buffer?: Buffer }): void
  filePath?: string
}

function pngSize(buffer: Buffer): { width: number; height: number } | null {
  if (buffer.length < 24 || buffer.toString('ascii', 1, 4) !== 'PNG') return null
  return { width: buffer.readUInt32BE(16), height: buffer.readUInt32BE(20) }
}

function mimeFor(filePath: string | undefined, buffer: Buffer | null): string {
  const ext = filePath ? path.extname(filePath).toLowerCase() : ''
  if (ext === '.jpg' || ext === '.jpeg') return 'image/jpeg'
  if (ext === '.gif') return 'image/gif'
  if (ext === '.webp') return 'image/webp'
  if (ext === '.ico') return 'image/x-icon'
  if (ext === '.svg') return 'image/svg+xml'
  if (buffer && buffer.toString('ascii', 1, 4) === 'PNG') return 'image/png'
  return 'application/octet-stream'
}

class NativeImage implements NativeImageLike {
  private buffer: Buffer | null
  filePath?: string
  private template = false

  constructor(buffer: Buffer | null, filePath?: string) {
    this.buffer = buffer
    this.filePath = filePath
  }

  isEmpty(): boolean {
    return !this.buffer || this.buffer.length === 0
  }

  getSize(): { width: number; height: number } {
    if (!this.buffer) return { width: 0, height: 0 }
    return pngSize(this.buffer) || { width: 16, height: 16 }
  }

  resize(): NativeImageLike {
    return this
  }

  toDataURL(): string {
    if (!this.buffer) return ''
    return `data:${mimeFor(this.filePath, this.buffer)};base64,${this.buffer.toString('base64')}`
  }

  toPNG(): Buffer {
    return this.buffer || Buffer.alloc(0)
  }

  setTemplateImage(flag: boolean): void {
    this.template = flag
  }

  addRepresentation(options: { buffer?: Buffer }): void {
    if (options.buffer && options.buffer.length > 0) this.buffer = options.buffer
  }

  isTemplate(): boolean {
    return this.template
  }
}

function fromFile(filePath: string): NativeImage {
  if (!filePath || !existsSync(filePath)) return new NativeImage(null, filePath)
  try {
    return new NativeImage(readFileSync(filePath), filePath)
  } catch {
    return new NativeImage(null, filePath)
  }
}

export const nativeImage = {
  createFromPath(filePath: string): NativeImage {
    return fromFile(filePath)
  },
  createFromBuffer(buffer: Buffer): NativeImage {
    return new NativeImage(buffer)
  },
  createFromDataURL(dataUrl: string): NativeImage {
    const match = /^data:[^,]*,(.*)$/s.exec(dataUrl)
    if (!match) return new NativeImage(null)
    return new NativeImage(Buffer.from(match[1], 'base64'))
  },
  createEmpty(): NativeImage {
    return new NativeImage(null)
  }
}

export function imagePayload(image: string | NativeImageLike): {
  iconPath?: string
  iconBase64?: string
} {
  if (typeof image === 'string') return { iconPath: image }
  if (image.filePath && existsSync(image.filePath)) return { iconPath: image.filePath }
  const png = image.toPNG()
  if (!png.length) return {}
  return { iconBase64: png.toString('base64') }
}
