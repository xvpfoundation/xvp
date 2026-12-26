// Serves the player, the media of the lab and its faults to browsers and devices.
import { execFileSync } from 'node:child_process'
import { createServer } from 'node:http'
import { createHash } from 'node:crypto'
import {
  constants,
  createReadStream,
  lstatSync,
  readFileSync,
  readdirSync,
  statSync,
} from 'node:fs'
import { extname, join } from 'node:path'
import { pathToFileURL } from 'node:url'
import { pipeline } from 'node:stream'
import { once } from 'node:events'
import { corpus } from './generate.mjs'
import { matrix } from './codec-matrix.mjs'
import { range } from './range.mjs'
import { roleFixtures } from './role-fixtures.mjs'
import { broadcast, streamRoutes, subtitleRoutes } from './streams.mjs'

const types = {
  '.html': 'text/html; charset=utf-8',
  '.css': 'text/css',
  '.js': 'text/javascript',
  '.mjs': 'text/javascript',
  '.gz': 'application/gzip',
  '.xz': 'application/x-xz',
  '.txt': 'text/plain; charset=utf-8',
  '.wasm': 'application/wasm',
  '.svg': 'image/svg+xml',
  '.woff2': 'font/woff2',
  '.png': 'image/png',
  '.mp4': 'video/mp4',
  '.m4a': 'audio/mp4',
  '.aac': 'audio/aac',
  '.mp3': 'audio/mpeg',
  '.ogg': 'audio/ogg',
  '.opus': 'audio/ogg',
  '.flac': 'audio/flac',
  '.wav': 'audio/wav',
  '.aiff': 'audio/aiff',
  '.au': 'audio/basic',
  '.caf': 'audio/x-caf',
  '.w64': 'audio/x-w64',
  '.wv': 'audio/x-wavpack',
  '.tta': 'audio/x-tta',
  '.dv': 'video/dv',
  '.rm': 'application/vnd.rn-realmedia',
  '.ivf': 'video/x-ivf',
  '.avi': 'video/x-msvideo',
  '.asf': 'video/x-ms-asf',
  '.wmv': 'video/x-ms-wmv',
  '.flv': 'video/x-flv',
  '.mpg': 'video/mpeg',
  '.vob': 'video/mpeg',
  '.3gp': 'video/3gpp',
  '.mxf': 'application/mxf',
  '.wtv': 'video/x-ms-wtv',
  '.gxf': 'application/gxf',
  '.nut': 'video/x-nut',
  '.y4m': 'video/x-yuv4mpeg',
  '.mkv': 'video/x-matroska',
  '.mov': 'video/quicktime',
  '.webm': 'video/webm',
  '.ts': 'video/mp2t',
  '.m3u8': 'application/vnd.apple.mpegurl',
  '.m3u': 'audio/x-mpegurl',
  '.mpd': 'application/dash+xml',
  '.m4s': 'video/iso.segment',
  '.srt': 'application/x-subrip',
  '.vtt': 'text/vtt',
}

function send(req, res, file, ranges = true) {
  if (res.destroyed) return
  const size = statSync(file).size
  res.setHeader('Content-Type', types[extname(file)])
  res.setHeader('Accept-Ranges', ranges ? 'bytes' : 'none')
  const header = ranges && req.method === 'GET' && req.headers.range
  const slice = header ? range(header, size) : undefined
  if (header && !slice) return res.writeHead(416, { 'Content-Range': 'bytes */' + size }).end()
  if (slice) res.setHeader('Content-Range', `bytes ${slice.start}-${slice.end}/${size}`)
  res.writeHead(slice ? 206 : 200, { 'Content-Length': slice ? slice.end - slice.start + 1 : size })
  if (req.method === 'HEAD') return res.end()
  pipeline(createReadStream(file, slice), res, () => {}) // The player regularly cancels partial reads.
}

// Publish two complete six-second periods at a time. At the epoch the window
// spans [60, 72). Keep the same availability origin across every rollover.
// Direct UTC timing lets native clients synchronize without an external NTP call.
export function dvrManifest(xml, epoch, now) {
  const start = 60 + 6 * Math.floor((now - epoch) / 6000)
  const [body] = xml.match(/<Period [\s\S]*?<\/Period>/)
  const period = (t) =>
    body.replace(/<Period [^>]+>/, '<Period start="PT' + t + 'S" duration="PT6S">')
  const availability = new Date(epoch - 72_000).toISOString()
  const clock = new Date(now).toISOString()
  return (
    '<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" profiles="urn:mpeg:dash:profile:isoff-live:2011" type="dynamic" ' +
    `availabilityStartTime="${availability}" publishTime="${clock}" minBufferTime="PT2S" ` +
    'minimumUpdatePeriod="PT0.5S" timeShiftBufferDepth="PT12S" suggestedPresentationDelay="PT3S">' +
    period(start) +
    period(start + 6) +
    `<UTCTiming schemeIdUri="urn:mpeg:dash:utc:direct:2014" value="${clock}"/></MPD>`
  )
}

function addScenarios(routes, cases, dir) {
  roleFixtures(routes)
  const segments = streamRoutes(routes)
  subtitleRoutes(routes, segments, join(dir, 'vod.mpd'))
  // Native clients cannot intercept requests with Playwright. Serve the
  // sliding timeline and repeated sidx period fixtures on loopback too.
  const dash = (res, body) =>
    res
      .writeHead(200, {
        'Content-Type': 'application/dash+xml',
        'Content-Length': Buffer.byteLength(body),
        'Cache-Control': 'no-store',
      })
      .end(body)
  routes.set('/media/rolling.mpd', (req, res) => {
    const params = new URL(req.url, 'http://localhost').searchParams
    const until = Number(params.get('expand'))
    let vod = readFileSync(join(dir, 'vod.mpd'), 'utf8')
    // FFmpeg versions round the same final presentation to 5.9 or 6.0 s.
    // Exercise both declared lengths with identical fragment timelines.
    const length = params.get('declared')
    if (params.has('finish') && (length === '5.9' || length === '6.0'))
      vod = vod.replace(
        /mediaPresentationDuration="PT[0-9.]+S"/,
        'mediaPresentationDuration="PT' + length + 'S"',
      )
    if (params.has('finish') && Date.now() >= Number(params.get('finish'))) return dash(res, vod)
    const xml = vod.replace('type="static"', 'type="dynamic" minimumUpdatePeriod="PT0.25S"')
    dash(res, Date.now() < until ? xml.replace(/<S d="\d+"[^>]*\/>/g, '') : xml)
  })
  // Slow or fail exactly the second high-resolution fragment. The real
  // initialization objects and all audio requests remain untouched.
  for (const mode of ['slow', 'fail']) {
    routes.set('/media/' + mode + '.mpd', (_, res) => {
      const xml = readFileSync(join(dir, 'ladder.mpd'), 'utf8')
      dash(res, xml.replaceAll('media="abr-', 'media="' + mode + '-abr-'))
    })
    for (const name of readdirSync(dir).filter((file) => /^abr-\d+-\d+\.m4s$/.test(file))) {
      routes.set('/media/' + mode + '-' + name, (req, res) => {
        const file = join(dir, name)
        if (name !== 'abr-1-2.m4s') return send(req, res, file)
        if (mode === 'fail') return res.writeHead(503).end()
        const delay = setTimeout(() => send(req, res, file), 1400)
        res.once('close', () => clearTimeout(delay))
      })
    }
  }
  routes.set('/media/expired.mpd', (_, res) => {
    const xml = readFileSync(join(dir, 'ladder.mpd'), 'utf8')
    dash(res, xml.replace(/(<Representation id="1"[\s\S]*?initialization=")[^"]+/, '$1expired.m4s'))
  })
  routes.set('/media/expired.m4s', (_, res) => res.writeHead(401).end())
  routes.set('/media/changed.mpd', (_, res) => {
    const xml = readFileSync(join(dir, 'ladder.mpd'), 'utf8')
    const [period] = xml.match(/<Period [\s\S]*?<\/Period>/)
    const reduced = period
      .replace(/<Representation id="1"[\s\S]*?<\/Representation>/, '')
      .replace(/<Period [^>]+>/, '<Period start="PT6S">')
    dash(res, '<MPD mediaPresentationDuration="PT12S">' + period + reduced + '</MPD>')
  })
  // Each period reuses the six-second ladder with a fresh local media clock.
  // A fixed epoch lets tests place the first rollover after a seek.
  const dvrEpoch = Date.now()
  routes.set('/media/dvr.mpd', (req, res) => {
    const now = Date.now()
    const requested = Number(new URL(req.url, 'http://localhost').searchParams.get('epoch'))
    const epoch =
      Number.isSafeInteger(requested) && requested > 0 && requested <= now ? requested : dvrEpoch
    const xml = readFileSync(join(dir, 'ladder.mpd'), 'utf8')
    dash(res, dvrManifest(xml, epoch, now))
  })
  routes.set('/media/periods.mpd', (_, res) => {
    const segment = 'chunk-stream0-00001.m4s'
    const bytes = readFileSync(join(dir, segment))
    const first = bytes.indexOf('sidx') - 4
    const last = first + bytes.readUInt32BE(first) - 1
    const period = `<Period duration="PT2S"><AdaptationSet mimeType="video/mp4" codecs="avc1.640015"><Representation bandwidth="186211"><BaseURL>${segment}</BaseURL><SegmentBase indexRange="${first}-${last}"><Initialization sourceURL="init-stream0.m4s"/></SegmentBase></Representation></AdaptationSet></Period>`
    dash(res, '<MPD mediaPresentationDuration="PT4S">' + period + period + '</MPD>')
  })
  const add = (id, path, options = {}) =>
    cases.push({
      id,
      path,
      group: 'Network',
      container: 'mp4',
      video: 'h264',
      audio: 'aac',
      protocol: 'file',
      stamped: true,
      expect: 'play',
      ...options,
    })
  const ref = join(dir, 'mp4-h264-aac.mp4')
  routes.set('/network/chunked.mp4', (_, res) => {
    res.writeHead(200, { 'Content-Type': 'video/mp4' })
    pipeline(createReadStream(ref), res, () => {})
  })
  routes.set('/network/private.mp4', (req, res) => {
    if (req.headers.authorization !== 'Bearer fixture') return res.writeHead(401).end()
    send(req, res, ref)
  })
  // A partial body with a strong validator must resume at exactly byte 4096.
  // Each route is stateless so concurrent readers can exercise it independently.
  for (const variant of ['resume', 'mutated']) {
    routes.set('/network/' + variant + '.mp4', (req, res) => {
      const total = statSync(ref).size
      const part = range(req.headers.range, total)
      if (!part) return res.writeHead(416).end()
      res.setHeader('ETag', variant === 'mutated' && part.start === 4096 ? '"v2"' : '"v1"')
      if (part.start !== 0 || part.end < 4096) return send(req, res, ref)
      res.writeHead(206, {
        'Content-Range': `bytes 0-${part.end}/${total}`,
        'Content-Type': 'video/mp4',
      })
      res.end(readFileSync(ref).subarray(0, 4096))
    })
  }
  routes.set('/network/timeout.mp4', (req, res) => {
    const timer = setTimeout(() => send(req, res, ref), 3000)
    res.once('close', () => clearTimeout(timer))
  })
  // Deliver two-second TS bursts. A short jitter buffer covers the first
  // two late arrivals. The fourth arrives after that reserve is exhausted.
  routes.set('/network/jitter.ts', (_, res) => {
    res.writeHead(200, { 'Content-Type': 'video/mp2t' })
    const timers = [0, 2550, 4650, 8750, 10000, 12000].map((delay, index) =>
      setTimeout(() => res.write(segments[index]), delay),
    )
    res.once('close', () => timers.forEach(clearTimeout))
  })
  // The programme clock advances across connections. The first two windows
  // close early, then the third continues streaming successive segments.
  routes.set('/network/rejoin.ts', (req, res) => {
    const start = Number(new URL(req.url, 'http://localhost').searchParams.get('start'))
    let index = Math.floor((Date.now() - start) / 2000)
    if (!(index >= 0 && index < segments.length)) return res.writeHead(400).end()
    res.writeHead(200, { 'Content-Type': 'video/mp2t' })
    res.write(segments[index])
    if (index < 2) return res.end()
    const timer = setInterval(() => {
      if (!res.writableNeedDrain) res.write(segments[++index % segments.length])
    }, 2000)
    res.once('close', () => clearInterval(timer))
  })
  for (const mode of ['no-range', 'slow', 'no-head', 'redirect', 'missing', 'oversize']) {
    const path = '/network/' + mode + '.mp4'
    add(mode, path, ['missing', 'oversize'].includes(mode) ? { expect: 'reject' } : {})
    routes.set(path, (req, res) => {
      if (mode === 'missing') return res.writeHead(404).end()
      if (mode === 'oversize') {
        // Firefox can defer fetch resolution until it receives body bytes.
        // Leave the connection open to verify rejection before a full download.
        res.writeHead(200, { 'Content-Type': 'video/mp4', 'Content-Length': 64 * 1024 * 1024 + 1 })
        return res.write(Buffer.alloc(1024))
      }
      if (mode === 'redirect')
        return res.writeHead(307, { Location: '/media/mp4-h264-aac.mp4' }).end()
      if (mode === 'no-head' && req.method === 'HEAD') return res.writeHead(405).end()
      if (mode === 'slow') return setTimeout(() => send(req, res, ref), 110)
      send(req, res, ref, mode !== 'no-range')
    })
  }
  const live = { stamped: false, live: true, protocol: 'ts', container: 'ts' }
  add('live-hls', '/live.m3u8', { ...live, container: 'HLS', protocol: 'hls', group: 'Streaming' })
  add('live-ts', '/channel.ts', { ...live, group: 'Streaming' })
  add('live-ts-wasm', '/channel.ts', { ...live, protocol: 'ts-wasm', group: 'Streaming' })
  add('live-join', '/join.ts', { ...live, group: 'Streaming' })
  add('live-join-wasm', '/join.ts', { ...live, protocol: 'ts-wasm', group: 'Streaming' })
  add('live-multi-audio', '/network/multiplex.ts', { ...live, group: 'Streaming' })
  const adaptive = { group: 'Streaming', container: 'DASH', protocol: 'dash', stamped: false }
  add('dash-ladder', '/media/ladder.mpd', adaptive)
  add('live-dash', '/media/dvr.mpd', { ...adaptive, live: true })
  // Multiple audio PIDs and fast video expose starvation behind a full display queue.
  routes.set('/network/multiplex.ts', broadcast(join(dir, '1080p60.mp4'), { audioTracks: 5 }))
  routes.set('/legacy.ts', broadcast(join(dir, 'ts-mpeg2video-ac3.ts')))
  add('live-mpeg2-ac3', '/legacy.ts', {
    ...live,
    group: 'Streaming',
    video: 'mpeg2video',
    audio: 'ac3',
  })
  for (const fault of ['stall', 'disconnect']) {
    const path = '/network/' + fault + '.ts'
    add(fault, path, { ...live, expect: 'recover' })
    // Repeat the fault on every attempt. Each client sees the same sequence, even concurrently.
    routes.set(path, (_, res) => {
      res.writeHead(200, { 'Content-Type': 'video/mp2t' })
      res.write(segments[0])
      if (fault === 'disconnect') res.end()
      else res.setTimeout(15000, () => res.destroy())
    })
  }
}

const fullSources = new Map([
  ['chrome', { browser: 'chrome', suffix: '.json' }],
  ['chromium', { browser: 'chromium', suffix: '-full-chromium.json' }],
  ['firefox', { browser: 'firefox', suffix: '-full-firefox.json' }],
  ['webkit', { browser: 'webkit', suffix: '-full-webkit.json' }],
  ['installed-safari', { browser: 'safari', installed: true }],
  ['installed-chrome', { browser: 'chrome', installed: true }],
  ['installed-firefox', { browser: 'firefox', installed: true }],
])

const matrixIds = new Set(matrix)
const reportSources = new Map(fullSources)
for (const [source, { browser, installed }] of fullSources) {
  reportSources.set('matrix-' + source, {
    browser,
    installed,
    matrix: true,
    suffix: installed ? undefined : '-selection-matrix-' + browser + '-wasm.json',
  })
}

// Both runners publish progress by atomic rename. A run can be in flight,
// but even then its declared size and completed checks must fit this catalogue.
function matchesCatalogue(report, ids) {
  const { repeat, total, results, finished } = report
  if (
    !Number.isInteger(repeat) ||
    repeat < 1 ||
    repeat > 100 ||
    total !== ids.size * repeat ||
    !Array.isArray(results) ||
    results.length > total ||
    (finished && results.length !== total)
  )
    return false
  const seen = new Set()
  for (const row of results) {
    if (
      !ids.has(row?.id) ||
      !Number.isInteger(row.iteration) ||
      row.iteration < 1 ||
      row.iteration > repeat
    )
      return false
    seen.add(row.id + '/' + row.iteration)
  }
  return seen.size === results.length
}

function latestReport(
  dir,
  { key, build, ids },
  { browser, suffix, installed = false, matrix: subset = false },
) {
  const prefix = key + '-' + build
  // Installed pages share one filename pattern. Check newest starts first,
  // skipping other browsers and selections without accepting a path from HTTP.
  const names = suffix
    ? [prefix + suffix]
    : readdirSync(dir)
        .filter(
          (name) =>
            name.startsWith(prefix) && /^-installed-\d{13}\.json$/.test(name.slice(prefix.length)),
        )
        .sort()
        .reverse()
  for (const name of names) {
    const file = join(dir, name)
    if (!lstatSync(file, { throwIfNoEntry: false })?.isFile()) continue
    const text = readFileSync(file, {
      encoding: 'utf8',
      flag: constants.O_RDONLY | constants.O_NOFOLLOW,
    })
    let report
    try {
      report = JSON.parse(text)
    } catch {
      continue
    }
    if (
      report?.key === key &&
      report.build === build &&
      report.mode === (subset ? 'selection' : 'full') &&
      (report.software ?? false) === subset &&
      report.browser === browser &&
      (report.installed ?? false) === installed &&
      typeof report.version === 'string' &&
      matchesCatalogue(report, subset ? matrixIds : ids)
    )
      return text
  }
  return 'null'
}

export async function serve(
  port = 0,
  { mediaOnly = false, installed, reportsDir = '.lab', extraFiles = [], captionRoutes } = {},
) {
  const { dir, key, cases, ffmpeg } = corpus()
  const routes = new Map(captionRoutes)
  // The two constant-rate clips have six seconds of video from PTS zero.
  // Keep the frame oracle independent of timestamps reported by the player.
  const rates = new Map([
    ['1080p60', 60],
    ['uhd', 24],
  ])
  for (const item of cases) {
    if (rates.has(item.id)) item.cadenceFps = rates.get(item.id)
  }
  addScenarios(routes, cases, dir)
  const build = mediaOnly
    ? 'media'
    : createHash('sha256')
        .update(readFileSync('dist/index.html'))
        .update(readFileSync('dist/codecs/build.txt'))
        .digest('hex')
        .slice(0, 12)
  const report = join(reportsDir, key + '-' + build + '.json')
  const identity = { key, build, ids: new Set(cases.map(({ id }) => id)) }
  const files = new Map(
    mediaOnly
      ? []
      : [
          ['/', 'lab/web/index.html'],
          ['/lab.js', 'lab/web/lab.js'],
          ['/browser-runner.js', 'lab/web/browser-runner.js'],
          ['/frame.js', 'lab/web/frame.js'],
          ['/probe.mjs', 'lab/web/probe.mjs'],
          ['/lab.css', 'lab/web/lab.css'],
          ['/fonts/mona-sans.woff2', 'apps/site/src/fonts/mona-sans.woff2'],
          ['/codec-notice.html', 'dist/codec-notice.html'],
          ['/THIRD-PARTY-NOTICES.txt', 'dist/THIRD-PARTY-NOTICES.txt'],
          ['/night-signal.mp4', 'dist/night-signal.mp4'],
          ['/xvp.svg', 'dist/xvp.svg'],
        ],
  )
  for (const [root, prefix] of [
    [dir, '/media/'],
    ...(mediaOnly
      ? []
      : [
          ['dist/assets', '/assets/'],
          ['dist/codecs', '/codecs/'],
        ]),
  ]) {
    for (const entry of readdirSync(root, { withFileTypes: true })) {
      if (entry.isFile() && Object.hasOwn(types, extname(entry.name)))
        files.set(prefix + entry.name, join(root, entry.name))
    }
  }
  for (const [url, file] of extraFiles) {
    if (!url.startsWith('/bench/') || files.has(url) || !Object.hasOwn(types, extname(file)))
      throw Error('Invalid comparison asset ' + url)
    files.set(url, file)
  }
  const runner = mediaOnly
    ? undefined
    : readFileSync('dist/index.html', 'utf8').replace(
        '<head>',
        '<head><script type="module" src="/frame.js"></script>',
      )
  // In the lab the player always has the test library. Show it from the first paint, except in
  // the preview of a case.
  const player = mediaOnly
    ? undefined
    : readFileSync('dist/index.html', 'utf8')
        .replace('<a id="lab-link" hidden>', '<a id="lab-link" href="/">')
        .replace('<aside id="library" hidden', '<aside id="library"')
  // The player can deep-link these unscored examples without changing the
  // reference catalogue, its counters, or the identity of archived reports.
  const demos = ['hls', 'dash'].map((protocol) => ({
    id: 'subtitles-' + protocol,
    path: '/media/subtitles.' + (protocol === 'hls' ? 'm3u8' : 'mpd'),
    group: 'Captions',
    container: protocol.toUpperCase(),
    protocol,
    video: 'h264',
    audio: 'aac',
  }))
  if (captionRoutes) {
    demos.push(
      { ...demos[0], id: 'subtitles-ts', path: '/cc.m3u8' },
      { ...demos[0], id: 'subtitles-fmp4', path: '/cc-mp4.m3u8' },
    )
  }
  const catalogue = JSON.stringify({ key, build, ffmpeg, cases, matrix, demos })
  let liveConnections = 0
  const server = createServer((req, res) => {
    const host = '127.0.0.1:' + server.address().port
    if (req.headers.host !== host) return res.writeHead(403).end()
    const origin = req.headers.origin
    if (
      origin &&
      origin !== 'http://' + host &&
      !/^http:\/\/(127\.0\.0\.1|localhost):51(?:73|8[23])$/.test(origin)
    )
      return res.writeHead(403).end()
    if (origin) res.setHeader('Access-Control-Allow-Origin', origin)
    res.setHeader('Access-Control-Allow-Headers', 'Range')
    res.setHeader('Access-Control-Expose-Headers', 'Content-Range, Accept-Ranges')
    res.setHeader('Cache-Control', 'no-store')
    res.setHeader('X-Content-Type-Options', 'nosniff')
    res.setHeader('X-Frame-Options', 'SAMEORIGIN')
    if (installed && req.url === '/installed') {
      if (req.method === 'POST' && origin !== 'http://' + host) return res.writeHead(403).end()
      return installed(req, res)
    }
    if (req.method === 'OPTIONS') return res.writeHead(204).end()
    if (!['GET', 'HEAD'].includes(req.method)) return res.writeHead(405).end()
    const path = req.url.split('?')[0]
    try {
      if (path === '/api/cases')
        return res.writeHead(200, { 'Content-Type': 'application/json' }).end(catalogue)
      if (path === '/report.json') {
        const params = new URLSearchParams(req.url.slice(path.length))
        const names = params.getAll('source')
        const source = reportSources.get(names[0] ?? 'chrome')
        if (!source || names.length > 1) return res.writeHead(400).end()
        const data = latestReport(reportsDir, identity, source)
        return res.writeHead(200, { 'Content-Type': 'application/json' }).end(data)
      }
      if (path === '/runner' && runner)
        return res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' }).end(runner)
      if (path === '/player' && player)
        return req.headers['sec-fetch-dest'] === 'iframe'
          ? send(req, res, 'dist/index.html')
          : res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' }).end(player)
      if (path.endsWith('.woff2')) res.setHeader('Cache-Control', 'max-age=3600')
      const file = files.get(path)
      if (file) return send(req, res, file)
      const route = routes.get(path)
      if (!route) return res.writeHead(404).end()
      if (['/channel.ts', '/join.ts', '/legacy.ts', '/network/multiplex.ts'].includes(path)) {
        if (req.method === 'HEAD') return res.writeHead(200, { 'Content-Type': 'video/mp2t' }).end()
        if (liveConnections >= 4 || req.headers['sec-fetch-site'] === 'cross-site')
          return res.writeHead(429).end()
        liveConnections++
        res.once('close', () => liveConnections--)
      }
      if (path === '/network/oversize.mp4') res.setTimeout(3000, () => res.destroy())
      route(req, res)
    } catch {
      if (!res.headersSent) res.writeHead(500)
      res.end()
    }
  })
  server.maxConnections = 96
  server.listen(port, '127.0.0.1')
  await once(server, 'listening')
  return { server, base: 'http://127.0.0.1:' + server.address().port, cases, report, build, key }
}

// Check the source made by xvp-lab's sustained-clip. Android may report a
// smaller output format even when the decoder receives all 3840 × 2160 pixels.
export function validateSustainedStreams(streams, profile = '4k60') {
  if (!['1080p60', '4k60'].includes(profile)) throw Error('Unknown sustained fixture')
  const hd = profile === '1080p60'
  const video = streams.find((s) => s.codec_type === 'video')
  const audio = streams.find((s) => s.codec_type === 'audio')
  if (
    streams.length !== 2 ||
    video?.codec_name !== 'h264' ||
    video.width !== (hd ? 1920 : 3840) ||
    video.height !== (hd ? 1080 : 2160) ||
    video.pix_fmt !== 'yuv420p' ||
    video.avg_frame_rate !== '60/1' ||
    Number(video.nb_frames) !== 7800 ||
    audio?.codec_name !== 'aac' ||
    audio.channels !== 2 ||
    Number(audio.sample_rate) !== 48000 ||
    !streams.every((s) => Math.abs(Number(s.duration) - 130) <= 0.05)
  )
    throw Error(
      'Expected the 130-second ' + profile.toUpperCase() + ' H.264 and stereo AAC fixture',
    )
}

export async function sustainedFixture(profile = '4k60') {
  if (!['1080p60', '4k60'].includes(profile)) throw Error('Unknown sustained fixture')
  const file = '.lab/sustained/' + profile + '.mp4'
  const before = lstatSync(file, { throwIfNoEntry: false })
  if (!before?.isFile()) throw Error('Prepare ' + file + ' using lab/README.md first')
  const { streams } = JSON.parse(
    execFileSync(
      'ffprobe',
      [
        '-v',
        'error',
        '-protocol_whitelist',
        'file',
        '-threads',
        '1',
        '-show_entries',
        'stream=codec_type,codec_name,width,height,pix_fmt,nb_frames,avg_frame_rate,sample_rate,channels,duration',
        '-of',
        'json',
        file,
      ],
      { timeout: 10000 },
    ),
  )
  validateSustainedStreams(streams, profile)
  const hash = createHash('sha256')
  for await (const chunk of createReadStream(file)) hash.update(chunk)
  const after = lstatSync(file)
  if (['dev', 'ino', 'size', 'ctimeMs', 'mtimeMs'].some((key) => before[key] !== after[key]))
    throw Error('Sustained fixture changed during verification')
  return { file, bytes: before.size, sha256: hash.digest('hex'), streams }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const mediaOnly = process.argv.includes('--media-only')
  const extraFiles = []
  if (process.argv.includes('--sync')) {
    const file = '.lab/android-sync/sync.mp4'
    if (!lstatSync(file, { throwIfNoEntry: false })?.isFile())
      throw Error('Run sh script/lab.sh sync-clip .lab/android-sync 12 first')
    extraFiles.push(['/bench/sync.mp4', file])
  }
  if (process.argv.includes('--4k60')) {
    const fixture = await sustainedFixture()
    console.error('XVP_SUSTAINED ' + JSON.stringify(fixture))
    extraFiles.push(['/bench/4k60.mp4', fixture.file])
  }
  const { base, cases } = await serve(5185, { mediaOnly, extraFiles })
  if (mediaOnly) console.log('XVP_MEDIA_READY')
  else console.log('XVP lab •', cases.length, 'cases •', base + '/')
}
