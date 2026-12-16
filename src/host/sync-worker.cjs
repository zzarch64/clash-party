const { parentPort } = require('worker_threads')
const net = require('net')

function finish(sab, payload) {
  const header = new Int32Array(sab, 0, 2)
  const bytes = new Uint8Array(sab, 8)
  const encoded = Buffer.from(JSON.stringify(payload))
  const length = Math.min(encoded.length, bytes.length)
  bytes.set(encoded.subarray(0, length), 0)
  header[1] = length
  Atomics.store(header, 0, 1)
  Atomics.notify(header, 0)
  parentPort.postMessage(payload)
}

parentPort.on('message', (message) => {
  const { cmd, args, token, port, sab } = message
  let buffer = ''
  let done = false
  const socket = net.connect(port, '127.0.0.1')
  const complete = (payload) => {
    if (done) return
    done = true
    socket.destroy()
    finish(sab, payload)
  }
  socket.setTimeout(300000)
  socket.on('timeout', () => complete({ ok: false, error: `Timed out: ${cmd}` }))
  socket.on('error', (error) => complete({ ok: false, error: String(error) }))
  socket.on('data', (chunk) => {
    buffer += chunk.toString('utf8')
    let newline = buffer.indexOf('\n')
    while (newline !== -1) {
      const line = buffer.slice(0, newline)
      buffer = buffer.slice(newline + 1)
      newline = buffer.indexOf('\n')
      try {
        const parsed = JSON.parse(line)
        if (parsed.id === 1) complete(parsed)
      } catch (error) {
        complete({ ok: false, error: String(error) })
      }
    }
  })
  socket.on('connect', () => {
    socket.write(`${JSON.stringify({ id: 1, cmd, token, args })}\n`)
  })
})
