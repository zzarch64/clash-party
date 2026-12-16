import { EventEmitter } from 'events'

type IpcHandler = (event: unknown, ...args: unknown[]) => unknown

class IpcMain extends EventEmitter {
  private handlers = new Map<string, IpcHandler>()

  handle(channel: string, listener: IpcHandler): void {
    this.handlers.set(channel, listener)
  }

  removeHandler(channel: string): void {
    this.handlers.delete(channel)
  }

  async dispatch(channel: string, event: unknown, args: unknown[]): Promise<unknown> {
    const handler = this.handlers.get(channel)
    if (!handler) throw new Error(`No handler registered for ${channel}`)
    return await handler(event, ...args)
  }
}

export const ipcMain = new IpcMain()
