// Run a local package in an installed browser without WebDriver or browser
// settings changes. Serve only the index and runtime assets from the archive.
import { createHash, randomUUID } from 'node:crypto'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { tmpdir } from 'node:os'
import { parseArgs } from 'node:util'
import { corpus } from '../shared/generate.mjs'
import { serve } from '../shared/server.mjs'
import { serveCaptions } from '../../packages/xvp-web/tests/cea-media.mjs'
import { radioSuite } from '../../packages/xvp-web/tests/test-radio.mjs'
import { fieldSuite, filmSuite, shaderSuite } from '../../packages/xvp-web/tests/test-shader.mjs'
import { styledFixture } from '../../packages/xvp-web/tests/test-ass.mjs'
import { bitmapFixture } from '../../packages/xvp-web/tests/test-bitmap.mjs'
import { angleFixture } from '../../packages/xvp-web/tests/test-angles.mjs'
import { hdrPair } from '../../packages/xvp-web/tests/hdr-plus.mjs'
import { hdrFixture } from '../../packages/xvp-web/tests/test-hdr.mjs'
import { partsFixture } from '../../packages/xvp-web/tests/test-parts.mjs'
import { liveListFixture } from '../../packages/xvp-web/tests/test-dash-list.mjs'
import { chunkFixture } from '../../packages/xvp-web/tests/test-chunks.mjs'

const { values } = parseArgs({ options: { 'repeat-hdr': { type: 'boolean' } } })
const { version } = JSON.parse(readFileSync('packages/xvp-web/package.json', 'utf8'))
const file = join(process.env.XVP_PACK_DIR ?? 'artifacts', 'xvp-web-' + version + '.tgz')
const hash = createHash('sha256').update(readFileSync(file)).digest('hex')
const { dir, key } = corpus()
const root = mkdtempSync(join(tmpdir(), 'xvp-sdk-'))
process.once('exit', () => rmSync(root, { recursive: true, force: true }))
execFileSync('tar', ['-xzf', file, '-C', root, 'package/index.js', 'package/assets'])
const assets = ['index.js', ...readdirSync(join(root, 'package/assets')).map((s) => 'assets/' + s)]
const extraFiles = assets.map((name) => ['/bench/' + name, join(root, 'package', name)])
extraFiles.push(['/bench/format-probe.js', 'packages/xvp-web/tests/format-probe.js'])
extraFiles.push(['/bench/tone-probe.js', 'packages/xvp-web/tests/tone-probe.js'])
extraFiles.push(['/bench/sequence-probe.js', 'packages/xvp-web/tests/sequence-probe.js'])
extraFiles.push(['/bench/video-output-probe.js', 'packages/xvp-web/tests/video-output-probe.js'])
extraFiles.push(['/bench/checks.js', 'lab/web/installed-sdk.js'])
const styled = join(root, 'styled.mkv')
writeFileSync(styled, styledFixture().bytes)
extraFiles.push(['/bench/styled.mkv', styled])
const bitmaps = join(root, 'bitmaps.mkv')
writeFileSync(bitmaps, bitmapFixture())
extraFiles.push(['/bench/bitmaps.mkv', bitmaps])
const angles = join(root, 'angles.mp4')
writeFileSync(angles, angleFixture())
extraFiles.push(['/bench/angles.mp4', angles])
for (const transfer of ['smpte2084', 'arib-std-b67']) {
  const clip = join(root, transfer + '.mp4')
  const native = join(root, 'native-' + transfer + '.mp4')
  const bytes = hdrFixture(transfer, true)
  writeFileSync(native, bytes)
  if (transfer === 'smpte2084') {
    for (const [index, clipBytes] of hdrPair(bytes).entries()) {
      const name = 'curve-' + index + '.mp4'
      writeFileSync(join(root, name), clipBytes)
      extraFiles.push(['/bench/' + name, join(root, name)])
    }
  }
  extraFiles.push(['/bench/native-' + transfer + '.mp4', native])
  writeFileSync(clip, hdrFixture(transfer))
  extraFiles.push(['/bench/' + transfer + '.mp4', clip])
}
const routes = new Map()
const liveList = liveListFixture(routes, dir)
const held = chunkFixture(routes, dir)
const captionRoutes = new Map([...routes].map(([path, handler]) => ['/media' + path, handler]))
serveCaptions(captionRoutes, root, 1, true)
radioSuite({ routes: captionRoutes })
shaderSuite({ routes: captionRoutes })
shaderSuite({ routes: captionRoutes }, true)
fieldSuite({ routes: captionRoutes })
filmSuite({ routes: captionRoutes })
const parts = partsFixture()
for (const name of ['index.m3u8', 'not-ready.m4s', ...parts.urls.keys()]) {
  captionRoutes.set('/parts-case/' + name, (req, res) => {
    const url = new URL(req.url, 'http://localhost')
    parts
      .response(url)
      .then(({ body, contentType, status }) => {
        if (!body) return res.writeHead(status).end()
        res.writeHead(200, { 'Content-Type': contentType }).end(body)
      })
      .catch(() => res.destroy())
  })
}
const token = randomUUID()
const path = '.lab/sdk-installed-' + Date.now() + '-' + randomUUID() + '.json'
const checks = [
  'Managed file',
  'Format queries',
  'Software file',
  'Localized controls',
  'Camera angles',
  'External soundtrack',
  'Reverse playback',
  'Join a running clock',
  'Quiet passage',
  'Channel mix',
  'Spatial objects',
  'Sequence samples',
  'Pitch',
  'Raw decode',
  'Picture processing',
  'Broadcast captions',
  'Bitmap subtitles',
  'Styled subtitles',
  'TTML timing and styles',
  'MP3 radio',
  'WebGL views',
  'H.264 color',
  'HDR to SDR',
  ...Array.from({ length: values['repeat-hdr'] ? 5 : 1 }, () => [
    'Browser HDR10',
    'Browser HLG',
    'HDR10+ base pictures',
  ]).flat(),
  'Field selection',
  'Film cadence',
  'Extra views',
  'Public MP4',
  'Progress',
  'Browser MP4',
  'Offline',
  'Live replay',
  'HLS part recovery',
  'DASH list refresh',
  'Chunked DASH',
  'Shutdown',
]
const results = []
const installed = async (req, res) => {
  if (req.method === 'GET')
    return res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' }).end(`<!doctype html>
<html lang="en"><meta charset="utf-8"><title>XVP · SDK playback checks</title>
<meta name="viewport" content="width=device-width, initial-scale=1"><link rel="icon" href="data:,">
<style>
body{background:#101820;color:#eef8fc;font:16px/1.5 system-ui;max-width:38rem;margin:4vh auto;padding:0 1rem}
main{width:100%;aspect-ratio:16/9;background:#080e13}button{background:#8ee9cd;color:#112429;font:inherit;border:0;border-radius:6px;padding:.5rem 1rem}button:disabled{opacity:.6}
code{color:#8ee9cd}ol{padding-left:1.6rem}h1{font-size:1.6rem}
</style><code>XVP · ${version} · ${hash.slice(0, 12)}</code>
<h1>SDK playback checks</h1><main></main><p><button disabled>Start checks</button></p>
<div role="status">Loading package…</div><ol>${checks.map((s) => '<li>' + s + '</li>').join('')}</ol>
<script type="module">import { run } from '/bench/checks.js';run('${token}','${version}',${JSON.stringify(checks)})</script></html>`)
  if (req.method !== 'POST' || req.headers['x-xvp-run'] !== token) return res.writeHead(403).end()
  try {
    let payload = ''
    for await (const part of req) {
      payload += part
      if (payload.length > 1024) return res.writeHead(413).end()
    }
    const row = JSON.parse(payload)
    if (row.parts === 'release') {
      if (parts.polls.length !== 2) return res.writeHead(409).end()
      parts.release()
      return res.writeHead(204).end()
    }
    if (row.parts === 'verify') {
      parts.validate()
      return res.writeHead(204).end()
    }
    if (row.list === 'advance' || row.list === 'verify') {
      if (row.list === 'advance') liveList.advance()
      else liveList.validate()
      return res.writeHead(204).end()
    }
    if (row.release === true) {
      if (held.size !== 2) return res.writeHead(409).end()
      for (const [response, rest] of held) response.end(rest)
      return res.writeHead(204).end()
    }
    if (
      !checks[results.length] ||
      checks[results.length] !== row.name ||
      !['pass', 'fail'].includes(row.status) ||
      !Number.isFinite(row.elapsed) ||
      !/^[\w .+·/()×-]{1,120}$/.test(row.detail)
    )
      return res.writeHead(400).end()
    const result = { name: row.name, status: row.status, elapsed: row.elapsed, detail: row.detail }
    results.push(result)
    console.log(result.name, result.status, result.elapsed, result.detail)
    const agent = req.headers['user-agent']
    writeFileSync(
      path,
      JSON.stringify({ hash, version, key, agent, results, total: checks.length }, null, 2),
    )
    if (row.status === 'fail') process.exitCode = 1
    if (results.length === checks.length) {
      console.log(path)
      res.once('finish', () => {
        server.close()
        server.closeAllConnections()
      })
    }
    res.writeHead(204).end()
  } catch {
    res.writeHead(400).end()
  }
}
const { server, base } = await serve(0, { mediaOnly: true, extraFiles, installed, captionRoutes })
console.log(base + '/installed', hash)
