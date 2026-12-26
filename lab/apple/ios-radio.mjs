import { execFileSync } from 'node:child_process'
import { createServer } from 'node:http'
import { radioSuite } from '../../packages/xvp-web/tests/test-radio.mjs'

// Serve the same split MP3 blocks and literal UTF-8 titles used on Web.
const routes = new Map()
radioSuite({ routes })
if (process.argv.includes('--reference')) {
  const audio = []
  routes.get('/radio-mp3')(
    { headers: { 'icy-metadata': '1' } },
    {
      once() {},
      writeHead() {},
      write(bytes) {
        if (bytes.length === 8192) audio.push(bytes)
      },
    },
  )
  if (audio.length !== 20) throw Error('Unexpected radio fixture framing')
  const pcm = execFileSync(
    'ffmpeg',
    ['-v', 'error', '-f', 'mp3', '-i', '-', '-ac', '2', '-ar', '48000', '-f', 's16le', '-'],
    { input: Buffer.concat(audio), maxBuffer: 4000000 },
  )
  for (const start of [0, 12000]) {
    const samples = Array.from({ length: 12000 }, (_, i) => pcm.readInt16LE(4 * (start + i)))
    const crossings = samples.filter((a, i) => a <= 0 && samples[i + 1] > 0).length
    const project = (fn) =>
      samples.reduce((sum, v, i) => sum + v * fn((i * 2 * Math.PI * 750) / 48000), 0)
    const power = 2 * (project(Math.sin) ** 2 + project(Math.cos) ** 2)
    const fraction = power / (samples.length * samples.reduce((sum, v) => sum + v * v, 0))
    console.log({ start, crossingsPerSecond: crossings * 4, fraction })
  }
  process.exit(0)
}

const host = '127.0.0.1'
const server = createServer((req, res) => {
  if (
    req.headers.host !== host + ':' + server.address().port ||
    req.headers.origin ||
    req.headers.authorization ||
    req.headers.cookie ||
    req.headers.range ||
    req.method !== 'GET'
  )
    return res.writeHead(403).end()
  const route = routes.get(req.url)
  if (!route) return res.writeHead(404).end()
  res.once('close', () => console.log('closed', req.url, res.statusCode))
  route(req, res)
})
server.listen(0, host, () => console.log('TEST_RUNNER_XVP_RADIO_PORT=' + server.address().port))
