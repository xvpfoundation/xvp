import { createServer } from 'node:http'
import { join } from 'node:path'
import { readFileSync } from 'node:fs'
import { corpus } from '../shared/generate.mjs'
import { chunkFixture } from '../../packages/xvp-web/tests/test-chunks.mjs'

// The browser and native tests share movie fragments and the same five
// bytes of the next header. Keep both responses open until explicitly told.
const { dir } = corpus()
const routes = new Map()
const held = chunkFixture(routes, dir)
// The first AAC fragment ends before 1.95 s. For a replacement at that
// boundary, publish two complete fragments plus five bytes of the third.
chunkFixture(routes, dir, { published: 2, held, base: '/two' })
for (const name of ['init-stream0.m4s', 'init-stream1.m4s']) {
  const bytes = readFileSync(join(dir, name))
  routes.set('/' + name, (_, res) => res.end(bytes))
  routes.set('/two/' + name, (_, res) => res.end(bytes))
}
const server = createServer((req, res) => {
  if (
    req.headers.host !== '127.0.0.1:' + server.address().port ||
    req.headers.origin ||
    req.headers.cookie ||
    req.headers.authorization
  )
    return res.writeHead(403).end()
  res.setHeader('Cache-Control', 'no-store')
  if (req.method === 'POST' && req.headers['x-xvp-fixture'] === 'chunks') {
    if (req.url === '/finish') {
      for (const [response, tail] of held) response.end(tail)
    } else if (req.url === '/more') {
      // Supply the second pair without terminating either HTTP response.
      for (const [response, tail] of held) {
        response.write(tail)
        held.set(response, Buffer.alloc(0))
      }
    } else if (req.url === '/cut') {
      held.keys().next().value?.end()
    } else if (req.url === '/cut-last') {
      Array.from(held.keys()).at(-1)?.end()
    } else if (req.url === '/reset') {
      for (const response of held.keys()) response.destroy()
    } else if (req.url !== '/count') return res.writeHead(404).end()
    return res.end(String(held.size))
  }
  const route = routes.get(req.url)
  if (req.method !== 'GET' || !route) return res.writeHead(404).end()
  console.log('get', req.url)
  res.once('close', () => console.log('closed', req.url, held.size))
  route(req, res)
})
server.listen(0, '127.0.0.1', () =>
  console.log('TEST_RUNNER_XVP_CHUNK_PORT=' + server.address().port),
)
