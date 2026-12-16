;(() => {
  if (window.electron) return

  const params = new URLSearchParams(location.search)
  const token = params.get('token') || ''
  const windowLabel = params.get('window') || 'main'
  const platform =
    params.get('platform') ||
    (navigator.userAgent.includes('Windows')
      ? 'win32'
      : navigator.userAgent.includes('Mac')
        ? 'darwin'
        : 'linux')
  const protocol = location.protocol === 'https:' ? 'wss:' : 'ws:'
  const socketUrl = `${protocol}//${location.host}/ipc?token=${encodeURIComponent(token)}&window=${encodeURIComponent(windowLabel)}`
  const pending = new Map()
  const listeners = new Map()
  const queue = []
  const css = new Map()
  let nextId = 1
  let socket

  function sendRaw(message) {
    if (socket && socket.readyState === WebSocket.OPEN) socket.send(JSON.stringify(message))
    else queue.push(message)
  }

  function connect() {
    socket = new WebSocket(socketUrl)
    socket.onopen = () => {
      while (queue.length) socket.send(JSON.stringify(queue.shift()))
    }
    socket.onclose = () => {
      setTimeout(connect, 500)
    }
    socket.onmessage = (event) => {
      const message = JSON.parse(event.data)
      if (message.type === 'invoke-result') {
        const waiter = pending.get(message.id)
        if (!waiter) return
        pending.delete(message.id)
        if (message.error) waiter.reject(new Error(message.error))
        else waiter.resolve(message.result)
        return
      }
      if (message.type === 'insert-css') {
        const style = document.createElement('style')
        style.dataset.noahsCss = message.key
        style.textContent = message.css
        document.head.appendChild(style)
        css.set(message.key, style)
        return
      }
      if (message.type === 'remove-css') {
        css.get(message.key)?.remove()
        css.delete(message.key)
        return
      }
      if (message.type === 'event') {
        const set = listeners.get(message.channel)
        if (!set) return
        for (const listener of set) {
          try {
            listener({ sender: window }, ...(message.args || []))
          } catch (error) {
            console.error(error)
          }
        }
      }
    }
  }

  connect()

  window.electron = {
    ipcRenderer: {
      invoke(channel, ...args) {
        const id = nextId++
        return new Promise((resolve, reject) => {
          pending.set(id, { resolve, reject })
          sendRaw({ type: 'invoke', id, channel, args })
        })
      },
      send(channel, ...args) {
        sendRaw({ type: 'send', channel, args })
      },
      on(channel, listener) {
        let set = listeners.get(channel)
        if (!set) {
          set = new Set()
          listeners.set(channel, set)
        }
        set.add(listener)
        return () => set.delete(listener)
      },
      removeListener(channel, listener) {
        listeners.get(channel)?.delete(listener)
      },
      removeAllListeners(channel) {
        listeners.get(channel)?.clear()
      }
    },
    process: { platform }
  }

  window.api = {
    webUtils: {
      getPathForFile(file) {
        return (file && file.path) || ''
      }
    }
  }

  if (params.get('overlay') === '1' && !navigator.windowControlsOverlay) {
    navigator.windowControlsOverlay = {
      getTitlebarAreaRect() {
        return { x: 0, y: 0, width: Math.max(0, window.innerWidth - 138), height: 47 }
      }
    }
  }

  function markDragRegions() {
    for (const element of document.querySelectorAll('.app-drag')) {
      const region = getComputedStyle(element).getPropertyValue('-webkit-app-region').trim()
      if (region === 'no-drag' || region === 'none')
        element.removeAttribute('data-tauri-drag-region')
      else element.setAttribute('data-tauri-drag-region', '')
    }
  }

  const observer = new MutationObserver(markDragRegions)
  observer.observe(document.documentElement, {
    attributes: true,
    childList: true,
    subtree: true,
    attributeFilter: ['class', 'data-open', 'style']
  })
  document.addEventListener('click', () => markDragRegions())
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', markDragRegions)
  } else {
    markDragRegions()
  }
})()
