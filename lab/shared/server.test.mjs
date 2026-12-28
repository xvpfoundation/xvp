import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { after, test } from 'node:test'
import { once } from 'node:events'
import { PassThrough } from 'node:stream'
import { broadcast } from './streams.mjs'
import { dvrManifest, serve } from './server.mjs'

const { server, base, cases } = await serve()
after(() => {
  server.close()
  server.closeAllConnections()
})
const get = (path, init) => fetch(base + path, init)
const file = '/media/mp4-h264-aac.mp4'
test('catalogue and delivered fixtures match, including playlist dependencies', async () => {
  const data = await (await get('/api/cases')).json()
  assert.deepEqual(data.cases, cases)
  assert.equal(new Set(cases.map((item) => item.id)).size, cases.length)
  for (const item of cases.filter(({ path }) => path.startsWith('/media/'))) {
    const res = await get(item.path, { method: 'HEAD' })
    assert.equal(res.status, 200, item.path)
    assert.ok(+res.headers.get('Content-Length') > 0, item.path)
  }
  for (const name of ['adaptive', 'high', 'low', 'fragmented']) {
    const manifest = await (await get('/media/' + name + '.m3u8')).text()
    for (const line of manifest.split('\n')) {
      const asset = line.startsWith('#') ? line.match(/URI="([^"]+)"/)?.[1] : line
      if (asset) assert.equal((await get('/media/' + asset, { method: 'HEAD' })).status, 200)
    }
  }
})
test('rolling DASH can finalize the existing timeline without changing fragments', async () => {
  const live = await (await get('/media/rolling.mpd?finish=9999999999999')).text()
  const ended = await (await get('/media/rolling.mpd?finish=1')).text()
  assert.match(live, /type="dynamic"/)
  assert.match(ended, /type="static"/)
  assert.equal(ended, await (await get('/media/vod.mpd')).text())
  assert.equal(live.slice(live.indexOf('<Period')), ended.slice(ended.indexOf('<Period')))
  for (const length of ['5.9', '6.0']) {
    for (const finish of ['9999999999999', '1']) {
      const fixture = await (
        await get('/media/rolling.mpd?finish=' + finish + '&declared=' + length)
      ).text()
      assert.ok(fixture.includes('mediaPresentationDuration="PT' + length + 'S"'))
      assert.equal(fixture.slice(fixture.indexOf('<Period')), ended.slice(ended.indexOf('<Period')))
    }
  }
})
test('live DASH has a stable availability origin and a local UTC clock across period changes', async () => {
  const epoch = Date.now() - 15000
  const source = await (await get('/media/ladder.mpd')).text()
  const live = await (await get('/media/dvr.mpd?epoch=' + epoch)).text()
  const publishMs = Date.parse(live.match(/publishTime="([^"]+)"/)[1])
  assert.equal(live, dvrManifest(source, epoch, publishMs))
  for (const [elapsed, starts] of [
    [0, [60, 66]],
    [5999, [60, 66]],
    [6000, [66, 72]],
    [30000, [90, 96]],
  ]) {
    const xml = dvrManifest(source, epoch, epoch + elapsed)
    assert.equal(Date.parse(xml.match(/availabilityStartTime="([^"]+)"/)[1]), epoch - 72000)
    const utc = xml.match(/<UTCTiming schemeIdUri="urn:mpeg:dash:utc:direct:2014" value="([^"]+)"/)
    assert.equal(Date.parse(utc[1]), epoch + elapsed)
    assert.deepEqual(
      [...xml.matchAll(/<Period start="PT(\d+)S" duration="PT6S">/g)].map((m) => Number(m[1])),
      starts,
    )
  }
})
test('same-language audio role fixtures keep distinct dispositions and segments', async () => {
  const master = await (await get('/roles/master.m3u8')).text()
  const audio = master.split('\n').filter((s) => s.startsWith('#EXT-X-MEDIA:TYPE=AUDIO'))
  assert.equal(audio.length, 2)
  assert.ok(audio.every((s) => s.includes('LANGUAGE="en"')))
  assert.doesNotMatch(audio[0], /describes-video/)
  assert.match(audio[1], /CHARACTERISTICS="public\.accessibility\.describes-video"/)
  const mixes = []
  for (const track of audio) {
    const url = '/roles/' + track.match(/URI="([^"]+)"/)[1]
    const body = await (await get(url)).text()
    const chunk = body.split('\n').find((s) => s.endsWith('.ts'))
    const data = await get('/roles/' + chunk)
    assert.equal(data.status, 200)
    mixes.push(Buffer.from(await data.arrayBuffer()))
  }
  assert.notDeepEqual(mixes[0], mixes[1])
  const bytes = Buffer.from(await (await get('/roles/mixes.mka')).arrayBuffer())
  // Reading only the headers can close the pipe while Node is still writing the file.
  const probe = JSON.parse(
    execFileSync(
      'ffprobe',
      [
        '-v',
        'error',
        '-count_packets',
        '-show_entries',
        'stream=nb_read_packets:stream_tags=language:stream_disposition=visual_impaired,default',
        '-of',
        'json',
        'pipe:0',
      ],
      { input: bytes, timeout: 5000 },
    ),
  )
  assert.ok(probe.streams.every((stream) => Number(stream.nb_read_packets) > 0))
  assert.deepEqual(
    probe.streams.map((s) => [
      s.tags.language,
      s.disposition.default,
      s.disposition.visual_impaired,
    ]),
    [
      ['eng', 1, 0],
      ['eng', 0, 1],
    ],
  )
})

test('Night Signal HLS advertises the peak bitrate and 30 two-second segments', async () => {
  const master = await (await get('/master.m3u8')).text()
  const vod = await (await get('/vod.m3u8')).text()
  const durations = Array.from(vod.matchAll(/^#EXTINF:([\d.]+),/gm), (match) => Number(match[1]))
  assert.deepEqual(durations, Array(30).fill(2))
  const segments = vod.split('\n').filter((name) => name.endsWith('.ts'))
  assert.deepEqual(
    segments,
    durations.map((_, i) => `vod${i}.ts`),
  )
  const rates = []
  for (const [i, name] of segments.entries()) {
    const res = await get('/' + name, { method: 'HEAD' })
    assert.equal(res.status, 200)
    const bytes = Number(res.headers.get('Content-Length'))
    assert.ok(bytes > 0)
    rates.push((bytes * 8) / durations[i])
  }
  assert.ok(master.includes(`BANDWIDTH=${Math.max(...rates)},RESOLUTION=1920x1080`))
})
test('an HLS event can end without closing other clients’ live playlists', async () => {
  const path = '/event.m3u8?run=one'
  assert.equal((await get('/event.m3u8')).status, 400)
  const initial = await (await get(path)).text()
  assert.match(initial, /#EXT-X-PLAYLIST-TYPE:EVENT/)
  assert.doesNotMatch(initial, /ENDLIST/)
  assert.equal((await get(path + '&finish=1')).status, 204)
  assert.equal(await (await get(path)).text(), initial + '#EXTINF:2,\nvod5.ts\n#EXT-X-ENDLIST\n')
  assert.equal(await (await get('/event.m3u8?run=two')).text(), initial)
})
test('Night Signal subtitle demos stay outside the scored catalogue', async () => {
  const { demos } = await (await get('/api/cases')).json()
  for (const [id, path] of [
    ['subtitles-hls', '/media/subtitles.m3u8'],
    ['subtitles-dash', '/media/subtitles.mpd'],
  ]) {
    assert.equal(demos.find((item) => item.id === id)?.path, path)
    assert.ok(!cases.some((item) => item.id === id || item.path === path))
  }
})

async function subtitle(path, type) {
  const res = await get('/media/subtitles' + path)
  assert.equal(res.status, 200, path)
  assert.equal(res.headers.get('Content-Type'), type)
  const data = await res.text()
  assert.equal(+res.headers.get('Content-Length'), Buffer.byteLength(data))
  return data
}

test('HLS subtitles use the first video PTS, repeat whole cues and preserve silence', async () => {
  const hls = 'application/vnd.apple.mpegurl'
  const master = await subtitle('.m3u8', hls)
  assert.doesNotMatch(await (await get('/master.m3u8')).text(), /SUBTITLES/)
  assert.match(master, /#EXT-X-STREAM-INF:.+SUBTITLES="story"\n\/vod\.m3u8/)
  for (const lang of ['en', 'ar']) {
    assert.ok(
      master.includes('LANGUAGE="' + lang + '",AUTOSELECT=YES,URI="subtitles/' + lang + '.m3u8"'),
    )
    const playlist = await subtitle('/' + lang + '.m3u8', hls)
    assert.deepEqual(
      playlist.match(/#EXTINF:2,\n.*\.vtt/g),
      Array.from({ length: 30 }, (_, i) => '#EXTINF:2,\n' + lang + '-' + i + '.vtt'),
    )
    assert.ok(playlist.trimEnd().endsWith('#EXT-X-ENDLIST'))
  }
  const input = Buffer.from(await (await get('/vod0.ts')).arrayBuffer())
  const { packets } = JSON.parse(
    execFileSync(
      'ffprobe',
      [
        '-v',
        'error',
        '-select_streams',
        'v:0',
        '-show_entries',
        'packet=pts',
        '-read_intervals',
        '%+#1',
        '-of',
        'json',
        'pipe:0',
      ],
      { input, timeout: 5000 },
    ),
  )
  const header = 'WEBVTT\nX-TIMESTAMP-MAP=LOCAL:00:00:00.000,MPEGTS:' + packets[0].pts
  assert.equal((await subtitle('/en-15.vtt', 'text/vtt')).trimEnd(), header)
  const cue = await subtitle('/en-17.vtt', 'text/vtt')
  assert.equal(
    cue,
    header + '\n\n00:00:32.475 --> 00:00:37.425\nSomeone out there knew the third.\n',
  )
  assert.equal(await subtitle('/en-18.vtt', 'text/vtt'), cue)
  assert.ok((await subtitle('/ar-18.vtt', 'text/vtt')).includes('كان هناك من يعرف النغمة الثالثة.'))
})

test('DASH subtitles reuse VOD media and synchronize English WebVTT with Arabic TTML', async () => {
  const mpd = await subtitle('.mpd', 'application/dash+xml')
  const original = await (await get('/media/vod.mpd')).text()
  assert.doesNotMatch(original, /contentType="text"/)
  assert.equal(
    mpd.replace(/<AdaptationSet id="2" contentType="text"[\s\S]+(?=<\/Period>)/, ''),
    original,
  )
  for (const [lang, type, asset] of [
    ['en', 'text/vtt', 'en.vtt'],
    ['ar', 'application/ttml+xml', 'ar.ttml'],
  ]) {
    assert.ok(mpd.includes('contentType="text" mimeType="' + type + '" lang="' + lang + '"'))
    assert.ok(mpd.includes('<BaseURL>subtitles/' + asset + '</BaseURL>'))
  }
  assert.equal(
    await subtitle('/en.vtt', 'text/vtt'),
    'WEBVTT\n\n00:00:00.975 --> 00:00:07.125\nMum whistled three notes\nto call me home.\n',
  )
  const ttml = await subtitle('/ar.ttml', 'application/ttml+xml')
  assert.ok(
    ttml.includes(
      '<p begin="00:00:00.975" end="00:00:07.125">كانت أمي تصفّر بثلاث نغمات<br/>لتدعوني إلى البيت.</p>',
    ),
  )
})
test('the player can probe Night Signal without downloading it in full', async () => {
  const res = await get('/night-signal.mp4', { headers: { Range: 'bytes=0-7' } })
  assert.equal(res.status, 206)
  assert.equal(res.headers.get('Content-Type'), 'video/mp4')
  assert.equal(Buffer.from(await res.arrayBuffer()).toString('ascii', 4), 'ftyp')
})
test('range requests match exact bytes including open and suffix ranges', async () => {
  const bytes = Buffer.from(await (await get(file)).arrayBuffer())
  for (const [range, start, end] of [
    ['0-1', 0, 2],
    ['22-', 22, bytes.length],
    ['-8', bytes.length - 8, bytes.length],
    ['50-99999999', 50, bytes.length],
  ]) {
    const res = await get(file, { headers: { Range: 'bytes=' + range } })
    assert.equal(res.status, 206)
    assert.equal(res.headers.get('Content-Range'), `bytes ${start}-${end - 1}/${bytes.length}`)
    assert.deepEqual(Buffer.from(await res.arrayBuffer()), bytes.subarray(start, end))
  }
  for (const value of ['0-2,4-6', '-0', '-', '8-6', '999999999-']) {
    const res = await get(file, { headers: { Range: 'bytes=' + value } })
    assert.equal(res.status, 416)
    assert.equal(res.headers.get('Content-Range'), 'bytes */' + bytes.length)
  }
})
test('only allowlisted local assets, origins and methods', async () => {
  for (const path of [
    '/package.json',
    '/media/%2e%2e%2fpackage.json',
    '/.git/config',
    '/media/index.json',
    '/assets/unknown.js',
  ])
    assert.equal((await get(path)).status, 404)
  assert.equal((await get(file, { method: 'POST' })).status, 405)
  assert.equal((await get(file, { headers: { origin: 'https://example.com' } })).status, 403)
  assert.equal((await get(file, { headers: { origin: 'http://127.0.0.1:5173' } })).status, 200)
  assert.equal((await get(file, { headers: { origin: 'http://127.0.0.1:5174' } })).status, 403)
  const origin = 'http://127.0.0.1:5182'
  assert.equal(
    (await get(file, { method: 'HEAD', headers: { origin } })).headers.get(
      'Access-Control-Allow-Origin',
    ),
    origin,
  )
})

test('media-only mode isolates web assets and serves independent DASH faults', async (t) => {
  const lab = await serve(0, {
    mediaOnly: true,
    extraFiles: [['/bench/test.mjs', 'lab/web/probe.mjs']],
  })
  t.after(() => {
    lab.server.close()
    lab.server.closeAllConnections()
  })
  const media = (path) => fetch(lab.base + path)
  const script = await media('/bench/test.mjs')
  assert.equal(script.status, 200)
  assert.equal(script.headers.get('content-type'), 'text/javascript')
  assert.equal((await get('/bench/test.mjs')).status, 404)
  assert.equal((await media('/bench/probe.mjs')).status, 404)
  for (const path of [
    '/player',
    '/runner',
    '/probe.mjs',
    '/frame.js',
    '/browser-runner.js',
    '/night-signal.mp4',
  ])
    assert.equal((await media(path)).status, 404, path)
  assert.deepEqual((await (await media('/api/cases')).json()).cases, cases)
  const ladder = await (await media('/media/ladder.mpd')).text()
  for (const value of ['width="256"', 'width="480"', 'lang="eng"', 'lang="fra"'])
    assert.ok(ladder.includes(value))
  assert.equal((await media('/media/expired.m4s')).status, 401)
  assert.equal((await media('/media/fail-abr-1-2.m4s')).status, 503)
  const lower = await media('/media/fail-abr-0-2.m4s')
  assert.equal(lower.status, 200)
  assert.ok((await lower.arrayBuffer()).byteLength > 0)
})

test('range recovery fixtures distinguish an interrupted transfer from a changed file', async () => {
  const reference = Buffer.from(await (await get(file)).arrayBuffer())
  for (const variant of ['resume', 'mutated']) {
    const part = (start) =>
      get('/network/' + variant + '.mp4', { headers: { Range: 'bytes=' + start + '-' } })
    const first = await part(0)
    const rest = await part(4096)
    assert.equal(first.headers.get('etag') === rest.headers.get('etag'), variant === 'resume')
    assert.deepEqual(Buffer.from(await first.arrayBuffer()), reference.subarray(0, 4096))
    assert.deepEqual(Buffer.from(await rest.arrayBuffer()), reference.subarray(4096))
  }
})

test('disconnecting a stalled live reader stops its muxer', { timeout: 5000 }, async (t) => {
  const sink = new PassThrough({ highWaterMark: 1 })
  sink.writeHead = () => {}
  const mux = broadcast('samples/night-signal.mp4', { audioTracks: 5 })(null, sink)
  t.after(() => mux.kill('SIGKILL'))
  const stopped = once(mux, 'close')
  await once(sink, 'readable')
  assert.equal(sink.writableNeedDrain, true)
  sink.destroy()
  await stopped
  assert.equal(mux.stdout.destroyed, true)
})
