import { once } from 'node:events'
import { readFileSync } from 'node:fs'
import { createServer } from 'node:http'

// A CONNECT fixture with no outbound connections. Serve a different resource
// inside the tunnel so a direct connection can never pass the proxy test.
const host = '127.0.0.1'
const clip = readFileSync('testdata/Clip.mp4')
const origin = createServer((req, res) => serve(req, res, false))
const tunnel = createServer((req, res) => serve(req, res, true))
const reverse = createServer((req, res) =>
  serve(req, res, true, host + ':' + reverse.address().port),
)
const authority = () => host + ':' + origin.address().port
function serve(req, res, proxied, expected = authority()) {
  if (
    req.method !== 'GET' ||
    req.headers.host !== expected ||
    req.headers.origin ||
    req.headers.authorization ||
    req.headers['proxy-authorization']
  )
    return res.writeHead(403).end()
  res.setHeader('Cache-Control', 'no-store')
  res.setHeader('Content-Type', 'video/mp4')
  const cookie = req.headers.cookie
  switch (req.url) {
    case '/finite?grant=expired':
      return res.writeHead(403).end()
    case '/finite?grant=retired':
      return res.writeHead(401).end()
    case '/finite?grant=delayed':
      return res.writeHead(403, { 'Retry-After': '60' }).end()
    case '/finite?grant=moved':
      return res.writeHead(302, { Location: '/finite?grant=current' }).end()
    case '/finite?grant=current':
      return !proxied && !cookie ? res.end(clip) : res.writeHead(403).end()
    case '/prime':
      if (cookie) return res.writeHead(409).end()
      res.setHeader('Set-Cookie', 'xvp_fixture=local; Path=/private; HttpOnly')
      return res.end(clip)
    case '/private/clip':
      return cookie === 'xvp_fixture=local' ? res.end(clip) : res.writeHead(401).end()
    case '/private/none':
      return cookie ? res.writeHead(409).end() : res.end(clip)
    case '/reverse':
      return expected !== authority() && !cookie ? res.end(clip) : res.writeHead(403).end()
    case '/tunnel':
      return proxied && !cookie ? res.end(clip) : res.writeHead(403).end()
    case '/direct':
      return !proxied && !cookie ? res.end(clip) : res.writeHead(403).end()
    case '/redirect':
      return res.writeHead(302, { Location: '/direct' }).end()
    case '/chunked':
      res.write(clip.subarray(0, 200))
      return res.end(clip.subarray(200))
    case '/delay': {
      res.write(clip.subarray(0, 200))
      const timer = setTimeout(() => res.end(clip.subarray(200)), 2000)
      res.on('close', () => clearTimeout(timer))
      return
    }
    default:
      return res.writeHead(404).end()
  }
}
function proxy(accept) {
  const listener = createServer((_, res) => res.writeHead(403).end())
  listener.on('connect', (req, socket, head) => {
    if (
      !accept ||
      req.url !== authority() ||
      req.headers.cookie ||
      req.headers.authorization ||
      head.length
    ) {
      return socket.end('HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n')
    }
    socket.write('HTTP/1.1 200 Connection Established\r\n\r\n')
    tunnel.emit('connection', socket)
  })
  return listener
}
const servers = [
  ['SESSION', origin],
  ['REVERSE', reverse],
  ['CONNECT', proxy(true)],
  ['DENY', proxy(false)],
]
const ports = await Promise.all(
  servers.map(async ([name, server]) => {
    await once(server.listen(0, host), 'listening')
    return 'TEST_RUNNER_XVP_' + name + '_PORT=' + server.address().port
  }),
)
console.log(ports.join(process.argv.includes('--one-line') ? ' ' : '\n'))
