// Test the packed artifact from an isolated app with no workspace imports.
import { execFileSync } from 'node:child_process'
import { mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import assert from 'node:assert/strict'
import { build, createServer, preview } from 'vite'
import { chromium, firefox, webkit } from '../../../lab/web/browsers.mjs'
import { corpus } from '../../../lab/shared/generate.mjs'
import { encryptedMedia, testKeys, testStored } from './test-keys.mjs'
import { streamRoutes } from '../../../lab/shared/streams.mjs'
import { checkAnnouncements } from './test-announcements.mjs'
import { hdrPlaylist } from './test-hls-hdr.mjs'
import { descriptionSuite } from './test-description.mjs'
import { origin } from './origin.mjs'
import { handoffSuite } from './test-handoff.mjs'
import { mirrorSuite } from './test-mirror.mjs'
import { backupSuite } from './test-backup.mjs'
import { historySuite, expiredHistorySuite } from './test-history.mjs'
import { checkRaw } from './test-raw.mjs'
import { checkFilter } from './test-filter.mjs'
import { checkLatency } from './test-latency.mjs'
import { checkRefresh } from './test-refresh.mjs'
import { checkSequence } from './test-sequence.mjs'
import { checkOutputs } from './test-outputs.mjs'
import { castSuite } from './test-cast.mjs'
import { fieldSuite, filmSuite, shaderSuite } from './test-shader.mjs'
import { radioSuite } from './test-radio.mjs'
import { checkNativeHdr, checkOutputHints } from './test-video-output.mjs'
import { checkHdr } from './test-hdr.mjs'
import { eventSuite } from './test-metadata.mjs'
import { captionSuite } from './test-cc.mjs'
import { checkOutputLoss } from './test-output-loss.mjs'
import { checkControls } from './test-controls.mjs'
import { checkCompatibility, compatibility } from './test-compat.mjs'
import { checkElement } from './test-element.mjs'
import { checkArtwork } from './test-artwork.mjs'
import { checkSpatialStart } from './test-spatial-start.mjs'
import { check8k } from './test-8k.mjs'
import { checkDecoderLoss, checkSilentReader } from './test-decoder-loss.mjs'
import { checkAss } from './test-ass.mjs'
import { checkBitmaps } from './test-bitmap.mjs'
import { checkAngles } from './test-angles.mjs'
import { checkSync } from './test-sync.mjs'
import { checkAccuracy } from './test-frame-accuracy.mjs'
import { checkReverse } from './test-reverse.mjs'
import { checkExternalAudio } from './test-external-audio.mjs'
import { checkDynamics, checkMix, checkPitch, checkSilence, checkSpatial } from './test-mix.mjs'
import { checkAutoSave, checkViewing } from './test-viewing.mjs'
import { liveListSuite } from './test-dash-list.mjs'
import { chunkSuite } from './test-chunks.mjs'
import { checkGateway } from './test-gateway.mjs'
import { checkPeer } from './test-peer.mjs'
import { checkQuality } from './test-quality.mjs'
import { checkInterface } from './test-interface.mjs'
import { checkAutostart, checkSlowSound } from './test-autostart.mjs'
import { checkShutdown } from './test-shutdown.mjs'
import { checkParts, checkBlockedParts } from './test-parts.mjs'
import { liveTargetSuite } from './test-live-target.mjs'
import { routingSuite } from './test-routing.mjs'
import { minuteMovie } from './minute-movie.mjs'
import { recoverySuite } from './test-reader-recovery.mjs'
import { checkBrowserAudio } from './test-browser-audio.mjs'
import { checkBrowserFile } from './test-browser-file.mjs'
import { downloadSuite } from './test-downloads.mjs'
import { authorizationSuite } from './test-authorization.mjs'
import { traceClock } from './trace-clock.mjs'
import { checkLifecycle } from './test-lifecycle.mjs'
import { formatSuite } from './test-formats.mjs'
import { resilienceSuite } from './test-resilience.mjs'
import { layoutSuite } from './test-layouts.mjs'
import { steadySound } from './steady-sound.mjs'
import { pictureSuite } from './test-pictures.mjs'
import { withoutFFmpegSuite } from './test-without-ffmpeg.mjs'
import { cdnSuite } from './test-cdn.mjs'

const browserName = process.env.XVP_BROWSER ?? 'chrome'
if (!['chrome', 'firefox', 'webkit'].includes(browserName))
  throw Error('Set XVP_BROWSER to chrome, firefox or webkit.')

function launch(lifecycle = false) {
  if (browserName === 'firefox') return firefox.launch()
  if (browserName === 'webkit') return webkit.launch()
  if (lifecycle && process.env.XVP_TEST_CYCLES) return chromium.launch()
  // The installed Chrome closes about half a minute after it starts without a window.
  const { XVP_CHROME: executablePath } = process.env
  return chromium.launch(executablePath ? { executablePath } : { channel: 'chrome' })
}

const cycles = Number(process.env.XVP_TEST_CYCLES ?? 3)
if (!Number.isSafeInteger(cycles) || cycles < 1) throw Error('Expected a positive XVP_TEST_CYCLES')

// XVP_TEST_MODE=production and XVP_TEST_PART=2/3 run a share of the checks, so
// that several processes can divide them.
const modes = process.env.XVP_TEST_MODE?.split(',') ?? ['production', 'development']
const [part, parts] = (process.env.XVP_TEST_PART ?? '1/1').split('/').map(Number)
if (!(part >= 1 && part <= parts) || modes.some((m) => !/^(production|development)$/.test(m)))
  throw Error('Expected XVP_TEST_PART such as 1/3 and XVP_TEST_MODE production or development')
// XVP_TEST_ONLY='checkSync|checkFiles' repeats the matching checks.
// XVP_TEST_CASE='gap|silent' picks cases of the resilience suite among them.
const only = new RegExp(process.env.XVP_TEST_ONLY ?? '')
const failures = []
// One failed check must not hide the result of the others.
async function attempt(name, run) {
  try {
    await run()
  } catch (error) {
    failures.push(name)
    console.error('Failed', name, error)
  }
}

const { dir } = corpus()
const { version } = JSON.parse(readFileSync('packages/xvp-web/package.json', 'utf8'))
const tarball = resolve(process.env.XVP_PACK_DIR ?? 'artifacts', 'xvp-web-' + version + '.tgz')
const root = mkdtempSync(join(tmpdir(), 'xvp-consumer-'))
const media = await origin()
const cdn = await origin()
streamRoutes(media.routes)
const playlist = readFileSync(join(dir, 'low.m3u8'), 'utf8')
media.routes.set('/protected.m3u8', (_, res) =>
  res.end(playlist.replaceAll(/^(low\d+\.ts)$/gm, cdn.url + '/$1')),
)
media.routes.set('/channels.m3u', (_, res) => res.end('#EXTM3U\n' + cdn.url + '/denied.mp4\n'))
media.routes.set('/redirect.mp4', (_, res) =>
  res.writeHead(302, { Location: cdn.url + '/denied.mp4' }).end(),
)
for (const name of playlist.match(/^low\d+\.ts$/gm))
  cdn.routes.set('/' + name, (_, res) => res.end(readFileSync(join(dir, name))))
for (const name of readdirSync(dir)) {
  if (!/^((adaptive|low.*|high.*)\.(m3u8|ts)|vod\.mpd|wmv-wmv2-wmav2\.wmv|.*\.m4s)$/.test(name))
    continue
  media.routes.set('/' + name, (_, res) => res.end(readFileSync(join(dir, name))))
}
for (const name of ['audio-cover.mp3', 'ivf-av1.ivf']) {
  const bytes = readFileSync(join(dir, name))
  media.routes.set('/' + name, (_, res) => res.end(bytes))
}
const variable = readFileSync('testdata/Variable.mp4')
media.routes.set('/variable.mp4', (_, res) => res.end(variable))
media.routes.set('/queue.m3u', (_, res) =>
  res.end('#EXTM3U\n#EXTINF:-1,Short\nvariable.mp4\n#EXTINF:-1,Movie\nmovie.mp4\n'),
)
const tracks = readFileSync('testdata/Tracks.mkv')
media.routes.set('/tracks.mkv', (_, res) => res.end(tracks))
// Give the second Matroska track an unknown CodecID and replace the optional
// Tracks checksum with an equal-sized Void. Media data and offsets stay intact.
const unknownAudio = Buffer.from(tracks)
const alternate = unknownAudio.lastIndexOf('A_AAC')
assert.ok(alternate > unknownAudio.indexOf('A_AAC'))
unknownAudio.write('A_XVP', alternate)
const checksum = unknownAudio.lastIndexOf(Buffer.from('1654ae6b', 'hex'), alternate) + 6
assert.equal(unknownAudio.readUInt16BE(checksum), 0xbf84)
unknownAudio[checksum] = 0xec
media.routes.set('/unknown-audio.mkv', (_, res) => res.end(unknownAudio))
for (const name of readdirSync(dir).filter((file) => /^captions-.*\.(mp4|mkv)$/.test(file))) {
  media.routes.set('/' + name, (_, res) => res.end(readFileSync(join(dir, name))))
}
const mpd = readFileSync(join(dir, 'vod.mpd'), 'utf8')
media.routes.set('/captions.mpd', (_, res) =>
  res.end(
    mpd.replace(
      '</Period>',
      `<AdaptationSet id="2" contentType="text" lang="en" mimeType="text/vtt">
        <Representation id="2" bandwidth="256"><BaseURL>subtitles/en.vtt</BaseURL></Representation>
      </AdaptationSet>
      <AdaptationSet id="3" contentType="text" lang="fr" mimeType="application/ttml+xml">
        <Representation id="3" bandwidth="512"><BaseURL>${cdn.url}/subtitles/fr.ttml</BaseURL></Representation>
      </AdaptationSet>
    </Period>`,
    ),
  ),
)
media.routes.set('/subtitles/en.vtt', (_, res) =>
  res.writeHead(200, { 'Content-Type': 'text/vtt' }).end(`WEBVTT

00:00:00.500 --> 00:00:01.500
Waiting

00:00:02.500 --> 00:00:03.500
Departure
`),
)
cdn.routes.set('/subtitles/fr.ttml', (_, res) =>
  res.writeHead(200, { 'Content-Type': 'application/ttml+xml' }).end(
    `<tt xmlns="http://www.w3.org/ns/ttml" xml:lang="fr">
      <body><div><p begin="2.5s" dur="1s">Départ</p></div></body>
    </tt>`,
  ),
)
const secondAudio = mpd.match(
  /<AdaptationSet[^>]*contentType="audio"[\s\S]*?<\/AdaptationSet>/,
)?.[0]
assert.ok(secondAudio)
media.routes.set('/audio.mpd', (_, res) =>
  res.end(
    mpd.replace(
      '</Period>',
      secondAudio.replace('lang="und"', 'lang="nl"').replace('chunk-stream', 'alternate-stream') +
        '</Period>',
    ),
  ),
)
for (const name of readdirSync(dir).filter((n) => n.startsWith('chunk-stream1-'))) {
  media.routes.set('/' + name.replace('chunk-stream', 'alternate-stream'), (_, res) =>
    res.end(readFileSync(join(dir, name))),
  )
}
// Expose the DASH ladder over both protocols. Each rendition has a unique
// path so a test can distinguish an initial choice from a later switch.
media.routes.set('/ladder.mpd', (_, res) => res.end(readFileSync(join(dir, 'ladder.mpd'))))
media.routes.set('/ladder.m3u8', (_, res) =>
  res.end(
    [
      '#EXTM3U',
      '#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="sound",LANGUAGE="eng",NAME="English",DEFAULT=YES,URI="2.m3u8"',
      '#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="sound",LANGUAGE="fra",NAME="Français",URI="3.m3u8"',
      '#EXT-X-STREAM-INF:BANDWIDTH=120000,AUDIO="sound"',
      '0.m3u8',
      '#EXT-X-STREAM-INF:BANDWIDTH=600000,AUDIO="sound"',
      '1.m3u8',
    ].join('\n'),
  ),
)
for (const index of [0, 1, 2, 3]) {
  const segments = index < 2 ? [2, 2, 2] : [92168, 96256, 96256, 3312].map((n) => n / 48000)
  media.routes.set('/' + index + '.m3u8', (_, res) =>
    res.end(
      [
        '#EXTM3U',
        '#EXT-X-VERSION:7',
        '#EXT-X-TARGETDURATION:2',
        '#EXT-X-MAP:URI="abr-' + index + '-init.m4s"',
        ...segments.flatMap((duration, i) => [
          '#EXTINF:' + duration + ',',
          'abr-' + index + '-' + (i + 1) + '.m4s',
        ]),
        '#EXT-X-ENDLIST',
      ].join('\n'),
    ),
  )
}
const checkDescription = descriptionSuite(media, dir)
const checkHdrPlaylist = process.env.XVP_TEST_NATIVE_HDR === '1' ? hdrPlaylist(media) : undefined
const checkFilm = filmSuite(media)
const checkFields = fieldSuite(media)
const checkShader = shaderSuite(media)
const checkShaderYuv = shaderSuite(media, true)
const checkRadio = radioSuite(media)
const checkMetadata = eventSuite(media, dir)
const checkCaptions = captionSuite(media, root)
const checkBackups = backupSuite(media, cdn, playlist)
const checkLiveList = liveListSuite(media, dir)
const checkChunks = chunkSuite(media, dir)
const checkHistory = historySuite(media)
const checkExpiredHistory = expiredHistorySuite(media)
const checkHandoff = handoffSuite(media, dir)
const checkMirror = mirrorSuite(media, cdn, playlist, mpd)
const checkLiveTarget = liveTargetSuite(media)
const checkRouting = routingSuite(media, cdn, playlist)
const stampedMovie = readFileSync(join(dir, 'mp4-h264-aac.mp4'))
media.routes.set('/stamped-raw.mp4', (_, res) =>
  res.writeHead(200, { 'Content-Type': 'video/mp4' }).end(stampedMovie),
)
const checkCast = castSuite(media, stampedMovie)
const checkDownloads = downloadSuite(media, stampedMovie)
const longMovie = readFileSync(minuteMovie(join(dir, 'mp4-h264-aac.mp4'), join(root, 'minute.mp4')))
media.routes.set('/minute.mp4', (_, res) =>
  res.writeHead(200, { 'Content-Type': 'video/mp4' }).end(longMovie),
)
const checkRecovery = recoverySuite(media, longMovie)
const checkAuthorization = authorizationSuite(media, cdn, playlist)
const checkFormats = formatSuite(media)
const checkLayouts = layoutSuite(media)
const { checkPictures, checkPictureTrouble } = pictureSuite(media)
const checkWithoutFFmpeg = withoutFFmpegSuite(media, root, dir)
const resilience = await resilienceSuite()
const jwk = encryptedMedia(media)
async function checkRequests(page) {
  const first = media.requests.length
  const remote = cdn.requests.length
  await page.evaluate(
    async ({ url, extra }) => {
      const p = window.player
      const requests = { headers: { 'X-XVP-Test': 'local' }, allowedOrigins: [] }
      await p.probe(url + '/tagged.mp4', undefined, requests)
      await p.open(url + '/tagged.mp4', { protocol: 'file', requests })
      p.seek(3)
      await new Promise((complete, reject) => {
        const timer = setTimeout(() => reject(Error('Authenticated seek timed out')), 6000)
        const unsubscribe = p.subscribe(({ state }) => {
          if (state === 'paused' || state === 'error') {
            clearTimeout(timer)
            queueMicrotask(() => unsubscribe())
            if (state === 'error') reject(Error('Authenticated seek failed'))
            else complete()
          }
        })
      })
      for (const path of ['/channels.m3u', '/redirect.mp4', '/hang']) {
        let rejected = false
        try {
          await p.open(url + path, {
            requests: { ...requests, timeoutMs: path === '/hang' ? 100 : 3000 },
          })
        } catch {
          rejected = true
        }
        if (!rejected) throw Error('Request restrictions ignored')
      }
      await p.open(url + '/protected.m3u8', {
        protocol: 'hls',
        requests: { ...requests, allowedOrigins: [extra] },
      })
    },
    { url: media.url, extra: cdn.url },
  )
  const requests = media.requests
    .slice(first)
    .filter((r) => r.method !== 'OPTIONS' && ['/tagged.mp4', '/protected.m3u8'].includes(r.path))
  assert.ok(requests.length > 5 && requests.every((r) => r.tagged))
  const other = cdn.requests.slice(remote)
  assert.ok(other.length && other.every((r) => !r.tagged && r.path !== '/denied.mp4'))
  console.log('Passed header isolation, origin policy, redirect rejection and timeout')
}

async function checkQueue(page) {
  const labels = await page.evaluate(async (url) => {
    const p = window.player
    const queue = p.queue
    await p.open(url + '/queue.m3u')
    if (queue.index !== 0 || (await queue.previous())) throw Error('Incorrect first entry')
    queue.append({ source: url + '/tracks.mkv', label: 'Tracks' })
    queue.move(2, 1)
    if (!(await queue.next()) || p.chapters.length !== 2) throw Error('Incorrect next entry')
    queue.repeat = 'all'
    await queue.previous()
    await queue.previous()
    if (queue.index !== 2) throw Error('Queue did not wrap')
    queue.remove(1)
    if (queue.index !== 1) throw Error('Selection lost after removing an earlier item')
    queue.repeat = 'off'
    queue.shuffle()
    await queue.goTo(0)
    return queue.labels
  }, media.url)
  assert.deepEqual(labels, ['Short', 'Movie'])
  await page.click('#play')
  await page.waitForFunction(
    () =>
      window.player.queue.index === 1 &&
      window.player.playback.currentTime > 0.1 &&
      window.player.playback.state === 'playing',
    null,
    { timeout: 8000 },
  )
  await page.evaluate(async (url) => {
    const p = window.player
    await p.queue.replace([{ source: url + '/tracks.mkv' }, { source: url + '/variable.mp4' }])
    if (p.queue.index !== 0 || p.playback.state !== 'paused')
      throw Error('Queue replacement failed')
    const pending = p.queue.next().catch((e) => e.name)
    await p.open(url + '/movie.mp4')
    if ((await pending) !== 'AbortError' || p.queue.index !== -1)
      throw Error('Queue navigation survived replacement')
  }, media.url)
  console.log('Passed playlist edits, repeat, advance and queue cancellation')
}
async function checkSystemControls(page) {
  await page.evaluate(async (url) => {
    const session = navigator.mediaSession
    const register = session.setActionHandler.bind(session)
    const actions = new Map()
    session.setActionHandler = (action, handler) => {
      if (action === 'seekbackward') throw new DOMException('Unavailable', 'NotSupportedError')
      register(action, handler)
      if (handler) actions.set(action, handler)
      else actions.delete(action)
    }
    const p = window.player
    const other = await window.createPlayer(document.createElement('div'))
    try {
      await p.open(url + '/queue.m3u')
      if (!other.setMediaSession({ title: 'Other' })) throw Error('Missing media session')
      const previousPlay = actions.get('play')
      p.setMediaSession({ title: 'First' })
      other.destroy()
      await previousPlay({})
      if (session.metadata?.title !== 'First' || !actions.has('play'))
        throw Error('Wrong system controls owner')
      await actions.get('nexttrack')({})
      if (p.queue.index !== 1 || session.metadata !== null)
        throw Error('Metadata leaked across queue entries')
      await actions.get('seekto')({ seekTime: 2 })
      if (Math.abs(p.playback.currentTime - 2) >= 0.2) throw Error('System seek ignored')
      await actions.get('play')({})
      window.systemActions = actions
    } finally {
      other.destroy()
    }
  }, media.url)
  await page.waitForFunction(() => navigator.mediaSession.playbackState === 'playing', null, {
    timeout: 5000,
  })
  await page.evaluate(async () => {
    await window.systemActions.get('pause')({})
    window.player.setMediaSession(null)
    if (navigator.mediaSession.metadata || navigator.mediaSession.playbackState !== 'none')
      throw Error('System state survived release')
    if (window.systemActions.size) throw Error('Handlers survived release')
    delete navigator.mediaSession.setActionHandler
    delete window.systemActions
  })
  console.log('Passed system media commands, ownership transfer and metadata reset')
}

async function checkNavigation(page) {
  await page.evaluate((url) => window.player.open(url + '/variable.mp4'), media.url)
  assert.equal(await page.evaluate(() => window.player.playback.duration), 0.96)
  for (const [direction, time] of [
    [1, 0.04],
    [1, 0.16],
    [1, 0.24],
    [-1, 0.16],
    [-1, 0.04],
  ]) {
    await page.waitForFunction(
      (delta) => window.player.playback.state === 'paused' && window.player.stepFrame(delta),
      direction,
      { timeout: 5000 },
    )
    await page.waitForFunction(
      (t) =>
        window.player.playback.state === 'paused' &&
        Math.abs(window.player.playback.currentTime - t) < 0.001,
      time,
      { timeout: 5000 },
    )
  }
  await page.evaluate(() => window.player.seek(0.92))
  await page.waitForFunction(
    () =>
      window.player.playback.state === 'paused' &&
      Math.abs(window.player.playback.currentTime - 0.92) < 0.001,
    null,
    { timeout: 5000 },
  )
  await page.evaluate(async (url) => {
    const p = window.player
    await p.open(url + '/movie.mp4')
    p.sound.setDelay(0.1)
    p.sound.setEqualizer('voice')
    for (const invalid of [
      () => p.sound.setDelay(-0.21),
      () => p.sound.setEqualizer([1]),
      () => p.setLoop({ start: 3, end: 1 }),
    ]) {
      try {
        invalid()
      } catch (error) {
        if (error instanceof RangeError) continue
      }
      throw Error('Invalid settings accepted')
    }
    p.setLoop({ start: 0.1, end: 0.6 })
    window.wraps = 0
    window.loopTrace = []
    let previous = 0
    window.stopWatching = p.subscribe(({ currentTime, state }) => {
      if (window.loopTrace.length === 64) window.loopTrace.shift()
      window.loopTrace.push([Math.round(performance.now()), state, Math.round(currentTime * 1000)])
      if (previous > 0.45 && currentTime < 0.2) window.wraps++
      previous = currentTime
    })
  }, media.url)
  await page.click('#play')
  try {
    await page.waitForFunction(() => window.wraps >= 2, null, { timeout: 7000 })
  } catch (error) {
    const trace = await page.evaluate(() => window.loopTrace).catch(() => undefined)
    if (trace) console.error('Section repeat [wall ms, state, media ms]', JSON.stringify(trace))
    throw error
  }
  await page.evaluate(() => {
    window.stopWatching()
    window.player.setLoop(null)
    window.player.sound.setEqualizer('flat')
    window.player.sound.setDelay(-0.15)
  })
  await page.waitForFunction(() => window.player.playback.currentTime > 0.8, null, {
    timeout: 5000,
  })
  console.log('Passed variable-rate frame stepping, section repeat and audio settings')
}
async function checkFiles(page) {
  await page.evaluate(async (url) => {
    const player = window.player
    const song = url + '/audio-cover.mp3'
    const info = await player.probe(song)
    if (!info.audioOnly || info.width || info.height || info.fps || info.codec !== 'mp3')
      throw Error('Cover art reported as video')
    await player.open(song, { protocol: 'file', software: true })
    if (!player.playback.audioOnly || player.canPictureInPicture || player.stepFrame(1))
      throw Error('Unexpected video controls on audio')
    if (
      await player.snapshot().then(
        () => true,
        () => false,
      )
    )
      throw Error('Audio snapshot succeeded')
    await player.open(url + '/ivf-av1.ivf', { protocol: 'file', software: true })
    if (
      player.playback.audioOnly ||
      !player.playback.presented ||
      !player.playback.decoder.includes('WASM') ||
      player.playback.duration !== 6
    )
      throw Error('Software AV1 did not replace audio')
  }, media.url)
  console.log('Passed audio-only probing, cover art and AV1 software playback')
  await page.evaluate(async (url) => {
    const player = window.player
    await player.open(url)
    const [original, other] = player.tracks.list.filter((track) => track.kind === 'audio')
    if (!original.selected || original.codec !== 'aac' || other.codec !== 'none')
      throw Error('Expected a working AAC track and an unsupported alternative')
    const reason = await player.tracks.select('audio', other.index).then(
      () => undefined,
      (error) => error.message,
    )
    if (reason !== 'Unsupported audio track.')
      throw Error('Expected unavailable audio rejection, got ' + reason)
    if (
      player.playback.state !== 'paused' ||
      !player.tracks.list.find((track) => track.selected && track.index === original.index)
    )
      throw Error('Rejected selection replaced the original track')
    // Verify that the retained track still schedules real samples.
    player.volume = 0
    const start = AudioBufferSourceNode.prototype.start
    AudioBufferSourceNode.prototype.start = function (...args) {
      const result = start.apply(this, args)
      if (this.buffer?.getChannelData(0).some((n) => Math.abs(n) > 0.001)) {
        window.retainedAudio = true
        AudioBufferSourceNode.prototype.start = start
      }
      return result
    }
  }, media.url + '/unknown-audio.mkv')
  await page.click('#play')
  await page.waitForFunction(
    () => window.retainedAudio && window.player.playback.currentTime > 0.1,
    null,
    { timeout: 5000 },
  )
  await page.evaluate(() => {
    window.player.pause()
    window.player.volume = 1
  })
  console.log('Passed preservation of playable audio after an unavailable track selection')
  const metadata = await page.evaluate(async (url) => {
    const player = window.player
    const info = await player.probe(url)
    await player.open(url)
    player.subtitles.select(info.subtitles[0].index)
    player.seek(player.chapters[1].start)
    player.skip(0.3)
    await player.tracks.select('audio', info.audio[1].index)
    return [
      info.chapters.map((c) => c.title),
      player.tracks.list.filter((t) => t.selected).map((t) => t.language),
    ]
  }, media.url + '/tracks.mkv')
  assert.deepEqual(metadata, [['Opening', 'Closing'], ['fra']])
  await page.waitForFunction(
    () =>
      window.player.playback.activeCues[0]?.text === 'Second line' &&
      window.player.playback.state === 'paused',
    null,
    { timeout: 5000 },
  )
  await page.evaluate(() => {
    const p = window.player
    p.subtitles.load('WEBVTT\n\n00:00.000 --> 00:04.000 position:10%\n<i>Two</i>')
    p.subtitles.setStyle({ announce: true, size: 26 })
    p.seek(0.15 * p.duration)
  })
  await page.waitForFunction(() => window.player.playback.activeCues.length === 2, null, {
    timeout: 5000,
  })
  assert.deepEqual(await page.locator('[data-xvp-captions] span').allTextContents(), [
    'First line',
    'Two',
  ])
  await page.evaluate(() => window.player.subtitles.setDelay(1))
  await page.waitForFunction(() => window.player.playback.activeCues.length === 0, null, {
    timeout: 5000,
  })
  for (const name of ['subrip.mkv', 'ass.mkv', 'webvtt.mkv', 'mov_text.mp4']) {
    await page.evaluate(
      async (url) => {
        const p = window.player
        await p.open(url, { protocol: 'file', software: true })
        if (!p.playback.decoder.includes('WASM') || p.playback.activeCues.length)
          throw Error('File reset failed')
        p.subtitles.select(p.subtitles.list[0].index)
        p.seek(0.5)
      },
      media.url + '/captions-' + name,
    )
    await page.waitForFunction(
      () => window.player.playback.activeCues[0]?.text.includes('Night Signal'),
      null,
      { timeout: 5000 },
    )
  }
  console.log(
    'Passed file probe, chapters, languages, forced software decoding and four subtitle codecs',
  )
}
// These externally encoded reference files stay outside the package and
// the generated lab corpus. See the lab guide for the exact inputs.
async function checkReferenceFiles(page) {
  const { XVP_TEST_APE: ape, XVP_TEST_VVC: vvc } = process.env
  if (!ape && !vvc) return
  await page.evaluate(() => {
    const input = document.createElement('input')
    input.type = 'file'
    document.body.append(input)
  })
  const input = page.locator('input[type=file]')
  async function open(path, codec) {
    await input.setInputFiles(path)
    await input.evaluate(async (element, expected) => {
      const file = element.files[0]
      const p = window.player
      if ((await p.probe(file)).codec !== expected) throw Error('Wrong reference codec')
      await p.open(file, { protocol: 'file', software: true })
    }, codec)
  }
  if (vvc) {
    await open(vvc, 'vvc')
    const first = await page.evaluate(() => document.querySelector('canvas').toDataURL())
    await page.locator('#play').click()
    await page.waitForFunction(() => window.player.playback.presented >= 4, null, { timeout: 4000 })
    assert.notEqual(await page.evaluate(() => document.querySelector('canvas').toDataURL()), first)
    await page.evaluate(() => {
      window.player.pause()
      window.player.seek(0.7)
    })
    await page.waitForFunction(
      () => window.player.playback.state === 'paused' && window.player.playback.currentTime >= 0.69,
      null,
      { timeout: 4000 },
    )
    console.log('Passed VVC in MP4 and independent seek')
  }
  if (ape) {
    await open(ape, 'ape')
    // Each packet contains 16 audio blocks. With only the initial timestamped
    // block scheduled, playback advances through 1.57 seconds of silence.
    for (const start of [0, 35]) {
      if (start) {
        await page.evaluate((position) => window.player.seek(position), start)
        await page.waitForFunction(
          () =>
            window.player.playback.state === 'paused' && window.player.playback.currentTime >= 35,
          null,
          { timeout: 4000 },
        )
      }
      await page.locator('#play').click()
      for (const offset of [0.35, 0.75, 1.15, 1.9]) {
        await page.waitForFunction(
          (position) => window.player.playback.currentTime >= position,
          start + offset,
          { timeout: 4000 },
        )
        const peak = await page.evaluate(() => {
          const samples = new Float32Array(window.meter.fftSize)
          window.meter.getFloatTimeDomainData(samples)
          return Math.max(...samples)
        })
        assert.ok(peak > 0.0001, 'Silent APE output near ' + (start + offset))
      }
      await page.evaluate(() => window.player.pause())
    }
    console.log('Passed multi-block APE audio before and after a seek')
  }
}

async function checkAdaptivePolicy(page) {
  for (const extension of ['mpd', 'm3u8']) {
    const start = media.requests.length
    const choices = await page.evaluate(
      async (url) => {
        const p = window.player
        const adaptive = { maxVideoBitrate: 120000, audioLanguage: 'FRA-ca' }
        await p.queue.replace([{ source: url, options: { adaptive } }])
        adaptive.audioLanguage = 'eng'
        adaptive.maxVideoBitrate = 600000
        await p.queue.goTo(0)
        return p.tracks.list
      },
      media.url + '/ladder.' + extension,
    )
    assert.deepEqual(
      choices.filter((t) => t.kind === 'video').map((t) => t.bandwidth),
      [120000],
    )
    const selected = choices.find((t) => t.kind === 'audio' && t.selected)
    assert.equal(selected?.language, 'fra')
    assert.equal(selected?.pinned, false)
    const paths = media.requests.slice(start).map((r) => r.path)
    assert.ok(paths.includes('/abr-3-1.m4s'))
    assert.ok(paths.includes('/abr-0-1.m4s'))
    assert.ok(!paths.some((path) => /^\/(abr-)?[12][-.]/.test(path)))
    await page.evaluate(() => window.player.tracks.select('audio', 0))
    await page.waitForFunction(
      () => window.player.tracks.list.some((t) => t.language === 'eng' && t.selected),
      null,
      { timeout: 5000 },
    )
    await page.evaluate(() => window.player.tracks.select('audio', null))
    await page.waitForFunction(
      () => window.player.tracks.list.some((t) => t.language === 'fra' && t.selected && !t.pinned),
      null,
      { timeout: 5000 },
    )
  }
  console.log('Passed HLS and DASH initial language, video cap, queued options and track reset')
}

async function checkAdaptiveSubtitles(page) {
  const first = media.requests.length
  const remote = cdn.requests.length
  async function open(origins) {
    const choices = await page.evaluate(
      async ({ url, allowedOrigins }) => {
        const p = window.player
        const requests = { headers: { 'X-XVP-Test': 'local' }, allowedOrigins }
        await p.open(url, { protocol: 'dash', requests })
        if (
          p.subtitles.selected !== null ||
          p.playback.activeCues.length ||
          p.playback.subtitleError
        )
          throw Error('New source inherited subtitle state')
        return p.subtitles.list.map((t) => [t.index, t.language, t.codec])
      },
      { url: media.url + '/captions.mpd', allowedOrigins: origins },
    )
    assert.deepEqual(choices, [
      [0, 'en', 'webvtt'],
      [1, 'fr', 'ttml'],
    ])
  }
  async function cue(index, position, text, start) {
    await page.evaluate((time) => window.player.seek(time), position)
    await page.waitForFunction(
      (expected) => {
        const p = window.player
        const { state, currentTime, activeCues, subtitleError } = p.playback
        const [line] = activeCues
        return (
          state === 'paused' &&
          Math.abs(currentTime - expected.position) < 0.1 &&
          p.subtitles.selected === expected.index &&
          !subtitleError &&
          activeCues.length === 1 &&
          line.text === expected.text &&
          line.start === expected.start &&
          line.end === expected.start + 1
        )
      },
      { index, position, text, start },
      { timeout: 5000 },
    )
  }

  await open([])
  assert.ok(!media.requests.slice(first).some((r) => r.path === '/subtitles/en.vtt'))
  await page.evaluate(() => window.player.subtitles.select(0))
  await cue(0, 1, 'Waiting', 0.5)
  await cue(0, 3, 'Departure', 2.5)
  await page.evaluate(() => window.player.subtitles.setDelay(1))
  await page.waitForFunction(() => window.player.playback.activeCues.length === 0, null, {
    timeout: 5000,
  })
  await cue(0, 4, 'Departure', 3.5)
  const local = media.requests
    .slice(first)
    .filter((r) => r.path === '/subtitles/en.vtt' && r.method === 'GET')
  assert.ok(local.length && local.every((r) => r.tagged))

  await page.evaluate(() => window.player.subtitles.select(1))
  await page.waitForFunction(
    () => {
      const { state, subtitleError, activeCues } = window.player.playback
      return (
        state === 'paused' &&
        subtitleError === 'Could not load the subtitle track.' &&
        !activeCues.length
      )
    },
    null,
    { timeout: 5000 },
  )
  assert.deepEqual(cdn.requests.slice(remote), [])

  await open([cdn.url])
  assert.deepEqual(cdn.requests.slice(remote), [])
  await page.evaluate(() => window.player.subtitles.select(1))
  await cue(1, 3, 'Départ', 2.5)
  const other = cdn.requests.slice(remote)
  assert.ok(other.some((r) => r.method === 'GET' && r.path === '/subtitles/fr.ttml'))
  assert.ok(other.every((r) => !r.tagged))
  await page.evaluate(async (url) => {
    const p = window.player
    await p.open(url, { protocol: 'file' })
    if (
      p.subtitles.list.length ||
      p.subtitles.selected !== null ||
      p.playback.activeCues.length ||
      p.playback.subtitleError
    )
      throw Error('DASH subtitles survived source replacement')
  }, media.url + '/variable.mp4')
  console.log('Passed DASH subtitle discovery, paused seeks, delay, origin policy and cleanup')
}

async function checkCaptionLayout(page) {
  await page.evaluate(() => {
    document.getElementById('stage').style.height = '480px'
    const anchor = '00:00.000 --> 00:20.000 line:20% position:25%,line-left size:50% align:start'
    window.player.subtitles.load(
      [
        'WEBVTT',
        'NOTE\n00:00.000 --> 00:20.000\ncomment',
        anchor + '\n🌅<b>海<i>ن</i></b> &lt;b&gt; <img src=x onerror=alert()>',
        anchor + '\n<u>lower</u>',
        '00:00.000 --> 00:20.000 vertical:rl line:10% position:50% size:50%\n星空',
      ].join('\n\n'),
    )
  })
  await page.waitForFunction(() => window.player.playback.activeCues.length === 3, null, {
    timeout: 3000,
  })
  const overlay = page.locator('[data-xvp-captions]')
  const boxes = overlay.locator('span')
  assert.equal(await overlay.locator('img').count(), 0)
  assert.equal(await overlay.locator('b i').textContent(), 'ن')
  assert.equal(await overlay.locator('u').textContent(), 'lower')
  const runs = await page.evaluate(() => window.player.playback.activeCues[0].runs)
  assert.deepEqual(
    runs.map((r) => [r.start, r.end, r.bold, r.italic]),
    [
      [2, 3, true, false],
      [3, 4, true, true],
    ],
  )
  const rect = await overlay.boundingBox()
  const first = await boxes.nth(0).boundingBox()
  const lower = await boxes.nth(1).boundingBox()
  const vertical = await boxes.nth(2).boundingBox()
  assert.ok(Math.abs(first.x - rect.x - 120) < 1)
  assert.ok(Math.abs(first.y - rect.y - 159) < 1)
  assert.ok(Math.abs(first.width - 240) < 1)
  assert.ok(lower.y >= first.y + first.height - 0.1)
  assert.ok(Math.abs(vertical.height - 135) < 1)
  assert.ok(Math.abs(vertical.x + vertical.width - rect.x - 432) < 1)
  await page.evaluate(() => {
    document.getElementById('stage').style.height = '270px'
  })
  const resized = await boxes.nth(0).boundingBox()
  assert.ok(Math.abs(resized.y - rect.y - 54) < 1)
  await page.evaluate(() => window.player.subtitles.load(null))
  await page.evaluate(() =>
    window.player.subtitles.load(
      'WEBVTT\n\nREGION\nid:news\nlines:2\nscroll:up\nwidth:50%\nviewportanchor:25%,80%\n\n00:00.000 --> 00:20.000 region:news\nHeadlines',
    ),
  )
  await page.waitForFunction(() => window.player.playback.activeCues[0]?.region)
  const region = await page.evaluate(() => window.player.playback.activeCues[0].region)
  assert.deepEqual(region, { index: 0, lines: 2, scrollUp: true })
  const area = await boxes.first().locator('..').boundingBox()
  assert.ok(Math.abs(area.width - 240) < 1)
  assert.ok(Math.abs(area.x - rect.x - 120) < 1)
  assert.ok(Math.abs(area.y + area.height - rect.y - 216) < 1)
  await page.evaluate(() => window.player.subtitles.load(null))
  console.log('Passed Unicode decorations, vertical WebVTT, overlap and letterbox resize')
}

async function checkInputs(browser, appURL) {
  const page = await browser.newPage()
  const errors = []
  page.on('pageerror', (error) => errors.push(error.message))
  if (process.env.XVP_TEST_APE) {
    await page.addInitScript(() => {
      const connect = GainNode.prototype.connect
      GainNode.prototype.connect = function (destination, ...args) {
        if (destination instanceof AudioDestinationNode) {
          window.meter = this.context.createAnalyser()
          connect.call(this, window.meter)
        }
        return connect.call(this, destination, ...args)
      }
    })
  }
  await page.goto(appURL)
  await page.waitForFunction(() => window.player || window.failure)
  await checkReferenceFiles(page)
  await checkAdaptivePolicy(page)
  await page.evaluate(async (url) => {
    const p = window.player
    const song = await (await fetch(url + '/audio-cover.mp3')).arrayBuffer()
    const storage = new Uint8Array(song.byteLength + 16)
    storage.set(new Uint8Array(song), 8)
    const slice = storage.subarray(8, -8)
    if (!(await p.probe(slice)).audioOnly) throw Error('Could not inspect media bytes')
    await p.open(new Blob([song]))
    await p.queue.replace([{ source: slice }])
    storage.fill(0)
    await p.queue.goTo(0)
    if (!p.playback.audioOnly) throw Error('Queue lost media bytes')
    if (
      await p.thumbnail(0).then(
        () => true,
        () => false,
      )
    )
      throw Error('Previewed audio')
    const rejected = async (input) =>
      p.probe(input).then(
        () => false,
        () => true,
      )
    let calls = 0
    const invalid = {
      size: song.byteLength,
      read() {
        calls++
        return new Uint8Array()
      },
    }
    if (!(await rejected({ ...invalid, size: 1.5 })) || calls)
      throw Error('Invalid size reached reader')
    if (!(await rejected(invalid)) || calls !== 1) throw Error('Short read accepted or retried')
    let notify
    const started = new Promise((notifyStart) => {
      notify = notifyStart
    })
    const pending = p
      .open({
        size: song.byteLength,
        read(offset, count, signal) {
          notify(signal)
          return new Promise((_, reject) =>
            signal.addEventListener('abort', () => reject(signal.reason)),
          )
        },
      })
      .catch((error) => error.name)
    const interrupted = await started
    await p.open(song)
    if (!interrupted.aborted || (await pending) !== 'AbortError')
      throw Error('Reader was not cancelled')
    const movie = new Uint8Array(await (await fetch(url + '/movie.mp4')).arrayBuffer())
    await p.open({
      size: movie.length,
      async read(offset, count, signal) {
        signal.throwIfAborted()
        if (offset < 0 || count < 1 || count > 262144 || offset + count > movie.length)
          throw Error('Unsafe request')
        return movie.subarray(offset, offset + count)
      },
    })
    if (!movie.length) throw Error('Detached input')
    p.seek(10)
  }, media.url)
  await page.waitForFunction(
    () => {
      const { state, presented, currentTime } = window.player.playback
      return state === 'paused' && presented && Math.abs(currentTime - 10) < 0.1
    },
    null,
    { timeout: 5000 },
  )
  await checkCaptionLayout(page)
  await page.evaluate(async () => {
    const p = window.player
    const before = p.playback
    const stale = p.thumbnail(0).catch((error) => error.name)
    const thumbnail = await p.thumbnail(1, 160)
    if ((await stale) !== 'AbortError') throw Error('Obsolete thumbnail survived')
    const bitmap = await createImageBitmap(thumbnail)
    if (thumbnail.type !== 'image/png' || Math.max(bitmap.width, bitmap.height) !== 160)
      throw Error('Incorrect thumbnail dimensions')
    bitmap.close()
    const later = await p.thumbnail(10, 160)
    const first = new Uint8Array(await thumbnail.arrayBuffer())
    const second = new Uint8Array(await later.arrayBuffer())
    if (first.length === second.length && first.every((v, i) => v === second[i]))
      throw Error('Identical previews at different timestamps')
    const after = p.playback
    if (
      after.state !== 'paused' ||
      after.currentTime !== before.currentTime ||
      after.presented !== before.presented
    )
      throw Error('Preview changed active playback')
    const pending = p.thumbnail(3).catch((error) => error.name)
    p.destroy()
    if ((await pending) !== 'AbortError') throw Error('Preview survived destruction')
  })
  assert.deepEqual(errors, [])
  await page.close()
  console.log('Passed isolated PNG previews, cancellation and teardown')
  console.log('Passed media buffers, queue ownership, reader cancellation and random seeks')
}

// A browser can grant Clear Key access but produce an incompatible MediaSource
// event. Check the actual initialization type against the negotiated types.
async function checkKeys(page) {
  if (browserName === 'chrome') return testKeys(page, media, jwk)
  const reason = await page.evaluate(async () => {
    if (!navigator.requestMediaKeySystemAccess) return 'Encrypted Media Extensions unavailable'
    try {
      const access = await navigator.requestMediaKeySystemAccess('org.w3.clearkey', [
        {
          initDataTypes: ['cenc', 'keyids'],
          videoCapabilities: [{ contentType: 'video/mp4; codecs="avc1.42E01E"' }],
          audioCapabilities: [{ contentType: 'audio/mp4; codecs="mp4a.40.2"' }],
          persistentState: 'not-allowed',
          sessionTypes: ['temporary'],
        },
      ])
      const types = access.getConfiguration().initDataTypes
      document.addEventListener(
        'encrypted',
        (event) => {
          if (!types.includes(event.initDataType)) window.unsupportedInitType = event.initDataType
        },
        { capture: true, once: true },
      )
    } catch (error) {
      if (error.name !== 'NotSupportedError') throw error
      return 'Temporary Clear Key with H.264 and AAC unavailable'
    }
  })
  if (reason) return console.log('Skipped encrypted playback in', browserName, reason)
  try {
    await testKeys(page, media, jwk)
  } catch (error) {
    // WebKit can deliver sinf for CENC media even when the Clear Key CDM
    // accepts only cenc/keyids. Keep all other failures fatal.
    const type = await page.evaluate(() => window.unsupportedInitType)
    if (
      type !== 'sinf' ||
      !/The key system failed\.|The license request failed\./.test(error.message)
    )
      throw error
    console.log('Skipped Clear Key playback in', browserName, 'because the CDM rejects', type)
  }
}

async function check(browser, appURL, run, trace = false) {
  const page = await browser.newPage()
  await page.addInitScript(steadySound)
  if (trace) await traceClock(page)
  const errors = []
  page.on('pageerror', ({ message }) => {
    // WebKit reports a refused redirect here, and some checks cause one on purpose.
    if (browserName !== 'webkit' || !message.endsWith('due to access control checks.'))
      errors.push(message)
  })
  page.on('console', (message) => {
    if (message.type() === 'error') console.error(message.text().slice(0, 200))
  })
  page.on('response', (response) => {
    if (response.status() >= 400) console.error(response.status(), new URL(response.url()).pathname)
  })
  await page.goto(appURL)
  await page.waitForFunction(() => window.player || window.failure, null, { timeout: 10000 })
  const failure = await page.evaluate(() => window.failure)
  assert.equal(failure, undefined)
  try {
    await run(page)
  } catch (error) {
    if (trace) {
      const timing = await page
        .evaluate(() => {
          const { state, currentTime, presented, retries } = window.player.playback
          const video = document.querySelector('video')
          return {
            state,
            currentTime,
            presented,
            retries,
            buffered: window.player.buffered.slice(-2),
            clock: window.clockTrace?.(),
            video: video && [video.paused, video.readyState, video.currentTime, video.error?.code],
          }
        })
        .catch(() => undefined)
      console.error('Playback timing', JSON.stringify(timing))
    }
    throw error
  }
  assert.deepEqual(errors, [])
  await page.close()
}

async function checkPicture(page) {
  await checkNavigation(page)
  const size = await page.evaluate(async () => {
    const p = window.player
    p.pause()
    p.picture.setStyle({ fit: 'cover', zoom: 1.2, contrast: 1.1, rotation: 90, mirror: true })
    const canvas = document.querySelector('canvas')
    if (canvas.style.objectFit !== 'cover' || !canvas.style.transform.includes('90deg'))
      throw Error('Missing video style')
    const blob = await p.snapshot()
    const picture = await createImageBitmap(blob)
    const dimensions = [picture.width, picture.height, blob.type]
    picture.close()
    const scaled = await createImageBitmap(await p.snapshot(160))
    if (scaled.width !== 160 || scaled.height !== 90) throw Error('Wrong scaled snapshot')
    scaled.close()
    for (const limit of [0, -5, 2.4, 2049, Infinity, NaN]) {
      if (
        !(await p.snapshot(limit).then(
          () => false,
          (e) => e instanceof RangeError,
        ))
      )
        throw Error('Invalid size accepted')
    }
    const checkSize = (width, height) => {
      const rect = canvas.getBoundingClientRect()
      if (Math.abs(rect.width - width) > 0.1 || Math.abs(rect.height - height) > 0.1)
        throw Error('Incorrect display aspect ratio: ' + rect.width + 'x' + rect.height)
    }
    p.picture.setStyle({ aspectRatio: 4 / 3 })
    checkSize(360, 270)
    p.picture.setStyle({ aspectRatio: 4 / 3, fit: 'cover' })
    checkSize(480, 360)
    p.picture.setStyle({ aspectRatio: 4 / 3, rotation: 90 })
    checkSize(202.5, 270)
    p.picture.setStyle({})
    checkSize(480, 270)
    return dimensions
  })
  assert.deepEqual(size, [1920, 1080, 'image/png'])
  await page.evaluate(() => window.player.setFullscreen(true))
  await page.waitForFunction(() => document.fullscreenElement !== null)
  await page.evaluate(() => window.player.setFullscreen(false))
  // Playwright's WebKit offers the window, and then opens it for no video at all.
  if (browserName !== 'webkit' && (await page.evaluate(() => window.player.canPictureInPicture))) {
    await page.evaluate(() => window.player.setPictureInPicture(true))
    assert.ok(await page.evaluate(() => window.player.playback.pictureInPicture))
    await page.evaluate(() => window.player.setPictureInPicture(false))
  } else console.log('Skipped Picture in Picture in', browserName, 'because it opens no window')
  console.log('Passed picture controls, PNG export and fullscreen')
}

async function checkStreams(page) {
  await page.evaluate((url) => window.player.open(url + '/live.m3u8'), media.url)
  await page.waitForFunction(() => window.player.playback.liveWindow?.end > 3, null, {
    timeout: 6000,
  })
  await page.evaluate(() => {
    const p = window.player
    p.seek(p.playback.liveWindow.start)
    if (Math.abs(p.playback.currentTime - p.playback.liveWindow.start) > 0.1)
      throw Error('Live rewind failed')
    if (!p.goLive(1) || Math.abs(p.playback.liveWindow.end - p.playback.currentTime - 1) > 0.1)
      throw Error('Live jump failed')
    if (p.playback.state !== 'paused') throw Error('Seeking changed play intent')
  })
  console.log('Passed live window rewind and return to live')
  await page.click('#play')
  await page.waitForFunction(() => window.player.playback.state === 'playing', null, {
    timeout: 5000,
  })
  await page.evaluate(() => document.querySelector('video').pause())
  await page.waitForFunction(() => window.player.playback.state === 'paused', null, {
    timeout: 2000,
  })
  await page.evaluate(() => document.querySelector('video').play())
  await page.waitForFunction(() => window.player.playback.state === 'playing', null, {
    timeout: 5000,
  })
  await page.evaluate(() => {
    const video = document.querySelector('video')
    video.dispatchEvent(new Event('pause'))
    if (
      window.player.playback.state !== 'playing' ||
      video.paused ||
      window.player.playback.retries
    )
      throw Error('A stale pause changed live playback')
    window.player.pause()
  })
  console.log('Passed external pause, resume and stale pause during live playback')
  await page.evaluate((url) => window.player.open(url + '/adaptive.m3u8'), media.url)
  assert.deepEqual(
    await page.evaluate(() => window.player.tracks.list.map((t) => t.bandwidth)),
    [500000, 2000000],
  )
  assert.ok(await page.evaluate(async () => (await window.player.snapshot()).size > 100))
  await page.evaluate(() => window.player.tracks.select('video', 1))
  await page.click('#play')
  await page.waitForFunction(
    () =>
      document.querySelector('video').videoWidth === 1280 &&
      window.player.playback.currentTime > 0.3,
    null,
    { timeout: 6000 },
  )
  await page.evaluate(() => window.player.tracks.select('video', 0))
  await page.waitForFunction(
    () =>
      document.querySelector('video').videoWidth === 480 && window.player.playback.currentTime > 1,
    null,
    { timeout: 6000 },
  )
  await page.evaluate(() => window.player.tracks.select('video', null))
  await page.evaluate((url) => window.player.open(url + '/audio.mpd'), media.url)
  await page.evaluate(() => {
    const track = window.player.tracks.list.find((t) => t.label === 'nl')
    window.player.tracks.select('audio', track.index)
  })
  await page.click('#play')
  await page.waitForFunction(
    () =>
      window.player.tracks.list.some((t) => t.label === 'nl' && t.selected) &&
      window.player.playback.currentTime > 0.3,
    null,
    { timeout: 6000 },
  )
  assert.ok(media.requests.some((r) => r.path.includes('alternate-stream')))
  console.log('Passed manual video and audio selection')
  for (const name of ['movie.mp4', 'low.m3u8', 'vod.mpd', 'wmv-wmv2-wmav2.wmv']) {
    await page.evaluate((url) => window.player.open(url), media.url + '/' + name)
    assert.equal(await page.evaluate(() => window.player.playback.state), 'paused')
    await page.waitForFunction(
      () => window.player.buffered.some(({ start, end }) => start >= 0 && end > start),
      null,
      { timeout: 5000 },
    )
    await page.evaluate(() => {
      const video = document.querySelector('#stage video')
      window.startEvents = []
      const start = performance.now()
      for (const event of ['play', 'playing', 'waiting', 'stalled', 'pause', 'ended', 'error'])
        video?.addEventListener(event, () => {
          if (window.startEvents.length < 24)
            window.startEvents.push([
              event,
              Math.round(performance.now() - start),
              video.currentTime,
              video.readyState,
            ])
        })
    })
    await page.click('#play')
    try {
      await page.waitForFunction(() => window.player.playback.currentTime > 0.3, null, {
        timeout: 7000,
      })
    } catch (error) {
      // Preserve timing and state without collecting source URLs or headers.
      const trace = await page
        .evaluate(() => {
          const { state, currentTime, presented, dropped, retries } = window.player.playback
          const video = document.querySelector('#stage video')
          return {
            state,
            currentTime,
            presented,
            dropped,
            retries,
            paused: video?.paused,
            ready: video?.readyState,
            seeking: video?.seeking,
            buffered: window.player.buffered.slice(0, 8),
            events: window.startEvents,
            clock: window.clockTrace?.(),
          }
        })
        .catch(() => null)
      console.error('Playback start', name, JSON.stringify(trace))
      throw error
    }
    const status = await page.evaluate(() => {
      window.player.pause()
      window.player.seek(2)
      return window.player.playback
    })
    assert.ok(status.presented > 0)
    await page.waitForFunction(
      () =>
        window.player.playback.state === 'paused' &&
        Math.abs(window.player.playback.currentTime - 2) < 0.2,
      null,
      { timeout: 5000 },
    )
    console.log('Passed', name)
  }
  await page.evaluate(async (url) => {
    const cancelled = window.player.open(url + '/hang').catch((e) => e.name)
    await window.player.open(url + '/movie.mp4')
    if ((await cancelled) !== 'AbortError') throw Error('Pending open not cancelled')
    window.player.destroy()
    window.player.destroy()
    if (window.player.buffered.length) throw Error('Destroyed player retained buffered ranges')
  }, media.url)
  assert.equal(await page.locator('#stage>*').count(), 0)
}
try {
  writeFileSync(join(root, 'package.json'), '{"private":true,"type":"module"}')
  execFileSync(
    'npm',
    ['install', '--offline', '--ignore-scripts', '--no-audit', '--no-fund', tarball],
    { cwd: root },
  )
  compatibility(root, version)
  const checkCdn = cdnSuite(media, cdn, root, dir)
  const sdk = join(root, 'node_modules', 'xvp-web')
  const notice = readFileSync(join(sdk, 'codec-notice.html'), 'utf8')
  const materials = readdirSync(join(sdk, 'codecs'))
  assert.ok(notice.includes('href="./RUST-NOTICES.txt"'))
  assert.match(readFileSync(join(sdk, 'RUST-NOTICES.txt'), 'utf8'), /^wasm-bindgen [0-9.]+ /m)
  for (const [, url] of notice.matchAll(/(?:href|src)="([^"]+)"/g)) {
    if (url.startsWith('https://') || url === './RUST-NOTICES.txt') continue
    assert.match(url, /^\.\/codecs\/[^/]+$/, 'The notice must work away from the origin root')
    assert.ok(materials.includes(url.slice('./codecs/'.length)), 'Missing ' + url)
  }
  assert.doesNotMatch(readFileSync(join(sdk, 'README.md'), 'utf8'), /\]\(\.\.\//)
  console.log('Passed standalone documentation and codec notice links')
  writeFileSync(
    join(root, 'index.html'),
    '<link rel="icon" href="data:,"><div id="stage" style="width:480px;height:270px"></div><button id="play">Play</button><script type="module" src="./app.ts"></script>',
  )
  writeFileSync(
    join(root, 'app.ts'),
    `
  import { legacy } from './legacy'
  import { controlLabels, sdkVersion, createPlayer, openDownloads, manageOfflineLicense, clearViewingHistory, queryAudioOutput, queryVideoOutput, prepareAudioSequence, decodeFile, setFFmpeg, XvpError, type BufferedRange, type ErrorCode, type OpenOptions, type QualityReport } from 'xvp-web'
  import type { PlayerItem, XvpPlayerElement } from 'xvp-web/player'
  if (location.search === '?light') setFFmpeg(false)
  if (location.search === '?legacy') {
    legacy(document.getElementById('stage')!,document.querySelector('button')!).then(app=>{
      Object.assign(window,{player:app.player,app,version:sdkVersion})
    }).catch(error=>Object.assign(window,{failure:String(error)}))
  } else if (location.search === '?decode') {
    Object.assign(window, {decodeFile})
  } else if (location.search === '?element') {
    import('xvp-web/player').then(async () => {
      const element: XvpPlayerElement = document.createElement('xvp-player')
      const film: PlayerItem = { source: new URL('../film.mp4', location.href), title: 'A film' }
      element.addEventListener('titlechange', ({ detail }) => (document.title = detail.title))
      // @ts-expect-error A list has items, not addresses alone.
      void (() => element.open([film.source, 1]))
      document.getElementById('stage')!.append(element)
      Object.assign(window, { element, player: await element.ready })
    }).catch(error=>Object.assign(window,{failure:String(error)}))
  } else createPlayer(document.getElementById('stage')!).then(player => {
    const report: QualityReport | undefined = player.qualityReport()
    if (report) throw Error('Idle player reported quality events')
    const initial: readonly BufferedRange[] = player.buffered
    if (initial.length) throw Error('Idle player reported buffered ranges')
    const options: OpenOptions = { startTime: 0 }
    player.on('error', (error: XvpError) => { const code: ErrorCode = error.code; void [code, options] })
    // @ts-expect-error An event that does not exist.
    player.on('play', () => {})()
    const scoped = async () => { await using owned = player; owned.volume = 1 }
    void scoped
    Object.assign(window, {player, controlLabels, createPlayer, openDownloads, manageOfflineLicense, clearViewingHistory, queryAudioOutput, queryVideoOutput, prepareAudioSequence, decodeFile, setFFmpeg})
    document.getElementById('play')!.onclick = ()=>player.play()
  }).catch(error=>Object.assign(window,{failure:String(error)}))
  `,
  )
  execFileSync(
    'tsc',
    [
      '--ignoreConfig',
      '--strict',
      '--noEmit',
      '--module',
      'esnext',
      '--moduleResolution',
      'bundler',
      '--target',
      'es2023',
      'app.ts',
      'names.ts',
    ],
    { cwd: root, stdio: 'inherit' },
  )
  const options = { root, base: '/nested/', logLevel: 'warn', configFile: false }
  await build(options)
  for (const mode of modes) {
    const server =
      mode === 'production'
        ? await preview({ ...options, preview: { host: '127.0.0.1', port: 0 } })
        : await (
            await createServer({ ...options, server: { host: '127.0.0.1', port: 0 } })
          ).listen()
    let browser
    try {
      console.log(browserName, mode)
      if (part === 1 && only.test('first checks')) {
        browser = await launch()
        await attempt(mode + ' first checks', async () => {
          await check(
            browser,
            server.resolvedUrls.local[0] + '?legacy',
            (page) => checkCompatibility(page, media.url + '/stamped-raw.mp4', version),
            true,
          )
          await check(browser, server.resolvedUrls.local[0] + '?element', (page) =>
            checkElement(page, media.url + '/movie.mp4'),
          )
          const raw = await browser.newPage()
          await raw.addInitScript(() => {
            window.AudioContext = class {
              constructor() {
                window.openedAudio = true
              }
            }
          })
          await raw.goto(server.resolvedUrls.local[0] + '?decode')
          await raw.waitForFunction(() => Boolean(window.decodeFile), null, { timeout: 8000 })
          await checkRaw(raw, media.url + '/stamped-raw.mp4')
          await raw.close()
          await checkInputs(browser, server.resolvedUrls.local[0])
          await checkAutostart(browser, server.resolvedUrls.local[0], media.url + '/movie.mp4')
          await checkSlowSound(browser, server.resolvedUrls.local[0], media.url + '/movie.mp4')
        })
        await browser.close()
      }
      // On macOS, headless Chrome can close during a long group. Start fresh
      // only at independent boundaries. Keep queue and media session together
      // for user activation, and keep the lifecycle test in one process.
      const access = [checkKeys, (page) => testStored(page, media, jwk), checkRequests]
      const library = [checkFiles, checkQueue, checkSystemControls]
      const groups =
        browserName === 'chrome' && process.platform === 'darwin'
          ? [access, library, [checkPicture]]
          : [[...access, ...library, checkPicture]]
      const checks = [
        [(page) => checkViewing(page, media.url)],
        [(page) => checkAutoSave(page, media.url)],
        [(page) => checkFilter(page, media.url)],
        [(page) => checkMix(page, media.url)],
        [checkDynamics],
        [checkSpatial],
        [checkSpatialStart],
        [(page) => checkPitch(page, media.url)],
        [checkSequence],
        [checkSilence],
        [(page) => checkExternalAudio(page, media.url)],
        [(page) => checkReverse(page, media.url)],
        [(page) => checkAccuracy(page, process.env.XVP_TEST_FRAME_ACCURACY === '1')],
        [(page) => checkArtwork(page, media.url)],
        [checkAngles],
        [checkParts],
        [(page) => checkBlockedParts(page, media)],
        [checkBitmaps],
        [checkAss],
        [(page) => checkDecoderLoss(page, media.url)],
        ...(process.env.XVP_TEST_WATCHDOG === '1'
          ? [[(page) => checkSilentReader(page, media.url)]]
          : []),
        [checkOutputHints],
        ...(checkHdrPlaylist ? [[checkHdrPlaylist], [checkNativeHdr]] : []),
        [(page) => checkSync(page, media.url)],
        [(page) => checkSync(page, media.url, true)],
        [(page) => checkOutputLoss(page, media.url)],
        [(page) => checkControls(page, media.url)],
        [checkMetadata],
        [checkRadio],
        [checkDescription],
        [(page) => checkAnnouncements(page, media.url)],
        [(page) => checkHdr(page, media.url)],
        [checkShader],
        [(page) => checkOutputs(page, media.url)],
        [(page) => checkLatency(page, media.url)],
        [(page) => checkRefresh(page, media.url)],
        [checkFields],
        [checkFilm],
        [checkShaderYuv],
        [checkCaptions],
        [checkFormats],
        ...resilience.groups.map((group) => [(page) => resilience.check(page, group)]),
        [checkBackups],
        [checkLiveList],
        [checkChunks],
        [checkHistory],
        ...(process.env.XVP_TEST_HISTORY === '1' ? [[checkExpiredHistory]] : []),
        [checkCast],
        [checkPeer],
        [(page) => checkGateway(page, media.url)],
        [(page) => checkShutdown(page, media.url)],
        [(page) => checkQuality(page, media.url)],
        [(page) => checkInterface(page, media, media.url + '/captions.mpd')],
        [checkRecovery],
        [checkBrowserFile],
        [checkBrowserAudio],
        [checkLayouts],
        [checkPictures],
        [checkPictureTrouble],
        ...(process.env.XVP_TEST_8K ? [[(page) => check8k(page, process.env.XVP_TEST_8K)]] : []),
        [checkRouting],
        [checkMirror],
        [checkHandoff],
        [checkLiveTarget],
        [checkDownloads, checkAuthorization],
        ...groups,
        [checkStreams],
        [checkAdaptiveSubtitles],
        // They play finished files, so one mode is enough.
        ...(mode === 'production' ? [[checkWithoutFFmpeg], [checkCdn]] : []),
      ]
      for (const [index, group] of checks.entries()) {
        if (index % parts !== part - 1 || !only.test(group.join())) continue
        browser = await launch()
        await attempt(`${mode} group ${index + 1}: ${group.join(', ').slice(0, 200)}`, () =>
          check(
            browser,
            server.resolvedUrls.local[0],
            async (page) => {
              for (const run of group) await run(page)
            },
            group.includes(checkStreams) ||
              group.includes(checkRouting) ||
              group.includes(checkAngles),
          ),
        )
        await browser.close()
      }
      if (part === parts && only.test('checkLifecycle')) {
        browser = await launch(true)
        await attempt(mode + ' lifecycle', () =>
          checkLifecycle(browser, server.resolvedUrls.local[0], media.url, cycles),
        )
      }
    } finally {
      await browser?.close()
      await server.close()
    }
  }
} finally {
  media.close()
  cdn.close()
  resilience.close()
  rmSync(root, { recursive: true, force: true })
}
if (failures.length) {
  console.error(failures.length + ' failed: ' + failures.join('; '))
  process.exitCode = 1
}
