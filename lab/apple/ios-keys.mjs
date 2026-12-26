import { createCipheriv, randomBytes } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { join } from 'node:path'
import { corpus } from '../shared/generate.mjs'

// Disposable lab secrets for generated media only. Rotate at every boundary.
// No production license service, persistent storage or key logging.
const { dir } = corpus()
const files = new Map()
const playlist = [
  '#EXTM3U',
  '#EXT-X-VERSION:3',
  '#EXT-X-TARGETDURATION:2',
  '#EXT-X-PLAYLIST-TYPE:VOD',
]
for (let i = 0; i < 3; i++) {
  const key = randomBytes(16)
  const iv = randomBytes(16)
  const cipher = createCipheriv('aes-128-cbc', key, iv)
  const ts = readFileSync(join(dir, 'low' + i + '.ts'))
  files.set('/' + i + '.ts', ['video/mp2t', Buffer.concat([cipher.update(ts), cipher.final()])])
  files.set('/material/' + i, ['application/octet-stream', key])
  playlist.push(
    '#EXT-X-KEY:METHOD=AES-128,URI="xvpfixture://key/' + i + '",IV=0x' + iv.toString('hex'),
    '#EXTINF:2.000000,',
    i + '.ts',
  )
}
files.set('/rotate.m3u8', [
  'application/vnd.apple.mpegurl',
  [...playlist, '#EXT-X-ENDLIST', ''].join('\n'),
])
const server = createServer((req, res) => {
  const file = files.get(req.url)
  if (
    req.method !== 'GET' ||
    !file ||
    req.headers.host !== '127.0.0.1:' + server.address().port ||
    req.headers.origin ||
    req.headers.authorization ||
    req.headers.cookie
  )
    return res.writeHead(403).end()
  res.writeHead(200, { 'Content-Type': file[0], 'Cache-Control': 'no-store' }).end(file[1])
})
server.listen(0, '127.0.0.1', () =>
  console.log('TEST_RUNNER_XVP_KEY_PORT=' + server.address().port),
)
