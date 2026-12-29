import { execFileSync } from 'node:child_process'
import { readFileSync, readdirSync } from 'node:fs'
import { resolve } from 'node:path'
import { expect, loadSubtitles, seek as move, test as base, toggle } from './browser.mjs'
import { origin } from './origin.mjs'
import { serveCaptions } from './cea-media.mjs'

// Numbers are unsigned 32-bit ISO BMFF fields. Measure strings in UTF-8 bytes.
function bytes(...fields) {
  return Buffer.concat(
    fields.map((field) => {
      if (typeof field !== 'number') return Buffer.from(field)
      const word = Buffer.alloc(4)
      word.writeUInt32BE(field)
      return word
    }),
  )
}

function box(type, ...fields) {
  const body = bytes(...fields)
  return bytes(8 + body.length, type, body)
}

function textInit(codec) {
  const matrix = bytes(0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x40000000)
  const mvhd = box('mvhd', 0, 0, 0, 1000, 0, 0x10000, 0x01000000, 0, 0, matrix, Buffer.alloc(24), 2)
  const tkhd = box('tkhd', 3, 0, 0, 1, 0, 0, Buffer.alloc(16), matrix, 0, 0)
  const mdhd = box('mdhd', 0, 0, 0, 1000, 0, 0x55c40000)
  const vtt = codec === 'wvtt'
  const handler = box('hdlr', 0, 0, vtt ? 'text' : 'subt', Buffer.alloc(12), 'Subtitles\0')
  const entry = box(codec, 0, 1, vtt ? box('vttC', 'WEBVTT\n') : 'http://www.w3.org/ns/ttml\0\0\0')
  const table = box(
    'stbl',
    box('stsd', 0, 1, entry),
    box('stts', 0, 0),
    box('stsc', 0, 0),
    box('stsz', 0, 0, 0),
    box('stco', 0, 0),
  )
  const data = box('dinf', box('dref', 0, 1, box('url ', 1)))
  const media = box('mdia', mdhd, handler, box('minf', box('nmhd', 0), data, table))
  const mvex = box('mvex', box('trex', 0, 1, 1, 0, 0, 0))
  return bytes(
    box('ftyp', 'iso6', 0, 'iso6dash'),
    box('moov', mvhd, box('trak', tkhd, media), mvex),
  )
}

function textFragment(codec, number, line) {
  const start = (number - 1) * 2000
  // WVTT uses sample times. The STPP document carries absolute media times.
  const samples =
    codec === 'wvtt'
      ? [
          [500, box('vtte')],
          [1000, box('vttc', box('payl', line))],
          [500, box('vtte')],
        ]
      : [
          [
            2000,
            Buffer.from(
              number === 2
                ? `<tt xmlns="http://www.w3.org/ns/ttml" xml:lang="fr"
        xmlns:p="http://www.w3.org/ns/ttml#parameter" p:frameRate="24" p:tickRate="90000"
        xmlns:s="http://www.w3.org/ns/ttml#styling">
        <head><styling>
          <style xml:id="strong" style="line" s:fontWeight="bold"/>
          <style xml:id="line" s:textDecoration="underline"/>
        </styling><layout>
          <region xml:id="top" s:origin="10% 12%" s:extent="70% 20%" s:textAlign="right"/>
        </layout></head>
        <body region="top"><div><p begin="225000t" dur="24f" style="strong">${line}</p></div></body>
      </tt>`
                : `<tt xmlns="http://www.w3.org/ns/ttml" xml:lang="fr">
        <body><div><p begin="${start + 500}ms" dur="1s">${line}</p></div></body>
      </tt>`,
            ),
          ],
        ]
  const sizes = samples.flatMap(([duration, data]) => [duration, data.length])
  const moof = (offset) =>
    box(
      'moof',
      box('mfhd', 0, number),
      box(
        'traf',
        box('tfhd', 0x020000, 1),
        box('tfdt', 0, start),
        box('trun', 0x301, samples.length, offset, ...sizes),
      ),
    )
  // trun addresses the first sample after the mdat header relative to moof.
  return bytes(
    box('styp', 'msdh', 0, 'msdhmsix'),
    moof(moof(0).length + 8),
    box('mdat', ...samples.map(([, data]) => data)),
  )
}

const fragmented = [
  { codec: 'wvtt', lang: 'en', lines: ['Departure', 'On board', 'Arrival'] },
  { codec: 'stpp', lang: 'fr', lines: ['Départ', 'En route', 'Arrivée'] },
]

// Both manifests use the same zero-based H.264 and AAC fragments. Stop before
// the next keyframe so the muxer writes exactly three two-second video segments.
function serveMedia(routes, dir) {
  execFileSync(
    'ffmpeg',
    [
      '-v',
      'error',
      '-threads',
      '1',
      '-i',
      resolve('samples/night-signal.mp4'),
      '-t',
      '5.9',
      '-map',
      '0:v:0',
      '-map',
      '0:a:0',
      '-map_chapters',
      '-1',
      '-c',
      'copy',
      '-f',
      'dash',
      '-seg_duration',
      '2',
      '-hls_playlist',
      '1',
      'movie.mpd',
    ],
    { cwd: dir },
  )
  const serve = (path, type, body) =>
    routes.set(path, (_, res) => res.writeHead(200, { 'Content-Type': type }).end(body))
  const hls = 'application/vnd.apple.mpegurl'
  for (const name of readdirSync(dir)) {
    if (name.endsWith('.m4s'))
      serve(
        '/' + name,
        name.includes('stream1') ? 'audio/mp4' : 'video/mp4',
        readFileSync(resolve(dir, name)),
      )
    if (name.startsWith('media_') && name.endsWith('.m3u8'))
      serve('/' + name, hls, readFileSync(resolve(dir, name)))
  }
  const master = readFileSync(resolve(dir, 'master.m3u8'), 'utf8')
  function addMaster(path, codec, language, label) {
    serve(
      path,
      hls,
      master
        .replace('CODECS="', 'CODECS="' + codec + ',')
        .replace(
          '#EXT-X-STREAM-INF:',
          `#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="cc",NAME="${label}",LANGUAGE="${language}",DEFAULT=NO,AUTOSELECT=NO,URI="subtitles/${language}.m3u8"\n` +
            '#EXT-X-STREAM-INF:SUBTITLES="cc",',
        ),
    )
  }
  serve(
    '/languages.m3u8',
    hls,
    master
      .replace('CODECS="', 'CODECS="wvtt,stpp.ttml.im1t,')
      .replace(
        '#EXT-X-STREAM-INF:',
        '#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="subs",NAME="English",LANGUAGE="en",URI="subtitles/en.m3u8"\n' +
          '#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="subs",NAME="French",LANGUAGE="fr",URI="subtitles/fr.m3u8"\n' +
          '#EXT-X-STREAM-INF:SUBTITLES="subs",',
      ),
  )
  addMaster('/master.m3u8', 'wvtt', 'en', 'English')
  addMaster('/imsc.m3u8', 'stpp.ttml.im1t', 'fr', 'Français')
  serve(
    '/subtitles/fr.m3u8',
    hls,
    `#EXTM3U
#EXT-X-VERSION:7
#EXT-X-TARGETDURATION:2
#EXT-X-MAP:URI="stpp-init.mp4"
#EXTINF:2,
stpp-1.m4s
#EXTINF:2,
stpp-2.m4s
#EXTINF:2,
stpp-3.m4s
#EXT-X-ENDLIST`,
  )
  serve(
    '/subtitles/en.m3u8',
    hls,
    `#EXTM3U
#EXT-X-VERSION:6
#EXT-X-TARGETDURATION:2
#EXT-X-PLAYLIST-TYPE:VOD
#EXT-X-MEDIA-SEQUENCE:42
#EXTINF:2,
first.vtt
#EXTINF:2,
second.vtt
#EXTINF:2,
third.vtt
#EXT-X-ENDLIST
`,
  )
  for (const [file, clock, cue] of [
    ['first', 0, 'At the platform'],
    ['second', 225000, 'On the train'],
    ['third', 360000, 'Arriving now'],
  ]) {
    serve(
      '/subtitles/' + file + '.vtt',
      'text/vtt',
      `WEBVTT
X-TIMESTAMP-MAP=LOCAL:00:00:10.000,MPEGTS:${clock}

00:00:10.250 --> 00:00:11.250
${cue}
`,
    )
  }

  const mpd = readFileSync(resolve(dir, 'movie.mpd'), 'utf8')
  const textSets = fragmented.map(({ codec, lang, lines }, index) => {
    serve('/subtitles/' + codec + '-init.mp4', 'application/mp4', textInit(codec))
    lines.forEach((line, i) =>
      serve(
        `/subtitles/${codec}-${i + 1}.m4s`,
        'application/mp4',
        textFragment(codec, i + 1, line),
      ),
    )
    return `<AdaptationSet id="${index + 2}" contentType="text" lang="${lang}" mimeType="application/mp4" codecs="${codec}">
      <SegmentTemplate timescale="1000" duration="2000" startNumber="1"
        initialization="subtitles/$RepresentationID$-init.mp4" media="subtitles/$RepresentationID$-$Number$.m4s"/>
      <Representation id="${codec}" bandwidth="1024"/>
    </AdaptationSet>`
  })
  serve(
    '/fragmented.mpd',
    'application/dash+xml',
    mpd.replace('</Period>', () => textSets.join('\n') + '</Period>'),
  )
  serve(
    '/movie.mpd',
    'application/dash+xml',
    mpd.replace(
      '</Period>',
      `
    <AdaptationSet id="2" contentType="text" lang="en" mimeType="text/vtt">
      <Representation id="2" bandwidth="256"><BaseURL>subtitles/en.vtt</BaseURL></Representation>
    </AdaptationSet>
    <AdaptationSet id="3" contentType="text" lang="fr" mimeType="application/ttml+xml">
      <Representation id="3" bandwidth="512"><BaseURL>subtitles/fr.ttml</BaseURL></Representation>
    </AdaptationSet>
  </Period>`,
    ),
  )
  serve(
    '/subtitles/en.vtt',
    'text/vtt',
    `WEBVTT

00:00:00.500 --> 00:00:01.500
Waiting

00:00:03.250 --> 00:00:04.000
Doors open
`,
  )
  serve(
    '/subtitles/fr.ttml',
    'application/ttml+xml',
    `<tt xmlns="http://www.w3.org/ns/ttml" xml:lang="fr">
    <body><div>
      <p begin="500ms" dur="1s">En attente</p>
      <p begin="3s" dur="1s">Ouverture des portes</p>
    </div></body>
  </tt>`,
  )
}

const test = base.extend({
  media: async ({ page }, use, info) => {
    const host = await origin()
    try {
      serveMedia(host.routes, info.outputPath())
      await page.goto('/')
      await page.locator('#stats').click()
      await expect(page.locator('#state')).toHaveText('paused')
      await use(host)
    } finally {
      host.close()
    }
  },
})

async function open(
  page,
  media,
  protocol,
  path = protocol === 'hls' ? '/master.m3u8' : '/movie.mpd',
  count = protocol === 'hls' ? 1 : 2,
) {
  await page.locator('#url-open').click()
  await page.locator('#url').fill(media.url + path)
  await page.locator('#protocol').selectOption(protocol)
  await page.getByRole('button', { name: 'Load video' }).click()
  await expect(page.locator('#demuxer')).toHaveText(protocol.toUpperCase() + ' · Rust')
  await expect(page.locator('#state')).toHaveText('paused')
  const tracks = page.locator('#text-track')
  await expect(tracks).toBeVisible()
  await expect
    .poll(() => tracks.evaluate((select) => Array.from(select.options, (option) => option.value)))
    .toEqual(['', ...Array.from({ length: count }, (_, n) => String(n))])
  await expect(tracks.locator('option[value=""]')).toHaveText('Off')
  await expect(tracks).toHaveValue('')
  return tracks
}

async function seek(page, seconds) {
  await move(page, seconds)
  await expect
    .poll(() =>
      page.locator('video').evaluate((v) => (v.paused && !v.seeking ? v.currentTime : -1)),
    )
    .toBeCloseTo(seconds, 2)
  await expect(page.locator('#state')).toHaveText('paused')
}

async function checkRegion(page) {
  const captionBox = page.locator('[data-xvp-captions] span:visible')
  await expect
    .poll(() =>
      captionBox.evaluate((node) => {
        const plane = node.parentElement.parentElement.getBoundingClientRect()
        const rect = node.getBoundingClientRect()
        return [
          Math.round((100 * (rect.left - plane.left)) / plane.width),
          Math.round((100 * (rect.top - plane.top)) / plane.height),
          Math.round((100 * rect.width) / plane.width),
          node.style.textAlign,
        ]
      }),
    )
    .toEqual([10, 12, 70, 'right'])
}

async function cues(page, ...lines) {
  const visible = page.locator('[data-xvp-captions] span:visible')
  await expect
    .poll(async () => (await visible.allInnerTexts()).sort(), { intervals: [100] })
    .toEqual(lines.sort())
}

test('DVB teletext shows and clears a page across seeks', async ({ page }) => {
  await page.goto('/')
  const host = page.locator('xvp-player')
  await page.locator('#file').setInputFiles('testdata/Teletext.ts')
  await expect(page.locator('#name')).toHaveText('Teletext.ts')
  await expect
    .poll(() => host.evaluate(({ player }) => player?.subtitles.list.map((t) => t.codec) ?? []))
    .toContain('dvb_teletext')
  await move(page, 0.8)
  await host.evaluate(({ player: { subtitles } }) => subtitles.select(subtitles.list[0].index))
  await cues(page, 'Hi')
  await move(page, 2.2)
  await cues(page)
  await move(page, 1)
  await cues(page, 'Hi')
})

for (const codec of ['avc1', 'avc3']) {
  test('QuickTime c608 with ' + codec + ' applies pairs and timed erases', async ({ page }) => {
    // avc1 uses the file reader. avc3 goes through FFmpeg and returns A/53 triplets.
    const buffer = readFileSync('testdata/Line21.mp4')
    buffer.write(codec, buffer.indexOf('avc1', buffer.indexOf('stsd')))
    await page.goto('/')
    await page.locator('#file').setInputFiles({ name: 'closed.mp4', mimeType: 'video/mp4', buffer })
    await expect(page.locator('#name')).toHaveText('closed.mp4')
    await expect
      .poll(() =>
        page
          .locator('xvp-player')
          .evaluate(({ player }) => player?.subtitles.list.map((t) => t.codec) ?? []),
      )
      .toContain('eia_608')
    await move(page, 0.8)
    const host = page.locator('xvp-player')
    await host.evaluate(({ player: { subtitles } }) => {
      subtitles.select(subtitles.list.find((t) => t.codec === 'eia_608').index)
    })
    await cues(page, 'Hi')
    await move(page, 2.4)
    await cues(page)
    await move(page, 1)
    await cues(page, 'Hi')
  })
}

test('a long empty c608 sample holds the screen until the next command', async ({ page }) => {
  // Stretch the video tenfold. Keep the first two seconds of CC1, insert
  // a 24-second padding pair, then play the original erase at 26 seconds.
  const source = readFileSync('testdata/Line21.mp4')
  const erase = source.lastIndexOf('cdat') - 4
  const buffer = Buffer.concat([source, source.subarray(erase, erase + 10)])
  buffer.writeUInt32BE(100000, source.indexOf('mvhd') + 16)
  buffer.writeUInt32BE(1280, source.indexOf('mdhd') + 16)
  buffer.writeUInt32BE(30000000, source.lastIndexOf('mdhd') + 20)
  buffer.writeUInt32BE(24000000, source.lastIndexOf('stts') + 24)
  buffer.writeUInt32BE(4000000, source.lastIndexOf('stts') + 32)
  buffer.writeUInt32BE(10, source.lastIndexOf('stsz') + 24)
  buffer.writeUInt32BE(source.length, source.lastIndexOf('stco') + 20)
  buffer.writeUInt16BE(0x8080, erase + 8)
  const size = source.indexOf('mdat') - 4
  buffer.writeUInt32BE(buffer.length - size, size)
  await page.goto('/')
  await page.locator('#file').setInputFiles({ name: 'quiet.mp4', mimeType: 'video/mp4', buffer })
  await expect(page.locator('#name')).toHaveText('quiet.mp4')
  const host = page.locator('xvp-player')
  await expect
    .poll(() => host.evaluate(({ player }) => player?.subtitles.list.map((t) => t.codec) ?? []))
    .toContain('eia_608')
  await move(page, 27)
  await host.evaluate(({ player: { subtitles } }) =>
    subtitles.select(subtitles.list.find((t) => t.codec === 'eia_608').index),
  )
  await cues(page)
  await move(page, 21)
  await cues(page, 'Hi')
  await move(page, 27)
  await cues(page)
})

test('a cold seek recovers both screens across a long silent recording', async ({
  page,
  media,
}, info) => {
  const dir = info.outputPath()
  serveCaptions(media.routes, dir)
  const parts = [0, ...Array(18).fill(2), 1].map(
    (n) => 'file file:captions' + n + '.ts\nduration 2\n',
  )
  const name = 'quiet.mp4'
  execFileSync(
    'ffmpeg',
    [
      '-v',
      'error',
      '-f',
      'concat',
      '-safe',
      '0',
      '-protocol_whitelist',
      'file,pipe',
      '-i',
      'pipe:0',
      '-map',
      '0:v:0',
      '-c',
      'copy',
      '-movflags',
      'faststart',
      name,
    ],
    { cwd: dir, input: parts.join('') },
  )
  await page.locator('#file').setInputFiles(resolve(dir, name))
  await expect(page.locator('#name')).toHaveText(name)
  await move(page, 0.8)
  const host = page.locator('xvp-player')
  await expect.poll(() => host.evaluate(({ player }) => player.subtitles.list.length)).toBe(2)
  const enable = () =>
    host.evaluate(({ player: { subtitles } }) => {
      subtitles.selectService('CC1')
      subtitles.selectSecond(subtitles.list.find((track) => track.instreamId === 'SERVICE1').index)
    })
  await enable()
  await cues(page, 'Hello', 'Bonjour')
  await host.evaluate(
    ({ player }) =>
      new Promise((done) => {
        player.subtitles.select(null)
        const stop = player.on('seeked', () => {
          stop()
          done()
        })
        player.seek(25)
      }),
  )
  await cues(page)
  await enable()
  await cues(page, 'Hello', 'Bonjour')
  await move(page, 39.8)
  await cues(page, 'Roll')
  await move(page, 26)
  await cues(page, 'Hello', 'Bonjour')
  await move(page, 39.2)
  await cues(page)
  await move(page, 8)
  await cues(page, 'Hello', 'Bonjour')
  await move(page, 39.8)
  await cues(page, 'Roll')
})

for (const extension of ['mp4', 'ts']) {
  test(
    extension.toUpperCase() + ' recording discovers 608 and 708 services with no manifest',
    async ({ page, media }, info) => {
      const dir = info.outputPath()
      serveCaptions(media.routes, dir, 1, true)
      const transport = Buffer.concat(
        [0, 1, 2].map((n) => readFileSync(resolve(dir, 'captions' + n + '.ts'))),
      )
      const name = 'broadcast.' + extension
      if (extension === 'mp4') {
        execFileSync(
          'ffmpeg',
          [
            '-v',
            'error',
            '-i',
            'pipe:0',
            '-map',
            '0:v:0',
            '-map',
            '0:a:0',
            '-map',
            '0:a:0',
            '-map',
            '0:v:0',
            '-c',
            'copy',
            '-bsf:v:1',
            'filter_units=remove_types=6',
            '-movflags',
            'faststart',
            name,
          ],
          { cwd: dir, input: transport },
        )
      }
      await page
        .locator('#file')
        .setInputFiles(
          extension === 'mp4'
            ? resolve(dir, name)
            : { name, mimeType: 'video/mp2t', buffer: transport },
        )
      await expect(page.locator('#name')).toHaveText(name)
      await move(page, 0.8)
      const host = page.locator('xvp-player')
      const services = () =>
        host.evaluate(({ player }) => player.subtitles.list.map((track) => track.instreamId).sort())
      await expect.poll(services).toEqual(['CC1', 'CC4', 'SERVICE1', 'SERVICE63'])
      await host.evaluate(({ player: { subtitles } }) => {
        subtitles.selectService('CC1')
        subtitles.selectSecond(
          subtitles.list.find((track) => track.instreamId === 'SERVICE1').index,
        )
      })
      await cues(page, 'Hello', 'Bonjour')
      await page.locator('#play').press('c')
      await cues(page)
      await page.locator('#play').press('c')
      await cues(page, 'Hello', 'Bonjour')
      await move(page, 2.2)
      await cues(page, 'Hello', 'Bonjour')
      if (extension === 'mp4') {
        await host.evaluate(({ player: { tracks } }) =>
          tracks.select('audio', tracks.list.filter((t) => t.kind === 'audio')[1].index),
        )
        await cues(page, 'Hello', 'Bonjour')
        expect(await services()).toEqual(['CC1', 'CC4', 'SERVICE1', 'SERVICE63'])
      }
      if (extension === 'mp4')
        await page.evaluate(() => {
          const decode = VideoDecoder.prototype.decode
          VideoDecoder.prototype.decode = function (chunk) {
            if (chunk.type === 'key') {
              window.seekKey = chunk.timestamp
              VideoDecoder.prototype.decode = decode
            }
            decode.call(this, chunk)
          }
        })
      // A seek past the key frame at 4s needs the line that began before it.
      await move(page, 5)
      await cues(page, 'Roll')
      if (extension === 'mp4')
        expect(await page.evaluate(() => window.seekKey)).toBeGreaterThanOrEqual(4e6)
      await move(page, 3.2)
      await cues(page)
      await host.evaluate(({ player: { subtitles } }) => subtitles.setDelay(1))
      await cues(page, 'Hello', 'Bonjour')
      await host.evaluate(({ player: { subtitles } }) => subtitles.setDelay(0))
      await cues(page)
      await move(page, 0.8)
      await cues(page, 'Hello', 'Bonjour')
      await host.evaluate(({ player: { subtitles } }) => subtitles.selectService('CC4'))
      await cues(page, 'World', 'Bonjour')
      if (extension === 'mp4') {
        // Only the first video angle carries closed captions.
        const selection = await host.evaluate(async ({ player: { tracks, subtitles } }) => {
          const angles = tracks.list.filter((t) => t.kind === 'video')
          await tracks.select('video', angles[1].index)
          return [subtitles.selected, subtitles.second]
        })
        expect(selection).toEqual([null, null])
        expect(await services()).toEqual([])
        await cues(page)
        await host.evaluate(({ player: { tracks } }) => tracks.select('video', null))
        await expect.poll(services).toContain('CC1')
        expect(await loadSubtitles(page, 'WEBVTT\n\n00:00.000 --> 00:05.000\nLocal\n')).toBe('')
        await host.evaluate(({ player: { subtitles } }) =>
          subtitles.selectSecond(subtitles.list.find((t) => t.instreamId === 'CC1').index),
        )
        await cues(page, 'Local', 'Hello')
        await host.evaluate(({ player: { tracks } }) =>
          tracks.select('video', tracks.list.filter((t) => t.kind === 'video')[1].index),
        )
        await cues(page, 'Local')
        expect(await host.evaluate(({ player: { subtitles } }) => subtitles.second)).toBeNull()
        await loadSubtitles(page, null)
      } else {
        await page.evaluate(() => {
          VideoDecoder.prototype.decode = () => {
            throw new DOMException('Decoder lost', 'EncodingError')
          }
        })
        await move(page, 4.8)
        await expect(page.locator('#decoder')).toContainText('WASM', { timeout: 10000 })
        expect(await services()).toEqual([])
        expect(
          await host.evaluate(({ player: { subtitles } }) => [
            subtitles.selected,
            subtitles.second,
          ]),
        ).toEqual([null, null])
        await cues(page)
      }
      await host.evaluate(({ player: { subtitles } }) => subtitles.select(null))
      await cues(page)
    },
  )
}

for (const [container, master] of [
  ['TS', '/cc.m3u8'],
  ['fMP4', '/cc-mp4.m3u8'],
]) {
  test(
    'HLS ' + container + ' switches CEA-608 and CEA-708 while paused',
    async ({ page, media }, info) => {
      serveCaptions(media.routes, info.outputPath())
      const tracks = await open(page, media, 'hls', master, 2)
      await expect(tracks.locator('option[value="0"]')).toContainText('English')
      await expect(tracks.locator('option[value="1"]')).toContainText('French')
      await seek(page, 0.8)
      await tracks.selectOption('0')
      await cues(page, 'Hello')
      const host = page.locator('xvp-player')
      await host.evaluate(({ player: { subtitles } }) => subtitles.selectSecond(1))
      await cues(page, 'Hello', 'Bonjour')
      await seek(page, 2.2)
      await cues(page, 'Hello', 'Bonjour')
      await host.evaluate(({ player: { subtitles } }) => subtitles.selectSecond(null))
      await cues(page, 'Hello')
      await tracks.selectOption('1')
      await cues(page, 'Bonjour')
      await seek(page, 3.2)
      await cues(page)
      await tracks.selectOption('0')
      await seek(page, 3.8)
      await cues(page, 'Roll')
      await seek(page, 4.5)
      await cues(page)
      await seek(page, 0.3)
      await cues(page)
      await seek(page, 1)
      await cues(page, 'Hello')
      await tracks.selectOption('')
      await cues(page)
      await expect(page.locator('#track-error')).toBeEmpty()
      await expect(page.locator('#retries')).toHaveText('0')
    },
  )
}

test('HLS pairs a WebVTT rendition with a service carried in the same video', async ({
  page,
  media,
}, info) => {
  serveCaptions(media.routes, info.outputPath())
  const master = `#EXTM3U
#EXT-X-VERSION:7
#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="subs",NAME="English",LANGUAGE="en",URI="subtitles/en.m3u8"
#EXT-X-MEDIA:TYPE=CLOSED-CAPTIONS,GROUP-ID="cc",NAME="French",LANGUAGE="fr",INSTREAM-ID="SERVICE1"
#EXT-X-STREAM-INF:BANDWIDTH=500000,CODECS="avc1.64001e,mp4a.40.2,wvtt",CLOSED-CAPTIONS="cc",SUBTITLES="subs"
captions.m3u8
`
  media.routes.set('/paired.m3u8', (_, res) =>
    res.writeHead(200, { 'Content-Type': 'application/vnd.apple.mpegurl' }).end(master),
  )
  await open(page, media, 'hls', '/paired.m3u8', 2)
  await seek(page, 0.8)
  const host = page.locator('xvp-player')
  await host.evaluate(({ player: { subtitles } }) => {
    subtitles.select(subtitles.list.find((t) => !t.instreamId).index)
    subtitles.selectSecond(subtitles.list.find((t) => t.instreamId).index)
  })
  await cues(page, 'At the platform', 'Bonjour')
  await host.evaluate(({ player: { subtitles } }) => {
    subtitles.selectService('SERVICE1')
    subtitles.selectSecond(subtitles.list.find((t) => !t.instreamId).index)
  })
  await cues(page, 'At the platform', 'Bonjour')
  await seek(page, 2.9)
  await cues(page, 'On the train', 'Bonjour')
  await seek(page, 3.5)
  await cues(page, 'On the train')
})

for (const [protocol, path, words] of [
  ['hls', '/languages.m3u8', ['At the platform', 'On the train']],
  ['dash', '/fragmented.mpd', ['Departure', 'On board']],
]) {
  test(
    protocol + ' keeps two separate subtitle renditions through seeks and a delay',
    async ({ page, media }) => {
      const tracks = await open(page, media, protocol, path, 2)
      await seek(page, 0.8)
      await tracks.selectOption('0')
      const host = page.locator('xvp-player')
      await host.evaluate(({ player: { subtitles } }) => subtitles.selectSecond(1))
      await cues(page, words[0], 'Départ')
      await seek(page, 2.95)
      await cues(page, words[1], 'En route')
      await host.evaluate(({ player: { subtitles } }) => subtitles.setDelay(2.15))
      await cues(page, words[0], 'Départ')
      await host.evaluate(({ player: { subtitles } }) => subtitles.setDelay(0))
      await cues(page, words[1], 'En route')
      await page.locator('#play').press('c')
      await cues(page)
      await page.locator('#play').press('c')
      await cues(page, words[1], 'En route')
      await seek(page, 0.8)
      await cues(page, words[0], 'Départ')
      await host.evaluate(({ player: { subtitles } }) => subtitles.selectSecond(null))
      await cues(page, words[0])
      await tracks.selectOption('')
      await cues(page)
    },
  )
}

test('DASH exposes 608 and 708 services from the video adaptation', async ({
  page,
  media,
}, info) => {
  serveCaptions(media.routes, info.outputPath())
  const mpd = `<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static" mediaPresentationDuration="PT6S">
    <Period>
      <AdaptationSet contentType="video" mimeType="video/mp4">
        <Accessibility schemeIdUri="urn:scte:dash:cc:cea-608:2015" value="CC1=eng"/>
        <Accessibility schemeIdUri="urn:scte:dash:cc:cea-708:2015" value="1=lang:fra"/>
        <Representation id="cc" codecs="avc1.64001e,mp4a.40.2" bandwidth="500000">
          <SegmentList duration="2">
            <Initialization sourceURL="cc-init.mp4"/>
            <SegmentURL media="frag0.m4s"/>
            <SegmentURL media="frag1.m4s"/>
            <SegmentURL media="frag2.m4s"/>
          </SegmentList>
        </Representation>
      </AdaptationSet>
      <AdaptationSet id="2" contentType="text" lang="en" mimeType="text/vtt">
        <Representation id="2" bandwidth="256"><BaseURL>subtitles/en.vtt</BaseURL></Representation>
      </AdaptationSet>
      <AdaptationSet id="3" contentType="text" lang="fr" mimeType="application/ttml+xml">
        <Representation id="3" bandwidth="512"><BaseURL>subtitles/fr.ttml</BaseURL></Representation>
      </AdaptationSet>
    </Period>
  </MPD>`
  media.routes.set('/cc.mpd', (_, res) =>
    res.writeHead(200, { 'Content-Type': 'application/dash+xml' }).end(mpd),
  )
  let loads = 0
  page.on('request', (r) => {
    if (r.url().endsWith('/frag0.m4s')) loads++
  })
  await open(page, media, 'dash', '/cc.mpd', 4)
  await seek(page, 0.8)
  const host = page.locator('xvp-player')
  const [cc, digital, english, french] = await host.evaluate(({ player: { subtitles } }) => {
    const index = (id) => subtitles.list.find((t) => t.instreamId === id).index
    const text = subtitles.list.filter((t) => !t.instreamId)
    return [index('CC1'), index('SERVICE1'), ...text.map((t) => t.index)]
  })
  const second = (n) =>
    host.evaluate(({ player: { subtitles } }, index) => subtitles.selectSecond(index), n)
  await host.evaluate(({ player: { subtitles } }) => subtitles.selectService('CC1'))
  await cues(page, 'Hello')
  await second(digital)
  await cues(page, 'Hello', 'Bonjour')
  await second(english)
  await cues(page, 'Hello', 'Waiting')
  await host.evaluate(({ player: { subtitles } }, index) => subtitles.select(index), french)
  await cues(page, 'En attente', 'Waiting')
  expect(await host.evaluate(({ player: { subtitles } }) => subtitles.second)).toBe(english)
  await second(null)
  await cues(page, 'En attente')
  expect(await host.evaluate(({ player: { subtitles } }) => subtitles.second)).toBeNull()
  expect(
    await host.evaluate(({ player: { subtitles } }) =>
      subtitles.availableSecond.map((t) => t.index).sort(),
    ),
  ).toEqual([cc, digital, english].sort())
  await second(cc)
  await cues(page, 'En attente', 'Hello')
  await host.evaluate(({ player: { subtitles } }) => subtitles.selectService('SERVICE1'))
  await cues(page, 'Hello', 'Bonjour')
  expect(loads).toBe(1)
  await second(null)
  await cues(page, 'Bonjour')
  await seek(page, 3.2)
  await cues(page)
})

test('HLS CEA-608 restores display memory on unbuffered seeks in both directions', async ({
  page,
  media,
}, info) => {
  serveCaptions(media.routes, info.outputPath(), 20)
  const tracks = await open(page, media, 'hls', '/cc.m3u8', 2)
  async function unbufferedSeek(target) {
    const buffered = await page.locator('video').evaluate((video, time) => {
      const ranges = video.buffered
      for (let i = 0; i < ranges.length; ++i)
        if (ranges.start(i) <= time && time < ranges.end(i)) return true
      return false
    }, target)
    expect(buffered).toBe(false)
    await seek(page, target)
  }

  await seek(page, 0.8)
  await tracks.selectOption('0')
  await cues(page, 'Hello')
  await unbufferedSeek(64.5) // silent segment after the discontinuity clears Roll
  await cues(page)
  // Both targets are in segment two. Only the preceding segment carries
  // the pop-on text, so restoring the caption requires preroll on each seek.
  await unbufferedSeek(98.2)
  await cues(page, 'Hello')
  await seek(page, 99.8)
  await cues(page, 'Roll')
  await unbufferedSeek(2.2)
  await cues(page, 'Hello')
  await seek(page, 3.2)
  await cues(page)
  await expect(page.locator('#track-error')).toBeEmpty()
  await expect(page.locator('#retries')).toHaveText('0')
})

test('HLS maps each segmented WebVTT clock to the paused video', async ({ page, media }) => {
  const tracks = await open(page, media, 'hls')
  await expect(tracks.locator('option[value="0"]')).toContainText('English')
  await seek(page, 0.8)
  await tracks.selectOption('0')
  await cues(page, 'At the platform')
  // The second segment starts at 2 s but maps its local origin to 2.5 s.
  // Its cue is active from 2.75 to 3.75, even after a backward seek.
  await seek(page, 3.5)
  await cues(page, 'On the train')
  await seek(page, 2.45)
  await cues(page)
  await seek(page, 4.8)
  await cues(page, 'Arriving now')
  await seek(page, 0.8)
  await cues(page, 'At the platform')
  await tracks.selectOption('')
  await cues(page)
  await expect(page.locator('#track-error')).toBeEmpty()
  await expect(page.locator('#retries')).toHaveText('0')
})

test('a WebVTT map is reused through a silent HLS segment', async ({ page, media }) => {
  const serve = (path, data) => media.routes.set('/subtitles/' + path, (_, res) => res.end(data))
  serve(
    'en.m3u8',
    `#EXTM3U
#EXT-X-VERSION:6
#EXT-X-TARGETDURATION:2
#EXT-X-MAP:URI="header.vtt"
#EXTINF:2,
1.vtt
#EXTINF:2,
2.vtt
#EXTINF:2,
3.vtt
#EXT-X-ENDLIST`,
  )
  serve('header.vtt', 'WEBVTT\nX-TIMESTAMP-MAP=LOCAL:00:00:00.000,MPEGTS:0\n\n')
  serve('1.vtt', '00:00:00.250 --> 00:00:01.750\nStart\n')
  serve('2.vtt', '')
  serve('3.vtt', '00:00:04.250 --> 00:00:05.750\nFinish\n')
  const tracks = await open(page, media, 'hls')
  await seek(page, 0.8)
  await tracks.selectOption('0')
  await cues(page, 'Start')
  await seek(page, 2.8)
  await cues(page)
  await seek(page, 4.8)
  await cues(page, 'Finish')
  expect(media.requests.filter((r) => r.path === '/subtitles/header.vtt')).toHaveLength(1)
  await expect(page.locator('#track-error')).toBeEmpty()
})

test('DASH switches between WebVTT and TTML while a local sidecar stays active', async ({
  page,
  media,
}) => {
  const tracks = await open(page, media, 'dash')
  await seek(page, 3.5)
  await tracks.selectOption('0')
  await cues(page, 'Doors open')
  const note = 'WEBVTT\n\n00:00:00.000 --> 00:00:05.500\nLocal note\n'
  expect(await loadSubtitles(page, note)).toBe('')
  await cues(page, 'Doors open', 'Local note')
  await tracks.selectOption('1')
  await cues(page, 'Ouverture des portes', 'Local note')
  await seek(page, 0.8)
  await cues(page, 'En attente', 'Local note')
  await expect(tracks).toHaveValue('1')
  await tracks.selectOption('')
  await cues(page, 'Local note')
  await loadSubtitles(page, null)
  await cues(page)
  await expect(page.locator('#track-error')).toBeEmpty()
})

test('switching tracks, turning subtitles off and replacing the source abort pending reads', async ({
  page,
  media,
}) => {
  let started = 0,
    aborted = 0
  media.routes.set('/subtitles/en.vtt', (_, res) => {
    // Send an incomplete response. The server sees a close only when the
    // browser abandons this read, even if the player hides the old text.
    started++
    res.once('close', () => aborted++)
    res.writeHead(200, { 'Content-Type': 'text/vtt' })
    res.write('WEBVTT\n\n00:00:00.000 --> 00:00:05.000\nObsolete')
  })
  const tracks = await open(page, media, 'dash')
  await seek(page, 0.8)
  async function block(n) {
    await tracks.selectOption('0')
    await expect.poll(() => started).toBe(n)
    expect(aborted).toBe(n - 1)
  }
  await block(1)
  await tracks.selectOption('1')
  await expect.poll(() => aborted).toBe(1)
  await cues(page, 'En attente')
  await block(2)
  await tracks.selectOption('')
  await expect.poll(() => aborted).toBe(2)
  await cues(page)
  await expect(page.locator('#track-error')).toBeEmpty()
  await block(3)
  await page.locator('#sample').click()
  await expect.poll(() => aborted).toBe(3)
  await expect(page.locator('#name')).toHaveText('Night Signal')
  await expect(page.locator('#state')).toHaveText('paused')
  await cues(page)
  await expect(page.locator('#track-error')).toBeEmpty()
})

test('invalid DASH subtitles leave the adaptive video playable', async ({ page, media }) => {
  media.routes.set('/subtitles/fr.ttml', (_, res) =>
    res
      .writeHead(200, { 'Content-Type': 'application/ttml+xml' })
      .end('<!DOCTYPE tt><tt><body><p dur="6s">Rejected</p></body></tt>'),
  )
  const tracks = await open(page, media, 'dash')
  await tracks.selectOption('1')
  await expect(page.locator('#track-error')).toHaveText('Could not load the subtitle track.')
  await cues(page)
  await toggle(page)
  await expect
    .poll(() =>
      page.locator('video').evaluate((v) => (v.paused || v.readyState < 2 ? 0 : v.currentTime)),
    )
    .toBeGreaterThan(0.7)
  await expect(page.locator('#state')).toHaveText('playing')
  await expect(page.locator('#retries')).toHaveText('0')
})

for (const [index, { codec, lines }] of fragmented.entries()) {
  test(`DASH ${codec} follows two-second MP4 fragments in playback and paused seeks`, async ({
    page,
    media,
  }) => {
    const tracks = await open(page, media, 'dash', '/fragmented.mpd')
    await seek(page, 0.8)
    await tracks.selectOption(String(index))
    await cues(page, lines[0])
    await toggle(page)
    await cues(page, lines[1])
    if (codec === 'stpp') await expect(page.locator('[data-xvp-captions] b u')).toHaveText(lines[1])
    expect(await page.locator('video').evaluate((v) => v.currentTime)).toBeGreaterThanOrEqual(2)
    await toggle(page)
    await expect(page.locator('#state')).toHaveText('paused')
    await seek(page, 4.8)
    await cues(page, lines[2])
    await seek(page, 2.8)
    await cues(page, lines[1])
    if (codec === 'stpp') await checkRegion(page)
    await seek(page, 2.1)
    await cues(page)
    await seek(page, 0.8)
    await cues(page, lines[0])
    const requests = media.requests.map((request) => request.path)
    for (const suffix of ['init.mp4', '1.m4s', '2.m4s', '3.m4s'])
      expect(requests).toContain(`/subtitles/${codec}-${suffix}`)
    await expect(page.locator('#track-error')).toBeEmpty()
    await expect(page.locator('#retries')).toHaveText('0')
  })
}

test('a DASH image subsample gives way to text and returns after a seek', async ({
  page,
  media,
}) => {
  const xml =
    '<tt xmlns="http://www.w3.org/ns/ttml" xmlns:s="http://www.w3.org/ns/ttml#styling" ' +
    'xmlns:m="http://www.smpte-ra.org/schemas/2052-1/2010/smpte-tt" s:extent="4px 4px">' +
    '<head><layout><region xml:id="r" s:origin="1px 2px" s:extent="1px 1px"/></layout></head>' +
    '<body region="r"><div m:backgroundImage="urn:mpeg:14496-30:subs:1"/>' +
    '<div begin="0.5s" m:backgroundImage="urn:mpeg:14496-30:subs:2"/></body></tt>'
  const png = Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==',
    'base64',
  )
  const payload = bytes(xml, 'bad', png)
  const subs = box(
    'subs',
    0x01000000,
    1,
    1,
    Buffer.of(0, 3),
    ...[xml.length, 3, png.length].flatMap((size) => [size, Buffer.alloc(6)]),
  )
  const moof = (offset) =>
    box(
      'moof',
      box('mfhd', 0, 1),
      box(
        'traf',
        box('tfhd', 0x020000, 1),
        box('tfdt', 0, 0),
        box('trun', 0x301, 1, offset, 2000, payload.length),
        subs,
      ),
    )
  media.routes.set('/subtitles/stpp-1.m4s', (_, res) =>
    res
      .writeHead(200, { 'Content-Type': 'application/mp4' })
      .end(bytes(moof(moof(0).length + 8), box('mdat', payload))),
  )
  const tracks = await open(page, media, 'dash', '/fragmented.mpd')
  await seek(page, 0.8)
  await tracks.selectOption('1')
  const image = page.locator('[data-xvp-bitmap]')
  await expect(image).toBeVisible()
  expect(
    await image.evaluate((canvas) => [...canvas.getContext('2d').getImageData(0, 0, 1, 1).data]),
  ).toEqual([255, 0, 0, 255])
  await seek(page, 2.8)
  await cues(page, 'En route')
  await expect(image).toHaveCount(0)
  await seek(page, 0.8)
  await expect(image).toBeVisible()
  await tracks.selectOption('')
  await expect(image).toHaveCount(0)
})

test('switching a second DASH language keeps the local file playing', async ({ page, media }) => {
  await open(page, media, 'dash')
  await seek(page, 0.8)
  expect(await loadSubtitles(page, 'WEBVTT\n\n00:00.000 --> 00:05.500\nLocal\n')).toBe('')
  const choose = (index) =>
    page.locator('xvp-player').evaluate(({ player }, n) => player.subtitles.selectSecond(n), index)
  await choose(1)
  await cues(page, 'Local', 'En attente')
  await choose(0)
  await cues(page, 'Local', 'Waiting')
  await choose(null)
  await cues(page, 'Local')
})

test('a malformed WVTT payload leaves the other MP4 subtitle track usable', async ({
  page,
  media,
}) => {
  media.routes.set('/subtitles/wvtt-1.m4s', (_, res) =>
    res
      .writeHead(200, { 'Content-Type': 'application/mp4' })
      .end(textFragment('wvtt', 1, Buffer.of(0xff))),
  )
  const tracks = await open(page, media, 'dash', '/fragmented.mpd')
  await seek(page, 0.8)
  await tracks.selectOption('0')
  await expect(page.locator('#track-error')).toHaveText('Could not load the subtitle track.', {
    timeout: 20_000,
  })
  await cues(page)
  await tracks.selectOption('1')
  await cues(page, 'Départ')
  const host = page.locator('xvp-player')
  await host.evaluate(({ player: { subtitles } }) => subtitles.selectSecond(0))
  await expect(page.locator('#track-error')).toHaveText('Could not load the subtitle track.')
  await cues(page, 'Départ')
  await host.evaluate(({ player: { subtitles } }) => subtitles.selectSecond(null))
  await seek(page, 2.8)
  await cues(page, 'En route')
  await expect(page.locator('#track-error')).toBeEmpty()
  await expect(page.locator('#retries')).toHaveText('0')
})

test('HLS reads clear STPP samples through a binary map on the video clock', async ({
  page,
  media,
}) => {
  const tracks = await open(page, media, 'hls', '/imsc.m3u8')
  await expect(tracks.locator('option[value="0"]')).toContainText('Français')
  await seek(page, 0.8)
  await tracks.selectOption('0')
  await cues(page, 'Départ')
  await seek(page, 4.8)
  await cues(page, 'Arrivée')
  await seek(page, 2.8)
  await cues(page, 'En route')
  await expect(page.locator('[data-xvp-captions] b u')).toHaveText('En route')
  await checkRegion(page)
  await seek(page, 2.1)
  await cues(page)
  await seek(page, 0.8)
  await cues(page, 'Départ')
  await expect(page.locator('#track-error')).toBeEmpty()
  expect(media.requests.filter((r) => r.path === '/subtitles/stpp-init.mp4')).toHaveLength(1)
})
