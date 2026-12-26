import { createServer } from 'node:http'
import { join } from 'node:path'
import { readFileSync } from 'node:fs'
import { corpus } from '../shared/generate.mjs'
import { event, eventSuite } from '../../packages/xvp-web/tests/test-metadata.mjs'

// The same in-band UTF-8 ID3 tag and binary cue used by the browser tests.
const { dir } = corpus()
const routes = new Map()
eventSuite({ routes }, dir)
const read = (file) => readFileSync(join(dir, file))
routes.set('/native.m3u8', (_, res) => res.end(read('fragmented.m3u8')))
routes.set('/init.mp4', (_, res) => res.end(read('init.mp4')))
for (let i = 1; i <= 3; i++) {
  const name = 'fragmented' + (i - 1) + '.m4s'
  const contents = read(name)
  const label = Buffer.from(['صوت', 'Two', 'Trois'][i - 1])
  const tag = Buffer.concat([Buffer.from('ID3\x04\0\0\0\0\0\0TIT2\0\0\0\0\0\0\x03'), label])
  tag[9] = tag.length - 10
  tag[17] = label.length + 1
  const title = event('https://aomedia.org/emsg/ID3', 250 + (i - 1) * 2000, tag)
  const offset = contents.readUInt32BE(0)
  const buffer = Buffer.concat([contents.subarray(0, offset), title, contents.subarray(offset)])
  routes.set('/' + name, (_, res) => res.end(buffer))
}
for (const name of ['init-stream0.m4s', 'init-stream1.m4s'])
  routes.set('/' + name, (_, res) => res.end(read(name)))
// Add a bad clock, oversized metadata and repeated title to the video track.
routes.set('/events-stream0-00001.m4s', routes.get('/events-1.m4s'))
const second = event('urn:example:later', 2500, Buffer.from([8, 3]))
routes.set('/events-stream1-00002.m4s', (_, res) =>
  res.end(Buffer.concat([second, read('chunk-stream1-00002.m4s')])),
)
const mpd = read('vod.mpd').toString().replaceAll('media="chunk-stream', 'media="events-stream')
const repeated = mpd
  .replace('PT6.0S', 'PT12.0S')
  .replace(
    /<Period [^>]+>.*?<\/Period>/s,
    (period) => period + period.replace('id="0" start="PT0.0S"', 'id="1" start="PT6.0S"'),
  )
routes.set('/repeat.mpd', (_, res) => res.end(repeated))
const server = createServer((req, res) => {
  const route = routes.get(req.url)
  if (req.method !== 'GET' || !route || req.headers.host !== '127.0.0.1:' + server.address().port)
    return res.writeHead(404).end()
  res.setHeader('Cache-Control', 'no-store')
  if (req.url.endsWith('.m3u8')) res.setHeader('Content-Type', 'application/vnd.apple.mpegurl')
  else if (req.url.endsWith('.mpd')) res.setHeader('Content-Type', 'application/dash+xml')
  else res.setHeader('Content-Type', req.url.includes('stream1') ? 'audio/mp4' : 'video/mp4')
  route(req, res)
})
server.listen(0, '127.0.0.1', () =>
  console.log('TEST_RUNNER_XVP_EVENTS_PORT=' + server.address().port),
)
