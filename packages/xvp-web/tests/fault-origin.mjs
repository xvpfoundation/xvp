import { execFileSync } from 'node:child_process'
import { createCipheriv } from 'node:crypto'
import { once } from 'node:events'
import { mkdtempSync, readdirSync, readFileSync, rmSync, statSync } from 'node:fs'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { join, relative } from 'node:path'

export const SECONDS = 40
export const EPOCH = Date.UTC(2026, 0, 1, 12)
const LEVELS = [
  { size: '426x240', rate: 250, codec: 'avc1.4d4015' },
  { size: '854x480', rate: 900, codec: 'avc1.4d401f' },
  { size: '1280x720', rate: 2500, codec: 'avc1.4d401f' },
]
const AUDIO = LEVELS.length
const KEY = Buffer.from('0123456789abcdef')
const IV = Buffer.alloc(16, 7)

// Every picture carries its number in the lowest part: a white and a black column
// to compare with, and then one for each bit. `picture-number.mjs` reads it.
export const COLUMNS = 16
const BITS = 10
const column = (x, enable = '') =>
  `drawbox=x=${(x * 1280) / COLUMNS}:y=660:w=${1280 / COLUMNS}:h=60:t=fill:color=white${enable}`
const numbered = [
  'drawbox=x=0:y=660:w=1280:h=60:t=fill:color=black',
  column(0),
  ...Array.from({ length: BITS }, (_, bit) =>
    column(bit + 2, `:enable='mod(floor(n/${2 ** bit}),2)'`),
  ),
].join(',')

// A segment that arrives as if nothing were wrong, but that no decoder accepts.
export function noise(body) {
  const from = body.indexOf('mdat') + 4
  for (let at = from; at < body.length; at++) body[at] = (at * 7919 + (at >> 3)) & 0xff
  return body
}

// Three qualities and one sound track, as HLS, DASH and Smooth Streaming. The
// hue turns with time, so a picture shows when it belongs.
function encode() {
  const dir = mkdtempSync(join(tmpdir(), 'xvp-faults-'))
  const run = (...args) => execFileSync('ffmpeg', ['-v', 'error', '-nostdin', '-y', ...args])
  try {
    const source = `testsrc2=size=1280x720:rate=25:duration=${SECONDS},hue=h=9*t,${numbered}`
    run(
      '-f',
      'lavfi',
      '-i',
      source,
      '-f',
      'lavfi',
      '-i',
      `sine=frequency=440:duration=${SECONDS}:sample_rate=48000`,
      ...LEVELS.flatMap(({ size, rate }, i) => [
        '-map',
        '0:v',
        '-s:v:' + i,
        size,
        '-b:v:' + i,
        rate + 'k',
        '-maxrate:v:' + i,
        rate + 'k',
        '-bufsize:v:' + i,
        rate + 'k',
      ]),
      '-map',
      '1:a',
      '-c:v',
      'libx264',
      '-profile:v',
      'main',
      '-preset',
      'ultrafast',
      '-pix_fmt',
      'yuv420p',
      '-g',
      '50',
      '-sc_threshold',
      '0',
      '-c:a',
      'aac',
      '-b:a',
      '96k',
      join(dir, 'all.mp4'),
    )
    const copy = ['-i', join(dir, 'all.mp4'), '-map', '0', '-c', 'copy']
    run(
      ...copy,
      '-f',
      'hls',
      '-hls_time',
      '2',
      '-hls_playlist_type',
      'vod',
      '-hls_segment_type',
      'fmp4',
      '-hls_fmp4_init_filename',
      'init_%v.mp4',
      '-hls_segment_filename',
      join(dir, 's_%v_%03d.m4s'),
      '-var_stream_map',
      [...LEVELS.map((_, i) => 'v:' + i), 'a:0'].join(' '),
      join(dir, 'v_%v.m3u8'),
    )
    run(
      ...copy,
      '-f',
      'dash',
      '-seg_duration',
      '2',
      '-adaptation_sets',
      'id=0,streams=v id=1,streams=a',
      join(dir, 'clip.mpd'),
    )
    // Long transport stream segments with sound inside.
    run(
      '-i',
      join(dir, 'all.mp4'),
      ...LEVELS.flatMap((_, i) => ['-map', '0:v:' + i, '-map', '0:a']),
      '-c',
      'copy',
      '-f',
      'hls',
      '-hls_time',
      '6',
      '-hls_playlist_type',
      'vod',
      '-hls_segment_filename',
      join(dir, 't_%v_%03d.ts'),
      '-var_stream_map',
      LEVELS.map((_, i) => `v:${i},a:${i}`).join(' '),
      join(dir, 'ts_%v.m3u8'),
    )
    // One file per track with an index of its fragments.
    for (const [name, map] of [
      ['whole_v.mp4', '0:v:0'],
      ['whole_a.mp4', '0:a:0'],
    ])
      run(
        '-i',
        join(dir, 'all.mp4'),
        '-map',
        map,
        '-c',
        'copy',
        '-movflags',
        '+dash+frag_keyframe+global_sidx',
        '-frag_duration',
        '2000000',
        join(dir, name),
      )
    run(...copy, '-f', 'smoothstreaming', '-min_frag_duration', '2000000', join(dir, 'clip.ism'))
    const files = new Map()
    const add = (folder) => {
      for (const name of readdirSync(folder)) {
        const path = join(folder, name)
        if (statSync(path).isDirectory()) add(path)
        else if (name !== 'all.mp4') files.set(relative(dir, path), readFileSync(path))
      }
    }
    add(dir)
    // FFmpeg names fragments after their start but leaves the first start out
    // of the manifest, which then points at files that do not exist.
    const starts = (type) =>
      [...files.keys()]
        .map((name) => new RegExp(`/Fragments\\(${type}=(\\d+)\\)$`).exec(name)?.[1])
        .filter(Boolean)
        .map(Number)
    let index = files.get('clip.ism/Manifest').toString()
    for (const type of ['video', 'audio'])
      index = index.replace(
        new RegExp(`(Type="${type}"[^]*?<c n="0")`),
        `$1 t="${Math.min(...starts(type))}"`,
      )
    files.set('clip.ism/Manifest', Buffer.from(index))
    // Pictures to compare stream thumbnails with.
    const still = (seconds) =>
      'data:image/png;base64,' +
      execFileSync('ffmpeg', [
        '-v',
        'error',
        '-nostdin',
        '-ss',
        String(seconds),
        '-i',
        join(dir, 'all.mp4'),
        '-map',
        '0:v:0',
        '-frames:v',
        '1',
        '-c:v',
        'png',
        '-f',
        'image2pipe',
        '-',
      ]).toString('base64')
    return { files, stills: [3, 17, 33].map((t) => [t, still(t)]) }
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
}

// `prefix` addresses one copy of the renditions, on one path or server.
function renditions(prefix, id, extra = '') {
  return [
    `#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="${id}",NAME="Sound",DEFAULT=YES,URI="${prefix}v_${AUDIO}.m3u8"`,
    ...LEVELS.flatMap(({ size, rate, codec }, i) => [
      `#EXT-X-STREAM-INF:BANDWIDTH=${(rate + 130) * 1000},RESOLUTION=${size},` +
        `CODECS="${codec},mp4a.40.2",AUDIO="${id}"${extra}`,
      `${prefix}v_${i}.m3u8`,
    ]),
  ]
}

// `first-last` of the index box in a whole file, and of what precedes it.
function indexed(data) {
  let at = 0
  while (data.toString('latin1', at + 4, at + 8) !== 'sidx') at += data.readUInt32BE(at)
  return { index: `${at}-${at + data.readUInt32BE(at) - 1}`, header: `0-${at - 1}` }
}

const dated = (seconds) => new Date(EPOCH + seconds * 1000).toISOString()

// An HTTP server for adaptive streams that can break in controlled ways. Every
// test gets a space of its own, so several can run at once:
//   /<space>/<server>/<file>
export async function faultOrigin() {
  const { files, stills } = encode()
  const spaces = new Map()
  const text = (name) => files.get(name).toString()
  const segments = (name) =>
    text(name)
      .split('\n')
      .filter((line) => line.endsWith('.m4s'))

  // A live channel over the recording. It keeps eight segments and sends only
  // what changed to a player that asks for that.
  function live(space, root, server, level, query) {
    const names = segments(`v_${level}.m3u8`)
    const now = (Date.now() - space.start) / 1000 + 18
    const end = Math.min(names.length, Math.floor(now / 2))
    const first = Math.max(0, end - 8)
    const skipped = query.get('_HLS_skip') === 'YES' ? Math.max(0, end - first - 3) : 0
    const lines = [
      '#EXTM3U',
      '#EXT-X-VERSION:9',
      '#EXT-X-TARGETDURATION:2',
      ...(server === 'live' ? ['#EXT-X-SERVER-CONTROL:CAN-SKIP-UNTIL=12'] : []),
      ...(server === 'promoted' ? [cue('ad', 16, `X-ASSET-URI="${root}ad.m3u8"`)] : []),
      '#EXT-X-MEDIA-SEQUENCE:' + first,
      skipped ? '#EXT-X-SKIP:SKIPPED-SEGMENTS=' + skipped : `#EXT-X-MAP:URI="init_${level}.mp4"`,
    ]
    for (let i = first + skipped; i < end; i++)
      lines.push('#EXT-X-PROGRAM-DATE-TIME:' + dated(i * 2), '#EXTINF:2,', names[i])
    return lines.join('\n') + '\n'
  }

  const cue = (id, seconds, rest) =>
    `#EXT-X-DATERANGE:CLASS="com.apple.hls.interstitial",ID="${id}",` +
    `START-DATE="${dated(seconds)}",${rest}`

  // The same channel as DASH. Its server sends the whole window every time.
  function liveDash(space, key) {
    const now = (Date.now() - space.start) / 1000 + 18
    const start = new Date(space.start - 18_000).toISOString()
    const steering = `<ContentSteering defaultServiceLocation="a">/${key}/steer</ContentSteering>`
    const base = (name) => `<BaseURL serviceLocation="${name}">/${key}/${name}/</BaseURL>`
    return text('clip.mpd')
      .replace(
        /type="static"\s+mediaPresentationDuration="[^"]*"/,
        `type="dynamic" availabilityStartTime="${start}" minimumUpdatePeriod="PT2S" ` +
          'timeShiftBufferDepth="PT16S" suggestedPresentationDelay="PT6S"',
      )
      .replace(
        /(<ProgramInformation>)/,
        space.routes ? base('a') + base('b') + steering + '$1' : '$1',
      )
      .replace(
        /timescale="(\d+)"([^>]*) startNumber="1">\s*<SegmentTimeline>([^]*?)<\/SegmentTimeline>/g,
        (_, scale, rest, list) => {
          const all = []
          for (const [, item] of list.matchAll(/<S ([^>]*)\/>/g)) {
            const value = (name) => Number(new RegExp(`${name}="(\\d+)"`).exec(item)?.[1] ?? NaN)
            for (let n = value('r') || 0; n >= 0; n--)
              all.push([all.length ? all.at(-1)[0] + all.at(-1)[1] : value('t') || 0, value('d')])
          }
          const end = all.filter(([t, d]) => (t + d) / scale <= now).length
          const first = Math.max(0, end - 8)
          const items = all.slice(first, end).map(([t, d]) => `<S t="${t}" d="${d}" />`)
          return (
            `timescale="${scale}"${rest} startNumber="${first + 1}">` +
            `<SegmentTimeline>${items.join('')}</SegmentTimeline>`
          )
        },
      )
  }

  // Files with an index, which the player has to find on a server that works.
  function onDemand(path) {
    const set = (id, type, codecs, file) => {
      const { index, header } = indexed(files.get(file))
      return (
        `<AdaptationSet contentType="${type}" mimeType="${type}/mp4" segmentAlignment="true">` +
        `<Representation id="${id}" codecs="${codecs}" bandwidth="250000">` +
        `<BaseURL>${file}</BaseURL><SegmentBase indexRange="${index}">` +
        `<Initialization range="${header}"/></SegmentBase></Representation></AdaptationSet>`
      )
    }
    return (
      '<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static" minBufferTime="PT2S" ' +
      `profiles="urn:mpeg:dash:profile:isoff-on-demand:2011" mediaPresentationDuration="PT${SECONDS}S">` +
      `<BaseURL serviceLocation="a">${path('a')}</BaseURL>` +
      `<BaseURL serviceLocation="b">${path('b')}</BaseURL><Period>` +
      set('v', 'video', LEVELS[0].codec, 'whole_v.mp4') +
      set('a', 'audio', 'mp4a.40.2', 'whole_a.mp4') +
      '</Period></MPD>'
    )
  }

  function breaks(root) {
    const names = segments('v_0.m3u8').slice(0, 6)
    return [
      '#EXTM3U',
      '#EXT-X-VERSION:7',
      '#EXT-X-TARGETDURATION:2',
      '#EXT-X-PLAYLIST-TYPE:VOD',
      '#EXT-X-MAP:URI="init_0.mp4"',
      cue('pre', 0, `CUE="PRE,ONCE",X-ASSET-URI="${root}ad.m3u8"`),
      cue('mid', 3, `X-RESUME-OFFSET=0,X-RESTRICT="SKIP,JUMP",X-ASSET-LIST="${root}ads.json"`),
      cue('broken', 6, `X-ASSET-URI="${root}missing.m3u8",X-RESUME-OFFSET=0`),
      cue('post', 12, `CUE="POST",X-ASSET-URI="${root}ad.m3u8"`),
      '#EXT-X-PROGRAM-DATE-TIME:' + dated(0),
      ...names.flatMap((name) => ['#EXTINF:2,', name]),
      '#EXT-X-ENDLIST',
    ].join('\n')
  }

  function manifest(space, key, server, file, query, host) {
    const address = (name) => (space.hosts ? `http://${name}.localhost:${port}` : '')
    const path = (name) => `${address(name)}/${key}/${name}/`
    const root = `http://${host}/${key}/${server}/`
    const master = (...lines) => ['#EXTM3U', '#EXT-X-VERSION:7', ...lines].join('\n')
    const level = /^v_(\d)\.m3u8$/.exec(file)?.[1]
    if (['live', 'plain', 'promoted'].includes(server) && level)
      return live(space, root, server, level, query)
    switch (file) {
      case 'master.m3u8':
        return master(...renditions('', 'g'))
      // Two languages, in another order each time.
      case 'spoken.m3u8': {
        const [sound, ...rest] = renditions('', 'g')
        const speak = (name) =>
          sound
            .replace('"Sound"', `"${name}",LANGUAGE="${name}"`)
            .replace('YES', name === 'en' ? 'YES' : 'NO')
        const times = space.log.filter((entry) => entry.file === file).length
        const names = times % 2 ? ['en', 'de'] : ['de', 'en']
        return master(...names.map(speak), ...rest)
      }
      case 'mirrored.m3u8':
        return master(...renditions(path('a'), 'a'), ...renditions(path('b'), 'b'))
      case 'dated.m3u8':
        return master(...renditions('dated_', 'g'))
      case 'long.m3u8':
        return master(
          ...LEVELS.flatMap(({ size, rate, codec }, i) => [
            `#EXT-X-STREAM-INF:BANDWIDTH=${(rate + 200) * 1000},RESOLUTION=${size},` +
              `CODECS="${codec},mp4a.40.2"`,
            `ts_${i}.m3u8`,
          ]),
        )
      case 'rounded.m3u8':
        return master(...renditions('rounded_', 'g'))
      case 'gap.m3u8':
        return master(...renditions('gap_', 'g'))
      case 'secret.m3u8': {
        const [header, ...entries] = text('v_0.m3u8').split('#EXTINF')
        const line = `#EXT-X-KEY:METHOD=AES-128,URI="key",IV=0x${IV.toString('hex')}\n`
        return [header.replace('#EXT-X-MAP', line + '#EXT-X-MAP'), ...entries]
          .join('#EXTINF')
          .replace(/(init_0\.mp4|s_0_\d+\.m4s)/g, 'secret_$1')
      }
      case 'live.mpd':
        return liveDash(space, key)
      case 'whole.mpd':
        return onDemand(path)
      case 'steered.m3u8':
        return master(
          `#EXT-X-CONTENT-STEERING:SERVER-URI="/${key}/steer",PATHWAY-ID="A"`,
          ...renditions(path('a'), 'a', ',PATHWAY-ID="A"'),
          ...renditions(path('b'), 'b', ',PATHWAY-ID="B"'),
        )
      case 'directives.m3u8':
        return master(
          '#EXT-X-DEFINE:QUERYPARAM="copy"',
          '#EXT-X-START:TIME-OFFSET=20',
          ...renditions('/' + key + '/{$copy}/dated_', 'g'),
        )
      case 'breaks.m3u8':
        return breaks(root)
      case 'last.m3u8':
        return breaks(root).replace(/#EXT-X-DATERANGE:.*ID="(pre|mid|broken)".*\n/g, '')
      case 'ads.json':
        return JSON.stringify({ ASSETS: [1, 2].map(() => ({ URI: 'ad.m3u8', DURATION: 2 })) })
      case 'ad.m3u8': {
        const lines = text('v_0.m3u8').split('\n')
        const first = lines.findIndex((line) => line.endsWith('.m4s'))
        return [...lines.slice(0, first + 1), '#EXT-X-ENDLIST'].join('\n')
      }
      case 'mirrored.mpd':
        return text('clip.mpd').replace(
          /(<ProgramInformation>)/,
          `<BaseURL serviceLocation="a">${path('a')}</BaseURL>` +
            `<BaseURL serviceLocation="b">${path('b')}</BaseURL>$1`,
        )
    }
    // The sound states each segment a little shorter than it is.
    const rounded = /^rounded_(v_\d\.m3u8)$/.exec(file)?.[1]
    if (rounded === `v_${AUDIO}.m3u8`)
      return text(rounded).replace(/#EXTINF:(.*),/g, (_, n) => `#EXTINF:${(n * 0.98).toFixed(3)},`)
    if (rounded) return text(rounded)
    // Two seconds of the recording are lost.
    const gap = /^gap_(v_\d\.m3u8)$/.exec(file)?.[1]
    if (gap) return text(gap).replace(/#EXTINF:.*\n.*_006\.m4s\n/, '')
    const plain = /^dated_(v_\d\.m3u8)$/.exec(file)?.[1]
    if (plain) {
      const range = (id, seconds, rest) =>
        `#EXT-X-DATERANGE:ID="${id}",START-DATE="${dated(seconds)}",${rest}`
      return text(plain).replace(
        '#EXTINF',
        [
          range('chapter', 24, 'DURATION=6,X-TITLE="Second half"'),
          range('later', 30, 'DURATION=2'),
          '#EXT-X-PROGRAM-DATE-TIME:' + dated(0),
          '#EXTINF',
        ].join('\n'),
      )
    }
  }

  async function answer(req, res) {
    const url = new URL(req.url, 'http://' + req.headers.host)
    const [, key, server, ...rest] = decodeURIComponent(url.pathname).split('/')
    const file = rest.join('/')
    const space = spaces.get(key)
    res.setHeader('Access-Control-Allow-Origin', '*')
    res.setHeader('Access-Control-Allow-Headers', '*')
    res.setHeader('Cache-Control', 'no-store')
    if (req.method === 'OPTIONS') return res.writeHead(204).end()
    if (!space) return res.writeHead(404).end()
    const at = Date.now() - space.start
    const entry = { at, server, file, query: url.search, headers: req.headers, host: url.hostname }
    space.log.push(entry)
    if (server === 'steer') return res.end(JSON.stringify(space.steer))
    // One link for everything that a session loads.
    if (space.link) await space.link.delay()
    // What goes wrong with this one request.
    const trouble = space.weather?.(server, file) ?? {}
    const { status, wait, rate: slow, cut, silent, damage, name } = trouble
    entry.trouble = name
    if (wait) await new Promise((resolve) => setTimeout(resolve, wait))
    if (status) return res.writeHead(status).end()
    if (silent) return
    if (space.fail.has(server)) return res.writeHead(503).end()
    if (space.gone?.(file)) return res.writeHead(404).end()
    // Accept the connection and never answer.
    if (space.silent.has(server)) return
    const made = manifest(space, key, server, file, url.searchParams, req.headers.host)
    let body = made === undefined ? files.get(file.replace('secret_', '')) : Buffer.from(made)
    if (file === 'key') body = KEY
    if (file.startsWith('secret_')) {
      const cipher = createCipheriv('aes-128-cbc', KEY, IV)
      body = Buffer.concat([cipher.update(body), cipher.final()])
    }
    if (!body) return res.writeHead(404).end()
    if (damage) body = damage(Buffer.from(body))
    const range = /^bytes=(\d+)-(\d*)$/.exec(req.headers.range ?? '')
    if (range) {
      const from = Number(range[1])
      const to = Math.min(range[2] ? Number(range[2]) : Infinity, body.length - 1)
      res.setHeader('Content-Range', `bytes ${from}-${to}/${body.length}`)
      body = body.subarray(from, to + 1)
    }
    res.writeHead(range ? 206 : 200, { 'Content-Length': body.length })
    if (space.link) return space.link.send(res, body, cut)
    for (let sent = 0; sent < body.length && !res.destroyed;) {
      const rate = slow ?? space.bytesPerSecond
      if (cut !== undefined && sent >= cut * body.length) return res.destroy()
      const next = rate ? sent + Math.ceil(rate / 20) : body.length
      res.write(body.subarray(sent, next))
      sent = next
      if (rate) await new Promise((resolve) => setTimeout(resolve, 50))
    }
    res.end()
  }

  const server = createServer((req, res) => {
    answer(req, res).catch(() => res.destroy())
  })
  server.listen(0, '127.0.0.1')
  await once(server, 'listening')
  const { port } = server.address()
  return {
    port,
    stills,
    space(key) {
      const space = {
        url: `http://127.0.0.1:${port}/${key}/`,
        start: Date.now(),
        log: [],
        fail: new Set(),
        silent: new Set(),
        gone: undefined,
        weather: undefined,
        bytesPerSecond: 0,
        link: undefined,
        routes: false,
        // Give the servers a and b a host of their own in a manifest that names both.
        hosts: false,
        steer: { VERSION: 1, TTL: 1, 'PATHWAY-PRIORITY': ['A', 'B'] },
      }
      spaces.set(key, space)
      return space
    },
    close() {
      server.close()
      server.closeAllConnections()
    },
  }
}
