// Serves a DASH stream from two servers for the Swift tests of a mirror.
import { createServer } from 'node:http'
import { readFileSync, readdirSync } from 'node:fs'
import { join } from 'node:path'
import { corpus } from '../shared/generate.mjs'

const { dir } = corpus()
const files = new Map(
  readdirSync(dir)
    .filter((name) => /^(init|chunk)-stream\d+(-\d+)?\.m4s$/.test(name))
    .map((name) => [name, readFileSync(join(dir, name))]),
)
const manifest = readFileSync(join(dir, 'vod.mpd'), 'utf8')
const ranged = manifest.replace(
  /<SegmentTemplate timescale="(\d+)"[^>]*>([\s\S]*?)<\/SegmentTemplate>/g,
  (_, scale, line) => {
    const track = scale === '16000' ? 0 : 1
    const init = 'init-stream' + track + '.m4s'
    const list = [...files.keys()]
      .filter((name) => name.startsWith('chunk-stream' + track + '-'))
      .sort()
    const range = (name) => '17-' + (16 + files.get(name).length)
    return (
      '<SegmentList timescale="' +
      scale +
      '"><Initialization sourceURL="' +
      init +
      '" range="' +
      range(init) +
      '"/>' +
      line +
      list
        .map((name) => '<SegmentURL media="' + name + '" mediaRange="' + range(name) + '"/>')
        .join('') +
      '</SegmentList>'
    )
  },
)
const host = '127.0.0.1'
const records = new Map()
function listen(backup) {
  const server = createServer((req, res) => {
    if (
      req.headers.host !== host + ':' + server.address().port ||
      req.headers.origin ||
      req.method !== 'GET'
    )
      return res.writeHead(403).end()
    res.setHeader('Cache-Control', 'no-store')
    const match = /^\/([A-F0-9-]{36})\/([a-z]+)\/([.a-z0-9-]+)(\?.*)?$/i.exec(req.url)
    if (!match) return res.writeHead(404).end()
    const [, id, mode, name, query] = match
    if (!records.has(id)) {
      if (records.size >= 64) records.delete(records.keys().next().value)
      records.set(id, { mirror: 0, primary: 0, denied: 0, invalid: 0 })
    }
    const log = records.get(id)
    if (backup) log.mirror++
    if (
      req.headers.cookie ||
      req.headers.authorization ||
      req.headers.referer ||
      req.headers['x-private'] ||
      (backup && query)
    ) {
      log.invalid++
      return res.writeHead(403).end()
    }
    if (!backup && name === 'stats') return res.end(JSON.stringify(log))
    if (name === 'stream.mpd' && !backup) {
      if (mode === 'manifest') return res.writeHead(503).end()
      res.setHeader('Content-Type', 'application/dash+xml')
      if (mode === 'signed') return res.end(manifest.replace('.m4s', '.m4s?token=private'))
      return res.end(['ranges', 'wrong'].includes(mode) ? ranged : manifest)
    }
    const bytes = files.get(name)
    if (!bytes) return res.writeHead(404).end()
    const range = ['ranges', 'wrong'].includes(mode)
    const expected = range ? 'bytes=17-' + (bytes.length + 16) : undefined
    if (req.headers.range !== expected) {
      log.invalid++
      return res.writeHead(416).end()
    }
    if (!backup && !name.includes('-00002.m4s')) {
      log.denied++
      if (mode === 'later') res.setHeader('Retry-After', '5')
      if (mode === 'redirect') return res.writeHead(302, { Location: '/no-follow' }).end()
      return res.writeHead(mode === 'denied' ? 403 : 503).end()
    }
    if (backup && mode === 'backredirect')
      return res.writeHead(302, { Location: '/no-follow' }).end()
    if (!backup) log.primary++
    if (range)
      res.writeHead(206, {
        'Content-Range':
          'bytes ' +
          (mode === 'wrong' ? 18 : 17) +
          '-' +
          (bytes.length + 16) +
          '/' +
          (bytes.length + 17),
      })
    res.end(bytes)
  })
  return new Promise((resolve) => server.listen(0, host, () => resolve(server.address().port)))
}
console.log(
  'TEST_RUNNER_XVP_PRIMARY_PORT=' + (await listen(false)),
  'TEST_RUNNER_XVP_MIRROR_PORT=' + (await listen(true)),
)
