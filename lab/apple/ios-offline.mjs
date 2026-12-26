import { readFileSync } from 'node:fs'
import { createServer } from 'node:http'

// The main lab deliberately serves Cache-Control: no-store. Only this
// private fixture offers a re-usable response for the offline cache.
const clip = readFileSync('testdata/Clip.mp4')
const host = '127.0.0.1'
const server = createServer((req, res) => {
  if (
    req.headers.host !== host + ':' + server.address().port ||
    req.headers.origin ||
    req.headers.authorization ||
    req.headers.cookie ||
    req.method !== 'GET'
  )
    return res.writeHead(403).end()
  res.setHeader('Cache-Control', 'private, max-age=60')
  res.setHeader('Content-Type', 'video/mp4')
  switch (req.url) {
    case '/clip':
      return res.end(clip)
    case '/chunked':
      res.write(clip.subarray(0, 1000))
      return res.end(clip.subarray(1000))
    case '/redirect':
      return res.writeHead(302, { Location: '/clip' }).end()
    case '/no-store':
      res.setHeader('Cache-Control', 'private, No-Store')
      return res.end(clip)
    case '/partial':
      return res.writeHead(206).end(clip)
    case '/login':
      return res.end('<html>Sign in</html>')
    case '/oversized':
      res.write(clip)
      return res.end(clip)
    case '/delayed': {
      res.write(clip.subarray(0, 1000))
      const timer = setTimeout(() => res.end(clip.subarray(1000)), 1200)
      res.on('close', () => clearTimeout(timer))
      return
    }
    default:
      return res.writeHead(404).end()
  }
})
server.listen(0, host, () => {
  console.log('TEST_RUNNER_XVP_OFFLINE_PORT=' + server.address().port)
})
