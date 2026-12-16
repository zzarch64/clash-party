;(() => {
  const platform =
    new URLSearchParams(location.search).get('platform') ||
    (navigator.userAgent.includes('Windows')
      ? 'win32'
      : navigator.userAgent.includes('Mac')
        ? 'darwin'
        : 'linux')
  const listeners = new Map()

  function tauri() {
    return window.__TAURI__
  }

  function invoke(channel, args) {
    const api = tauri()
    if (!api) return Promise.reject(new Error("Noah's Ark desktop bridge is not ready"))
    return api.core.invoke('ipc', { channel, args })
  }

  window.electron = {
    ipcRenderer: {
      invoke(channel, ...args) {
        return invoke(channel, args)
      },
      send() {
        return undefined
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

  function installEvents() {
    const api = tauri()
    if (!api) {
      setTimeout(installEvents, 30)
      return
    }
    api.event.listen('ipc-event', (event) => {
      const payload = event.payload || {}
      const set = listeners.get(payload.channel)
      if (!set) return
      for (const listener of set) {
        try {
          listener({ sender: window }, ...(payload.args || []))
        } catch (error) {
          console.error(error)
        }
      }
    })
  }

  installEvents()

  function markDragRegions() {
    for (const element of document.querySelectorAll('.app-drag')) {
      const region = getComputedStyle(element).getPropertyValue('-webkit-app-region').trim()
      if (region === 'no-drag' || region === 'none')
        element.removeAttribute('data-tauri-drag-region')
      else element.setAttribute('data-tauri-drag-region', '')
    }
  }

  new MutationObserver(markDragRegions).observe(document.documentElement, {
    attributes: true,
    childList: true,
    subtree: true,
    attributeFilter: ['class', 'data-open', 'style']
  })
  document.addEventListener('click', markDragRegions)
  if (document.readyState === 'loading')
    document.addEventListener('DOMContentLoaded', markDragRegions)
  else markDragRegions()
})()
