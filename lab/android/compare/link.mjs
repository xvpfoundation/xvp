// The one connection that all players get. Every answer waits, and all answers together share one bit rate.
import { createReadStream, readdirSync, statSync } from 'node:fs'
import { createServer } from 'node:http'
import { once } from 'node:events'
import { extname, join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'

const CHUNK = 16 * 1024
const TYPES = {
  '.m3u8': 'application/vnd.apple.mpegurl',
  '.mpd': 'application/dash+xml',
  '.m4s': 'video/iso.segment',
  '.mp4': 'video/mp4',
}

/** Serves the files of `folder` on this computer. `delay` is in ms and `rate` in bits per second. */
export async function openLink(folder, { delay, rate }) {
  const sizes = new Map(
    readdirSync(folder).map((name) => ['/' + name, statSync(join(folder, name)).size]),
  )
  const link = { requests: [], close: () => (server.closeAllConnections(), server.close()) }
  // When the connection has carried all that it was given.
  let free = 0

  const server = createServer(async (request, response) => {
    const path = new URL(request.url, 'http://localhost').pathname
    const size = sizes.get(path)
    const range = /^bytes=(\d+)-(\d*)$/.exec(request.headers.range ?? '')
    const from = range ? Number(range[1]) : 0
    const to = range?.[2] ? Math.min(Number(range[2]) + 1, size) : size
    const entry = { path, from, bytes: 0, at: performance.now() }
    link.requests.push(entry)
    await sleep(delay)
    if (size === undefined) return response.writeHead(404).end()
    if (from >= to) return response.writeHead(416, { 'Content-Range': `bytes */${size}` }).end()
    response.writeHead(range ? 206 : 200, {
      'Content-Type': TYPES[extname(path)] ?? 'application/octet-stream',
      'Content-Length': to - from,
      'Accept-Ranges': 'bytes',
      ...(range && { 'Content-Range': `bytes ${from}-${to - 1}/${size}` }),
    })
    if (request.method === 'HEAD') return response.end()
    const file = createReadStream(join(folder, path), {
      start: from,
      end: to - 1,
      highWaterMark: CHUNK,
    })
    response.on('close', () => file.destroy())
    try {
      for await (const chunk of file) {
        const now = performance.now()
        free = Math.max(free, now) + (chunk.length * 8000) / rate
        // Timers are a little late. What was sent too late does not count against the next part.
        if (free > now) await sleep(free - now)
        if (response.destroyed) return
        entry.bytes += chunk.length
        // A player with enough in its memory does not read on, and then nothing is sent.
        if (!response.write(chunk))
          await Promise.race([once(response, 'drain'), once(response, 'close')])
      }
      response.end()
    } catch {
      // The player closed the connection. That is its right.
    }
  })
  server.keepAliveTimeout = 60_000
  server.listen(0, '127.0.0.1')
  await once(server, 'listening')
  link.port = server.address().port
  return link
}
