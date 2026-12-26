import { createServer } from 'node:http'
import { readFileSync } from 'node:fs'
import { once } from 'node:events'

export async function origin() {
  const video = readFileSync('samples/night-signal.mp4')
  const requests = []
  const routes = new Map()
  const server = createServer((req, res) => {
    const path = new URL(req.url, 'http://localhost').pathname
    const range = req.headers.range
    requests.push({
      path,
      method: req.method,
      range,
      tagged: req.headers['x-xvp-test'] === 'local',
    })
    res.setHeader('Cache-Control', 'no-store')
    if (path !== '/blocked') res.setHeader('Access-Control-Allow-Origin', '*')
    if (req.method === 'OPTIONS') {
      res.setHeader(
        'Access-Control-Allow-Headers',
        path.startsWith('/radio-') ? 'Icy-MetaData' : 'X-XVP-Test, Range',
      )
      return res.writeHead(204).end()
    }
    if (routes.has(path)) return routes.get(path)(req, res, serveFile)
    return serveFile()

    function serveFile(part = range) {
      if (path === '/exposed.mp4') {
        res.setHeader('Access-Control-Expose-Headers', 'Content-Range')
        if (req.method === 'HEAD') return res.writeHead(405).end()
      }
      if (path === '/hang') return
      if (path === '/missing') return res.writeHead(404).end()
      res.setHeader('Content-Type', 'video/mp4')
      if (path === '/large') {
        // Make the oversized body observable before EOF. Firefox can wait
        // for data on a connection advertising a length but sending no bytes.
        // The player must reject the declared size and cancel the transfer.
        return res.writeHead(200, { 'Content-Length': 1e9 }).write(video.subarray(0, 4096))
      }
      const match = part?.match(/^bytes=(\d+)-(\d*)$/)
      if (match && path !== '/whole') {
        const from = Number(match[1]),
          to = Math.min(Number(match[2] || Infinity), video.length - 1)
        if (from > to) return res.writeHead(416).end()
        return res
          .writeHead(206, {
            'Content-Length': to - from + 1,
            'Content-Range': 'bytes ' + from + '-' + to + '/' + video.length,
          })
          .end(video.subarray(from, to + 1))
      }
      res.setHeader('Content-Length', video.length)
      res.end(video)
    }
  })
  server.listen(0, '127.0.0.1')
  await once(server, 'listening')
  return {
    size: video.length,
    video,
    requests,
    routes,
    url: 'http://127.0.0.1:' + server.address().port,
    close() {
      server.close()
      server.closeAllConnections()
    },
  }
}
