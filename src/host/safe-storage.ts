import { createCipheriv, createDecipheriv, randomBytes } from 'crypto'
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'fs'
import path from 'path'
import { app } from './app'

function keyFile(): string {
  return path.join(app.getPath('userData'), 'vault.key')
}

function key(): Buffer {
  const file = keyFile()
  if (existsSync(file)) return readFileSync(file)
  const created = randomBytes(32)
  mkdirSync(path.dirname(file), { recursive: true })
  writeFileSync(file, created, { mode: 0o600 })
  return created
}

function encrypt(plain: string): Buffer {
  const iv = randomBytes(12)
  const cipher = createCipheriv('aes-256-gcm', key(), iv)
  const encrypted = Buffer.concat([cipher.update(plain, 'utf8'), cipher.final()])
  return Buffer.concat([Buffer.from('NA01'), iv, cipher.getAuthTag(), encrypted])
}

function decrypt(payload: Buffer): string {
  const body = Buffer.isBuffer(payload) ? payload : Buffer.from(payload)
  if (body.subarray(0, 4).toString() !== 'NA01') throw new Error('Unknown vault payload')
  const iv = body.subarray(4, 16)
  const tag = body.subarray(16, 32)
  const encrypted = body.subarray(32)
  const decipher = createDecipheriv('aes-256-gcm', key(), iv)
  decipher.setAuthTag(tag)
  return Buffer.concat([decipher.update(encrypted), decipher.final()]).toString('utf8')
}

export const safeStorage = {
  isEncryptionAvailable: () => true,
  encryptString: (plain: string) => encrypt(plain),
  decryptString: (payload: Buffer) => decrypt(payload),
  encryptStringAsync: async (plain: string) => encrypt(plain),
  decryptStringAsync: async (payload: Buffer) => ({
    result: decrypt(payload),
    shouldReEncrypt: false
  })
}
