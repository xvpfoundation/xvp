import { execFileSync, spawn } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { createServer } from 'node:http'
import { Transform } from 'node:stream'
import { pathToFileURL } from 'node:url'

const sample = 'samples/night-signal.mp4'

// Convert the largest two-second segment, including TS overhead, to bits per second.
const peakRate = (segments) => Math.max(...segments.map((data) => data.length)) * 4

// Remux the picture and the main stereo mix at the film's two-second keyframes.
export function streamRoutes(routes) {
  const dir = mkdtempSync(join(tmpdir(), 'xvp-streams-'))
  const segments = []
  try {
    execFileSync('ffmpeg', [
      '-v',
      'error',
      '-i',
      sample,
      '-map',
      '0:v:0',
      '-map',
      '0:a:0',
      '-map_chapters',
      '-1',
      '-c',
      'copy',
      '-f',
      'hls',
      '-hls_time',
      '2',
      '-hls_list_size',
      '0',
      join(dir, 'vod.m3u8'),
    ])
    const playlist = readFileSync(join(dir, 'vod.m3u8'), 'utf8')
    for (const name of playlist.split('\n').filter((line) => line.endsWith('.ts'))) {
      const data = readFileSync(join(dir, name))
      segments.push(data)
      routes.set('/' + name, (_, res) =>
        res
          .writeHead(200, { 'Content-Type': 'video/mp2t', 'Content-Length': data.length })
          .end(data),
      )
    }
    function manifest(res, body) {
      res.writeHead(200, { 'Content-Type': 'application/vnd.apple.mpegurl' }).end(body)
    }
    routes.set('/vod.m3u8', (_, res) => manifest(res, playlist))
    // Let the client finish its own live event only after it has verified
    // readiness. Each run has its own token so retries start with a live list.
    const finished = new Set()
    routes.set('/event.m3u8', (req, res) => {
      const query = new URL(req.url, 'http://127.0.0.1').searchParams
      const id = query.get('run')
      if (!id || !/^[a-z0-9-]{1,64}$/i.test(id)) return res.writeHead(400).end()
      if (query.get('finish') === '1') {
        finished.add(id)
        if (finished.size > 32) finished.delete(finished.values().next().value)
        return res.writeHead(204).end()
      }
      const done = finished.has(id)
      const lines = [
        '#EXTM3U',
        '#EXT-X-VERSION:3',
        '#EXT-X-PLAYLIST-TYPE:EVENT',
        '#EXT-X-TARGETDURATION:2',
        '#EXT-X-MEDIA-SEQUENCE:0',
      ]
      for (let i = 0; i < (done ? 6 : 5); i++) lines.push('#EXTINF:2,', 'vod' + i + '.ts')
      if (done) lines.push('#EXT-X-ENDLIST')
      manifest(res, lines.join('\n') + '\n')
    })
    const bandwidth = peakRate(segments)
    routes.set('/master.m3u8', (_, res) =>
      manifest(
        res,
        `#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=${bandwidth},RESOLUTION=1920x1080\nvod.m3u8\n`,
      ),
    )
    const start = Date.now()
    const live = (count) => (_, res) => {
      const sequence = Math.floor((Date.now() - start) / 2000)
      let body =
        '#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:' +
        sequence +
        '\n#EXT-X-DISCONTINUITY-SEQUENCE:' +
        Math.floor(sequence / segments.length) +
        '\n'
      for (let i = sequence; i < sequence + count; i++) {
        const index = i % segments.length
        if (i !== sequence && !index) body += '#EXT-X-DISCONTINUITY\n'
        body += '#EXTINF:2,\nvod' + index + '.ts\n'
      }
      manifest(res, body)
    }
    routes.set('/live.m3u8', live(6))
    // This one keeps enough of its past to go back.
    routes.set('/rewind.m3u8', live(20))
    routes.set('/channel.ts', broadcast(sample))
    // A viewer rarely joins a channel on a key picture. Cut the stream after
    // its first parameter sets, inside the first group of pictures.
    routes.set('/join.ts', broadcast(sample, { skip: 188 * 1400 }))
    return segments
  } finally {
    rmSync(dir, { recursive: true })
  }
}

// Read the timestamps of the remuxed film. MPEG-TS can start well after
// zero, and audio priming can place the first audio packet before the video.
function videoStart(segment) {
  const { streams } = JSON.parse(
    execFileSync(
      'ffprobe',
      [
        '-v',
        'error',
        '-threads',
        '1',
        '-select_streams',
        'v:0',
        '-show_entries',
        'stream=time_base,start_pts',
        '-of',
        'json',
        'pipe:0',
      ],
      { input: segment, timeout: 5000 },
    ),
  )
  const video = streams[0]
  if (
    video?.time_base !== '1/90000' ||
    !Number.isSafeInteger(video.start_pts) ||
    video.start_pts < 0 ||
    video.start_pts >= 2 ** 33
  )
    throw Error('Missing Night Signal video clock')
  return video.start_pts
}

// These routes are independent of the catalogue and its scored cases.
// Both demos use the existing streams, including their original clocks.
export function subtitleRoutes(routes, segments, mpd) {
  const hls = 'application/vnd.apple.mpegurl'
  const serve = (file, type, content) =>
    routes.set('/media/' + file, (_, res) => {
      const body = typeof content === 'function' ? content() : content
      res
        .writeHead(200, { 'Content-Type': type, 'Content-Length': Buffer.byteLength(body) })
        .end(body)
    })
  const languages = [
    ['en', 'English', 'english'],
    ['ar', 'العربية', 'arabic'],
  ]
  const bandwidth = peakRate(segments)
  const master = ['#EXTM3U', '#EXT-X-VERSION:3']
  const sets = []
  const seconds = (value) => value.split(':').reduce((n, field) => 60 * n + Number(field), 0)
  let pts
  for (const [lang, label, script] of languages) {
    const cues = readFileSync('samples/showcase/' + script + '.srt', 'utf8')
      .trim()
      .split(/\r?\n\r?\n/)
      .map((block) => {
        const [, timing, ...lines] = block.split(/\r?\n/)
        const [start, end] = timing.replaceAll(',', '.').split(' --> ')
        return { start, end, lines, vtt: [start + ' --> ' + end, ...lines].join('\n') }
      })
    master.push(
      `#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="story",NAME="${label}",LANGUAGE="${lang}",AUTOSELECT=YES,URI="subtitles/${lang}.m3u8"`,
    )
    const playlist = ['#EXTM3U', '#EXT-X-VERSION:3', '#EXT-X-TARGETDURATION:2']
    for (let i = 0; i < segments.length; i++) {
      const file = lang + '-' + i + '.vtt'
      playlist.push('#EXTINF:2,', file)
      // Repeat the full cue across each boundary it overlaps.
      const text = cues
        .filter(({ start, end }) => seconds(start) < 2 * (i + 1) && seconds(end) > 2 * i)
        .map((cue) => cue.vtt)
        .join('\n\n')
      serve('subtitles/' + file, 'text/vtt', () => {
        pts ??= videoStart(segments[0])
        return `WEBVTT\nX-TIMESTAMP-MAP=LOCAL:00:00:00.000,MPEGTS:${pts}\n\n${text}\n`
      })
    }
    serve('subtitles/' + lang + '.m3u8', hls, [...playlist, '#EXT-X-ENDLIST', ''].join('\n'))

    // The DASH clip contains the opening six seconds, within the first cue.
    const cue = cues[0]
    const ttml = lang === 'ar'
    const type = ttml ? 'application/ttml+xml' : 'text/vtt'
    const file = 'subtitles/' + lang + (ttml ? '.ttml' : '.vtt')
    const xml = cue.lines
      .map((s) => s.replaceAll('&', '&amp;').replaceAll('<', '&lt;'))
      .join('<br/>')
    serve(
      file,
      type,
      ttml
        ? `<tt xmlns="http://www.w3.org/ns/ttml" xml:lang="${lang}"><body><div><p begin="${cue.start}" end="${cue.end}">${xml}</p></div></body></tt>`
        : 'WEBVTT\n\n' + cue.vtt + '\n',
    )
    sets.push(`<AdaptationSet id="${sets.length + 2}" contentType="text" mimeType="${type}" lang="${lang}">
      <Label>${label}</Label><Representation id="story-${lang}" bandwidth="1000"><BaseURL>${file}</BaseURL></Representation>
    </AdaptationSet>`)
  }
  master.push(
    `#EXT-X-STREAM-INF:BANDWIDTH=${bandwidth},RESOLUTION=1920x1080,SUBTITLES="story"`,
    '/vod.m3u8',
    '',
  )
  serve('subtitles.m3u8', hls, master.join('\n'))
  serve('subtitles.mpd', 'application/dash+xml', () =>
    readFileSync(mpd, 'utf8').replace('</Period>', sets.join('\n') + '\n</Period>'),
  )
}

export function broadcast(file, { audioTracks = 1, skip = 0 } = {}) {
  return (_, res) => {
    const mux = spawn(
      'ffmpeg',
      [
        '-nostdin',
        '-v',
        'error',
        '-re',
        '-stream_loop',
        '-1',
        '-i',
        file,
        '-map',
        '0:v:0',
        ...Array.from({ length: audioTracks }, () => ['-map', '0:a:0']).flat(),
        '-c',
        'copy',
        '-f',
        'mpegts',
        '-',
      ],
      { stdio: ['ignore', 'pipe', 'inherit'] },
    )
    mux.once('error', () => res.destroy())
    res.once('close', () => {
      // A stalled reader can leave FFmpeg blocked in a write even after SIGTERM.
      // This private muxer only writes to the disconnected client's pipe.
      mux.kill('SIGKILL')
      mux.stdout.destroy()
    })
    res.writeHead(200, { 'Content-Type': 'video/mp2t' })
    let left = skip
    const head = new Transform({
      transform(chunk, _encoding, done) {
        const cut = Math.min(left, chunk.length)
        left -= cut
        done(null, chunk.subarray(cut))
      },
    })
    ;(skip ? mux.stdout.pipe(head) : mux.stdout).pipe(res)
    return mux
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const routes = new Map()
  streamRoutes(routes)
  createServer((req, res) => {
    res.setHeader('Access-Control-Allow-Origin', '*')
    res.setHeader('Cache-Control', 'no-store')
    const route = routes.get(req.url)
    if (route) route(req, res)
    else res.writeHead(404).end()
  }).listen(5184, '127.0.0.1', () =>
    console.log('XVP test streams on http://127.0.0.1:5184/live.m3u8, /vod.m3u8 and /channel.ts'),
  )
}
