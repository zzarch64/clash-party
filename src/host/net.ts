import { EventEmitter } from 'events'
import { ProxyAgent, fetch as undiciFetch } from 'undici'

interface RequestOptions {
  method?: string
  url: string
  session?: Session
  redirect?: 'follow' | 'manual'
}

class IncomingMessage extends EventEmitter {
  statusCode = 0
  statusMessage = ''
  rawHeaders: string[] = []
}

class ClientRequest extends EventEmitter {
  private headers: Record<string, string> = {}
  private body: Buffer[] = []
  private aborted = false

  constructor(private readonly options: RequestOptions) {
    super()
  }

  setHeader(name: string, value: string): void {
    this.headers[name] = value
  }

  write(chunk: string | Buffer, encoding?: BufferEncoding): void {
    this.body.push(Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk, encoding))
  }

  abort(): void {
    this.aborted = true
    this.emit('abort')
  }

  end(): void {
    void this.execute()
  }

  private async execute(): Promise<void> {
    if (this.aborted) return
    try {
      const proxy = this.options.session?.proxyUrl
      const response = await undiciFetch(this.options.url, {
        method: this.options.method || 'GET',
        headers: this.headers,
        body: this.body.length ? Buffer.concat(this.body) : undefined,
        redirect: this.options.redirect === 'manual' ? 'manual' : 'follow',
        dispatcher: proxy ? new ProxyAgent(proxy) : undefined
      })
      const message = new IncomingMessage()
      message.statusCode = response.status
      message.statusMessage = response.statusText
      message.rawHeaders = []
      response.headers.forEach((value, key) => {
        message.rawHeaders.push(key, value)
      })
      this.emit('response', message)
      const bytes = Buffer.from(await response.arrayBuffer())
      if (bytes.length) message.emit('data', bytes)
      message.emit('end')
    } catch (error) {
      this.emit('error', error)
    }
  }
}

class Session {
  proxyUrl: string | null = null

  async setProxy(config: { proxyRules?: string; mode?: string }): Promise<void> {
    if (!config.proxyRules || config.mode === 'direct') {
      this.proxyUrl = null
      return
    }
    this.proxyUrl = config.proxyRules.includes('://')
      ? config.proxyRules
      : `http://${config.proxyRules}`
  }
}

const sessions = new Map<string, Session>()
const defaultSession = new Session()
sessions.set('default', defaultSession)

export const session = {
  defaultSession,
  fromPartition(partition: string): Session {
    let value = sessions.get(partition)
    if (!value) {
      value = new Session()
      sessions.set(partition, value)
    }
    return value
  }
}

export const net = {
  isOnline: () => true,
  request: (options: RequestOptions) => new ClientRequest(options)
}
