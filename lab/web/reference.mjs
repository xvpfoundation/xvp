// Exercise local conformance clips against the built SDK, with native FFmpeg
// decoding sequentially outside the browser. Only the measurements enter the JSON report.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash, randomUUID } from 'node:crypto'
import {
  mkdtempSync,
  rmSync,
  readFileSync,
  readdirSync,
  renameSync,
  statSync,
  writeFileSync,
} from 'node:fs'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { subtitleCodecs, verifyBitmapEvidence } from './bitmap-evidence.mjs'
import { basename, join, resolve } from 'node:path'
import { parseArgs } from 'node:util'
import { chromium, firefox, webkit } from './browsers.mjs'
import { matchAudio, pictureError, validateAudio } from '../shared/reference-metrics.mjs'

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    browser: { type: 'string', default: 'chrome' },
    sdk: { type: 'string', default: 'dist-web' },
    bitmaps: { type: 'boolean' },
    profiles: { type: 'string' },
    report: { type: 'string' },
  },
})
const engine = new Map([
  ['chrome', chromium],
  ['firefox', firefox],
  ['webkit', webkit],
]).get(values.browser)
// These two MOV profiles share a decoder name. Check the bitstream profile
// independently of the filename and the decoder selected by the browser.
const profiles = new Map()
if (values.profiles !== undefined) {
  const fixtures = resolve(values.profiles)
  const temp = mkdtempSync(join(tmpdir(), 'xvp-profiles-'))
  process.once('exit', () => rmSync(temp, { recursive: true, force: true }))
  const hd = join(temp, 'dnxhd-720p25.mov')
  const hr = join(fixtures, 'mov-dnxhd-pcm_s16le.mov')
  execFileSync(
    'ffmpeg',
    [
      '-v',
      'error',
      '-nostdin',
      '-n',
      '-f',
      'lavfi',
      '-i',
      'testsrc2=size=1280x720:rate=25:duration=2',
      '-pix_fmt',
      'yuv422p',
      '-c:v',
      'dnxhd',
      '-profile:v',
      'dnxhd',
      '-b:v',
      '90M',
      '-threads',
      '3',
      hd,
    ],
    { timeout: 30000 },
  )
  profiles.set(hd, 'DNXHD')
  profiles.set(hr, 'DNXHR LB')
  positionals.push(
    hd,
    hr,
    ...['ivf-vp9.ivf', '3gp-h263-aac.3gp', 'fragmented.mp4', 'webm-vp9-opus.webm'].map((name) =>
      join(fixtures, name),
    ),
  )
}
let bitmapFile
if (values.bitmaps) {
  const { bitmapFixture } = await import('../../packages/xvp-web/tests/test-bitmap.mjs')
  const temp = mkdtempSync(join(tmpdir(), 'xvp-reference-'))
  process.once('exit', () => rmSync(temp, { recursive: true, force: true }))
  bitmapFile = join(temp, 'bitmap-subtitles.mkv')
  writeFileSync(bitmapFile, bitmapFixture({ motion: true }))
  positionals.push(bitmapFile)
}
if ((!engine && values.browser !== 'installed') || !positionals.length)
  throw Error('Use --browser chrome|firefox|webkit|installed and one or more local files')
const hash = (data) => createHash('sha256').update(data).digest('hex')
const sdk = resolve(values.sdk)
const files = [
  'index.js',
  ...readdirSync(join(sdk, 'assets'))
    .sort()
    .map((name) => 'assets/' + name),
]
const report = {
  started: new Date().toISOString(),
  planned: positionals.length,
  browser: values.browser,
  sdk: Object.fromEntries(files.map((file) => [file, hash(readFileSync(join(sdk, file)))])),
  ffmpeg: execFileSync('ffmpeg', ['-version'], { encoding: 'utf8' }).split('\n')[0],
  results: [],
}

// Start decoding from the beginning. An input-side seek could reproduce
// the same bad keyframe index, obscuring precisely the problem under test.
function native(file, start, options) {
  return execFileSync(
    'ffmpeg',
    [
      '-v',
      'error',
      '-threads',
      '1',
      '-filter_threads',
      '1',
      '-protocol_whitelist',
      'file',
      '-i',
      file,
      '-ss',
      String(start),
      ...options,
      'pipe:1',
    ],
    { timeout: 20000, maxBuffer: 2 * 1024 * 1024 },
  )
}

function measure(file, row, { info, outputs, subtitles, error }) {
  if (error) throw Error(String(error))
  row.sha256 = hash(readFileSync(file))
  const metadata = JSON.parse(
    execFileSync(
      'ffprobe',
      [
        '-v',
        'error',
        '-threads',
        '1',
        '-protocol_whitelist',
        'file',
        '-show_entries',
        'stream=codec_name,codec_type,profile:stream_disposition=attached_pic:format=format_name,duration,start_time',
        '-of',
        'json',
        file,
      ],
      { timeout: 10000 },
    ),
  )
  if (file === bitmapFile) {
    assert.deepEqual(
      metadata.streams.filter((s) => s.codec_type === 'subtitle').map((s) => s.codec_name),
      subtitleCodecs,
    )
    row.subtitles = subtitles
    verifyBitmapEvidence(subtitles)
  }
  const video = metadata.streams.find(
    (s) => s.codec_type === 'video' && !s.disposition?.attached_pic,
  )
  const stream = video ?? metadata.streams.find((s) => s.codec_type === 'audio')
  row.expected = stream?.codec_name
  row.profile = stream?.profile
  if (profiles.has(file)) {
    assert.equal(row.expected, 'dnxhd')
    assert.equal(row.profile, profiles.get(file), 'Wrong DNx profile')
  }
  row.format = metadata.format.format_name
  for (const key of [
    'codec',
    'audioOnly',
    'duration',
    'fps',
    'sound',
    'decoder',
    'openMs',
    'seekMs',
  ])
    row[key] = info[key]
  assert.ok(Number.isFinite(info.duration) && Number.isFinite(info.fps))
  assert.equal(info.codec, row.expected)
  assert.equal(info.decoder, 'FFmpeg · WASM')
  assert.equal(info.audioOnly, !video)
  assert.ok(info.duration > 0 && info.duration <= 120, 'Use clips up to two minutes')
  const target = info.duration * 0.55
  const pictures = []
  assert.equal(outputs.length, 2)
  for (const [index, output] of outputs.entries()) {
    const mark = index === 0 ? 0 : target
    assert.ok(
      Number.isFinite(output.time) && output.time >= mark - 0.5 && output.time <= mark + 2,
      'Measurement outside playback window',
    )
    const check = { target: mark }
    row.checks.push(check)
    if (video) {
      assert.ok(Number.isFinite(output.stamp) && output.draws >= 2)
      const time = output.stamp - Number(metadata.format.start_time ?? 0)
      const latency = info.sound ? Math.min(output.latency, 0.4) : 0
      Object.assign(check, { time, draws: output.draws, clock: output.time, latency })
      assert.ok(
        Math.abs(output.time - time - latency) <= Math.max(0.1, 1.5 / (info.fps || 15)),
        'Picture off clock',
      )
      const frame = native(file, Math.max(0, time - 0.001), [
        '-map',
        '0:V:0',
        '-frames:v',
        '1',
        '-vf',
        'scale=16:12:flags=area,format=gray',
        '-f',
        'rawvideo',
      ])
      const { luma } = output
      pictures.push(luma)
      check.error = pictureError(luma, frame)
      assert.ok(check.error < 18, 'Picture differs from sequential FFmpeg decode')
    } else {
      assert.ok(output.peak > 0.001 && output.nodes > 0)
      validateAudio(output.samples, output.rate, output.time)
      const start = Math.max(0, output.time - 0.35)
      // Some containers attach one timestamp to multiple decoded blocks.
      // Count decoded samples independently of those timestamps.
      const block = native(file, 0, [
        '-map',
        '0:a:0',
        '-t',
        '0.9',
        '-af',
        'pan=mono|c0=c0,atrim=start_sample=' + Math.round(start * output.rate) + ',asetpts=N/SR/TB',
        '-ar',
        String(output.rate),
        '-f',
        'f32le',
      ])
      const pcm = new Float32Array(block.buffer, block.byteOffset, block.length / 4)
      Object.assign(
        check,
        { peak: output.peak, nodes: output.nodes, time: output.time },
        matchAudio(output.samples, pcm, start, output.rate, output.time),
      )
      assert.ok(check.score > 0.8, 'Audio differs from sequential FFmpeg decode')
    }
  }
  if (video) {
    row.change = pictureError(...pictures)
    assert.ok(row.change > 0.5, 'No picture change across the seek')
  }
}

// Expose only the built SDK and the current CLI-selected clip. Reject
// cross-origin readers, stale results and payloads larger than two windows.
const token = randomUUID()
const assets = new Map(files.map((file) => ['/' + file, join(sdk, file)]))
for (const name of ['probe.mjs', 'reference-client.mjs'])
  assets.set('/' + name, new URL(name, import.meta.url))
const clips = positionals.map((name) => {
  const file = resolve(name)
  const stat = statSync(file)
  assert.ok(stat.isFile() && stat.size <= 64 * 1024 * 1024, 'Use a short clip under 64 MiB')
  return file
})
function save(file, result) {
  const row = { file: basename(file), checks: [], status: 'fail' }
  try {
    measure(file, row, result)
    row.status = 'pass'
  } catch (error) {
    row.reason = error.message.slice(0, 350)
    process.exitCode = 1
  }
  report.results.push(row)
  console.log(
    report.results.length + '/' + report.planned,
    row.file,
    row.status,
    row.reason?.split('\n')[0] ?? row.codec,
  )
  report.passed = report.results.filter((r) => r.status === 'pass').length
  report.failed = report.results.length - report.passed
  if (report.results.length === report.planned) report.finished = new Date().toISOString()
  if (values.report) {
    writeFileSync(values.report + '.tmp', JSON.stringify(report, null, 2))
    renameSync(values.report + '.tmp', values.report)
  }
}

function page() {
  return `<!doctype html><html lang="en"><meta charset="utf-8">
  <title>XVP · Reference checks</title><link rel="icon" href="data:,">
  <style>body{background:#0d1921;color:#eef8fc;font:1rem/1.5 system-ui;margin:6vh auto;width:min(86vw,46rem)}main{aspect-ratio:16/9;background:#061117}button{background:#a3efd9;color:#15232b;border:0;border-radius:.5rem;padding:.7rem 1rem;margin:1.5rem 1rem 0 0;font:inherit;font-weight:650}output{font-variant-numeric:tabular-nums}</style>
  <h1>XVP · Reference checks</h1><p>Keep this tab visible during playback. Sound is measured before muting.</p>
  <main></main><button disabled data-token="${token}" data-index="${report.results.length}" data-failed="${report.failed || 0}" data-total="${report.planned}">Start checks</button><output></output>
  <script type="module" src="/reference-client.mjs"></script></html>`
}
let launched
const server = createServer(async (req, res) => {
  res.setHeader('Cross-Origin-Resource-Policy', 'same-origin')
  res.setHeader('X-Frame-Options', 'DENY')
  res.setHeader('Cache-Control', 'no-store')
  if ('http://' + req.headers.host !== base || (req.headers.origin && req.headers.origin !== base))
    return res.writeHead(403).end()
  const send = (type, body) => res.writeHead(200, { 'Content-Type': type }).end(body)
  try {
    if (req.method === 'GET') {
      if (req.url === '/') return send('text/html; charset=utf-8', page())
      if (assets.has(req.url))
        return send(
          req.url.endsWith('.wasm') ? 'application/wasm' : 'text/javascript',
          readFileSync(assets.get(req.url)),
        )
    }
    const index = report.results.length
    const file = clips[index]
    const ua = req.headers['user-agent']
    if (!file || !ua || req.headers['x-xvp-run'] !== token || (report.agent && report.agent !== ua))
      return res.writeHead(403).end()
    if (req.method === 'GET' && req.url === '/clip/' + index) {
      if (!report.agent) {
        report.agent = ua
        if (!engine) {
          const match = ua.match(/(Firefox|Chrome|Version)\/([\d.]+)/)
          report.browser =
            match?.[1] === 'Version' && ua.includes('Safari/')
              ? 'safari'
              : (match?.[1]?.toLowerCase() ?? 'other')
          report.version = match?.[2] ?? 'unknown'
          report.installed = true
          console.log(ua)
        }
      }
      if (file === bitmapFile) res.setHeader('x-xvp-bitmaps', '1')
      res.setHeader('x-xvp-name', encodeURIComponent(basename(file)))
      return send('application/octet-stream', readFileSync(file))
    }
    if (req.method !== 'POST' || req.headers.origin !== base || req.url !== '/result/' + index)
      return res.writeHead(404).end()
    let body = ''
    req.setEncoding('utf8')
    for await (const part of req) {
      body += part
      if (body.length > 128 * 1024) return res.writeHead(413).end()
    }
    if (index !== report.results.length) return res.writeHead(409).end()
    save(file, JSON.parse(body))
    if (report.finished && !engine) res.once('finish', () => server.close())
    // Retire long-lived headless Chrome processes on macOS only between
    // cases, as in the catalogue runner. Never replace a failed result.
    const retire =
      values.browser === 'chrome' &&
      process.platform === 'darwin' &&
      performance.now() - launched > 15000
    send('application/json', JSON.stringify({ failed: report.failed, retire }))
  } catch (error) {
    console.error(error.message)
    res.writeHead(400).end()
  }
})
await new Promise((ready) => server.listen(0, '127.0.0.1', ready))
const base = 'http://127.0.0.1:' + server.address().port
if (!engine) console.log('Open ' + base + '/ in the installed browser and start checks.')
else {
  try {
    while (!report.finished) {
      launched = performance.now()
      const browser = await engine.launch(values.browser === 'chrome' ? { channel: 'chrome' } : {})
      try {
        report.version = browser.version()
        const tab = await browser.newPage()
        tab.on('pageerror', (error) => console.error(error.message))
        await tab.goto(base)
        await tab.waitForFunction(
          () => {
            const start = document.querySelector('button')
            return !start.disabled || start.textContent === 'Stopped'
          },
          undefined,
          { timeout: 30000 },
        )
        assert.notEqual(
          await tab.locator('button').innerText(),
          'Stopped',
          await tab.locator('output').innerText(),
        )
        await tab.getByRole('button', { name: 'Start checks' }).click()
        await tab.waitForFunction(
          () =>
            ['Complete', 'Stopped', 'Next batch'].includes(
              document.querySelector('button').textContent,
            ),
          undefined,
          { timeout: 60000 * (report.planned - report.results.length + 1) },
        )
        assert.notEqual(
          await tab.locator('button').innerText(),
          'Stopped',
          await tab.locator('output').innerText(),
        )
      } finally {
        await browser.close()
      }
    }
  } finally {
    server.close()
  }
}
