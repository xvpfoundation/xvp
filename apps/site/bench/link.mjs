// Serves a folder over a slow connection: each request waits for 40 ms, and all answers
// together get 50 megabits per second. The native players use it like the browsers use the
// link in playback.bench.mjs.
//
//   node bench/link.mjs .cache/bench/stream 8124
import { createServer } from 'node:http'
import { readdirSync, readFileSync } from 'node:fs'
import { extname, join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'

const DELAY = 40
const BYTES_PER_MS = 50_000 / 8
const CHUNK = 16 * 1024
const types = {
  '.m3u8': 'application/vnd.apple.mpegurl',
  '.mpd': 'application/dash+xml',
  '.m4s': 'video/iso.segment',
  '.mp4': 'video/mp4',
}

const [folder, port] = process.argv.slice(2)
const files = new Map(
  readdirSync(folder).map((name) => ['/' + name, readFileSync(join(folder, name))]),
)
// When the connection has sent everything that it was given.
let free = 0

const server = createServer(async (request, response) => {
  const path = new URL(request.url, 'http://localhost').pathname
  const file = files.get(path)
  await sleep(DELAY)
  if (!file) return response.writeHead(404).end()
  const range = /^bytes=(\d+)-(\d*)$/.exec(request.headers.range ?? '')
  const from = range ? Number(range[1]) : 0
  const to = range?.[2] ? Math.min(Number(range[2]) + 1, file.length) : file.length
  if (from >= to) return response.writeHead(416).end()
  response.writeHead(range ? 206 : 200, {
    'Content-Type': types[extname(path)] ?? 'application/octet-stream',
    'Content-Length': to - from,
    'Accept-Ranges': 'bytes',
    ...(range && { 'Content-Range': `bytes ${from}-${to - 1}/${file.length}` }),
  })
  if (request.method === 'HEAD') return response.end()
  for (let at = from; at < to && !response.destroyed; at += CHUNK) {
    const chunk = file.subarray(at, Math.min(at + CHUNK, to))
    const now = performance.now()
    free = Math.max(free, now) + chunk.length / BYTES_PER_MS
    if (free > now) await sleep(free - now)
    response.write(chunk)
  }
  response.end()
})
server.listen(Number(port), '127.0.0.1', () => console.log('Ready'))
