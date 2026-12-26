// Serves broadcasts that stall, move or fail to the Swift tests, which find the port by
// XVP_BROADCAST_PORT.
import { createServer } from 'node:http'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { corpus } from '../shared/generate.mjs'

const { dir } = corpus()
const segments = [0, 1, 2].map((n) => readFileSync(join(dir, 'low' + n + '.ts')))
const host = '127.0.0.1'
const server = createServer((req, res) => {
  if (
    req.headers.host !== host + ':' + server.address().port ||
    req.headers.origin ||
    req.headers.range ||
    req.headers.cookie ||
    req.headers.authorization ||
    req.headers['x-private'] ||
    req.method !== 'GET'
  )
    return res.writeHead(403).end()
  const path = req.url
  res.once('close', () => console.log('closed', path, res.statusCode))
  if (path === '/busy.ts') return res.writeHead(503).end()
  if (path === '/down.ts') return res.writeHead(502).end()
  if (path === '/denied.ts') return res.writeHead(403).end()
  if (path === '/later.ts') return res.writeHead(503, { 'Retry-After': '10' }).end()
  if (path === '/redirect.ts') return res.writeHead(302, { Location: '/ok.ts' }).end()
  if (path !== '/ok.ts' && path !== '/stalled.ts') return res.writeHead(404).end()
  res.writeHead(200, { 'Content-Type': 'video/mp2t' })
  res.write(segments[0])
  if (path === '/stalled.ts') return
  res.write(segments[1])
  const timer = setTimeout(() => res.write(segments[2]), 2000)
  res.once('close', () => clearTimeout(timer))
})
server.listen(0, host, () => console.log('TEST_RUNNER_XVP_BROADCAST_PORT=' + server.address().port))
