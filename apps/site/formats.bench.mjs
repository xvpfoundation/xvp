// Run from apps/site. See bench/README.md for the pinned SDKs.
// node formats.bench.mjs [rounds] [file-id ...]
// XVP_FFMPEG=off node formats.bench.mjs [rounds] [file-id ...]
// node formats.bench.mjs downloads        the code that each player loads for each file
//
// Each trial plays one three-second file in a fresh Chrome and looks at what
// the player puts out: the picture must show a red, then a green, then a blue
// block, and the sound must carry the file's 1 kHz tone.
//
// XVP_FFMPEG=off plays with XVP alone, after setFFmpeg(false) and from a server
// that has none of the FFmpeg files.
import { chromium } from '@playwright/test'
import { createServer } from 'node:http'
import { existsSync, mkdirSync, readFileSync, readdirSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { gzipSync } from 'node:zlib'
import { encode } from '../../packages/xvp-web/tests/encode.mjs'

const picture =
  'testsrc2=size=640x360:rate=30:duration=3,' +
  "drawbox=0:0:320:180:red:fill:enable='lt(t,1)'," +
  "drawbox=0:0:320:180:lime:fill:enable='gte(t,1)*lt(t,2)'," +
  "drawbox=0:0:320:180:blue:fill:enable='gte(t,2)'"
const tone = 'sine=frequency=1000:sample_rate=48000:duration=3'

const h264 = ['-c:v', 'libx264', '-preset', 'veryfast', '-pix_fmt', 'yuv420p']
const hevc = ['-c:v', 'libx265', '-preset', 'veryfast', '-pix_fmt', 'yuv420p', '-tag:v', 'hvc1']
const av1 = ['-c:v', 'libsvtav1', '-preset', '10', '-pix_fmt', 'yuv420p']
const vp9 = ['-c:v', 'libvpx-vp9', '-deadline', 'realtime', '-b:v', '1M', '-pix_fmt', 'yuv420p']
const mpeg2 = ['-c:v', 'mpeg2video', '-q:v', '4', '-pix_fmt', 'yuv420p']
const mpeg4 = ['-c:v', 'mpeg4', '-q:v', '4', '-pix_fmt', 'yuv420p']
const aac = ['-c:a', 'aac', '-b:a', '128k']
const opus = ['-c:a', 'libopus', '-b:a', '96k']
const pcm = ['-c:a', 'pcm_s16le']

// id, container, video, audio, MIME type, encoder arguments
export const fixtures = [
  ['mp4-h264-aac.mp4', 'MP4', 'H.264', 'AAC', 'video/mp4', [...h264, ...aac]],
  ['mp4-h264-ac3.mp4', 'MP4', 'H.264', 'AC-3', 'video/mp4', [...h264, '-c:a', 'ac3']],
  ['mp4-hevc-aac.mp4', 'MP4', 'HEVC', 'AAC', 'video/mp4', [...hevc, ...aac]],
  ['mp4-av1-opus.mp4', 'MP4', 'AV1', 'Opus', 'video/mp4', [...av1, ...opus]],
  [
    'mp4-mpeg4-mp3.mp4',
    'MP4',
    'MPEG-4 Part 2',
    'MP3',
    'video/mp4',
    [...mpeg4, '-c:a', 'libmp3lame'],
  ],
  [
    'mov-prores-pcm.mov',
    'QuickTime',
    'ProRes',
    'PCM',
    'video/quicktime',
    ['-c:v', 'prores_ks', '-profile:v', '0', '-pix_fmt', 'yuv422p10le', ...pcm],
  ],
  ['mov-h264-alac.mov', 'QuickTime', 'H.264', 'ALAC', 'video/quicktime', [...h264, '-c:a', 'alac']],
  ['mkv-h264-aac.mkv', 'Matroska', 'H.264', 'AAC', 'video/x-matroska', [...h264, ...aac]],
  [
    'mkv-hevc-eac3.mkv',
    'Matroska',
    'HEVC',
    'E-AC-3',
    'video/x-matroska',
    [...hevc, '-c:a', 'eac3'],
  ],
  [
    'mkv-h264-dts.mkv',
    'Matroska',
    'H.264',
    'DTS',
    'video/x-matroska',
    [...h264, '-c:a', 'dca', '-strict', '-2'],
  ],
  ['mkv-vp9-opus.mkv', 'Matroska', 'VP9', 'Opus', 'video/x-matroska', [...vp9, ...opus]],
  ['mkv-av1-flac.mkv', 'Matroska', 'AV1', 'FLAC', 'video/x-matroska', [...av1, '-c:a', 'flac']],
  [
    'mkv-h264-truehd.mkv',
    'Matroska',
    'H.264',
    'TrueHD',
    'video/x-matroska',
    [...h264, '-c:a', 'truehd', '-strict', '-2'],
  ],
  [
    'webm-vp8-vorbis.webm',
    'WebM',
    'VP8',
    'Vorbis',
    'video/webm',
    ['-c:v', 'libvpx', '-deadline', 'realtime', '-b:v', '1M', '-c:a', 'vorbis', '-strict', '-2'],
  ],
  ['webm-vp9-opus.webm', 'WebM', 'VP9', 'Opus', 'video/webm', [...vp9, ...opus]],
  [
    'avi-mpeg4-mp3.avi',
    'AVI',
    'MPEG-4 Part 2',
    'MP3',
    'video/x-msvideo',
    [...mpeg4, '-vtag', 'XVID', '-c:a', 'libmp3lame'],
  ],
  [
    'avi-mjpeg-pcm.avi',
    'AVI',
    'Motion JPEG',
    'PCM',
    'video/x-msvideo',
    ['-c:v', 'mjpeg', '-q:v', '4', '-pix_fmt', 'yuvj420p', ...pcm],
  ],
  [
    'wmv-wmv2-wma.wmv',
    'ASF (WMV)',
    'WMV 8',
    'WMA 2',
    'video/x-ms-wmv',
    ['-c:v', 'wmv2', '-q:v', '4', '-c:a', 'wmav2', '-f', 'asf'],
  ],
  ['flv-h264-aac.flv', 'FLV', 'H.264', 'AAC', 'video/x-flv', [...h264, ...aac, '-ar', '44100']],
  ['ts-h264-aac.ts', 'MPEG-TS', 'H.264', 'AAC', 'video/mp2t', [...h264, ...aac]],
  ['ts-mpeg2-ac3.ts', 'MPEG-TS', 'MPEG-2', 'AC-3', 'video/mp2t', [...mpeg2, '-c:a', 'ac3']],
  [
    'mpg-mpeg2-mp2.mpg',
    'MPEG-PS',
    'MPEG-2',
    'MP2',
    'video/mpeg',
    [...mpeg2, '-c:a', 'mp2', '-f', 'vob'],
  ],
  [
    'mpg-mpeg1-mp2.mpg',
    'MPEG-PS',
    'MPEG-1',
    'MP2',
    'video/mpeg',
    ['-c:v', 'mpeg1video', '-q:v', '4', '-c:a', 'mp2', '-f', 'mpeg'],
  ],
  ['mxf-mpeg2-pcm.mxf', 'MXF', 'MPEG-2', 'PCM', 'application/mxf', [...mpeg2, ...pcm]],
]

/** Where the files are, for tests that start in another folder. */
export const dir = fileURLToPath(new URL('.cache/bench/formats/', import.meta.url))
export function makeFixtures() {
  mkdirSync(dir, { recursive: true })
  for (const [name, , , , , encoder] of fixtures) {
    if (existsSync(dir + name)) continue
    encode(
      ['-f', 'lavfi', '-i', picture, '-f', 'lavfi', '-i', tone]
        .concat(['-ac', '2', '-g', '30', '-bitexact'], encoder)
        .concat(dir + name),
      { stdio: ['ignore', 'ignore', 'inherit'], env: { ...process.env, SVT_LOG: '0' } },
    )
  }
}

const light = process.env.XVP_FFMPEG === 'off'
const players = light ? ['XVP without FFmpeg'] : ['XVP', 'Shaka Player', 'Video.js', 'Native video']

async function main() {
  makeFixtures()
  const downloads = process.argv[2] === 'downloads'
  const rounds = downloads ? 1 : Number(process.argv[2] || 1)
  const only = process.argv.slice(3)
  const files = new Map([
    ['/', '<!doctype html><body style="margin:0"><button id="go">Start</button>'],
  ])
  if (!light)
    for (const name of ['video.js', 'shaka.js'])
      files.set('/' + name, readFileSync('.cache/bench/' + name))
  const sdk = '../../dist-web'
  files.set('/index.js', readFileSync(sdk + '/index.js'))
  for (const name of readdirSync(sdk + '/assets'))
    if (!light || !/^(reader|ffmpeg|extra|av2)\.(mjs|wasm)$/.test(name))
      files.set('/assets/' + name, readFileSync(sdk + '/assets/' + name))
  for (const [name] of fixtures) files.set('/media/' + name, readFileSync(dir + name))
  const types = { wasm: 'application/wasm', js: 'text/javascript', mjs: 'text/javascript' }
  const loaded = new Set()
  const server = createServer((req, res) => {
    const path = new URL(req.url, 'http://localhost').pathname
    if (!files.has(path)) return res.writeHead(404).end()
    if (/\.(m?js|wasm)$/.test(path)) loaded.add(path)
    const type = types[path.split('.').pop()] ?? (path === '/' ? 'text/html' : 'video/mp4')
    res.writeHead(200, { 'Content-Type': type }).end(files.get(path))
  })
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve))
  try {
    console.log(
      downloads
        ? 'file,container,video,audio,player,code,gzip,parts'
        : 'platform,file,container,video,audio,player,round,picture,sound',
    )
    for (let round = 1; round <= rounds; round++)
      for (const [name, container, video, audio, mime] of fixtures) {
        if (only.length && !only.includes(name)) continue
        for (const player of players) {
          loaded.clear()
          const result = await trial(server.address().port, player, name, mime)
          console.error(name, player, JSON.stringify(result))
          if (downloads) {
            const parts = [...loaded].sort()
            const sum = (size) => parts.reduce((all, path) => all + size(files.get(path)), 0)
            const sizes = [sum((body) => body.length), sum((body) => gzipSync(body).length)]
            const names = parts.map((path) => path.split('/').at(-1)).join(' ')
            console.log([name, container, video, audio, player, ...sizes, names].join())
            continue
          }
          const row = ['web', name, container, video, audio, player, round]
          console.log(row.concat(+result.picture, +result.sound).join())
        }
      }
  } finally {
    server.close()
  }
}

async function trial(port, engine, fixture, type) {
  const { XVP_CHROME: executablePath } = process.env
  const browser = await chromium.launch({
    ...(executablePath ? { executablePath } : { channel: 'chrome' }),
    args: ['--autoplay-policy=no-user-gesture-required'],
  })
  try {
    const page = await browser.newPage()
    await page.goto('http://127.0.0.1:' + port)
    const script = { 'Video.js': '/video.js', 'Shaka Player': '/shaka.js' }[engine]
    if (script) await page.addScriptTag({ url: script })
    // A real click, so that the page may start sound.
    await page.click('#go')
    return await page.evaluate(
      async ([name, file, mime]) => {
        const blob = new File([await (await fetch('/media/' + file)).blob()], file, { type: mime })
        const mount = document.createElement('div')
        mount.style.cssText = 'width:640px;height:360px'
        document.body.append(mount)
        let analyser
        const listen = (context, source) => {
          analyser = context.createAnalyser()
          analyser.fftSize = 2048
          analyser.smoothingTimeConstant = 0
          source.connect(analyser)
        }
        let frame, failed, note, ended
        const fail = (error) => {
          failed = String(error?.message ?? error ?? 'error').slice(0, 160)
        }
        if (name.startsWith('XVP')) {
          // Hear what XVP sends to the speakers.
          const connect = AudioNode.prototype.connect
          AudioNode.prototype.connect = function (target, ...rest) {
            if (target instanceof AudioDestinationNode && !analyser) listen(this.context, this)
            return connect.call(this, target, ...rest)
          }
          const { createPlayer, setFFmpeg } = await import('/index.js')
          if (name !== 'XVP') setFFmpeg(false)
          const player = await createPlayer(mount)
          frame = () => player.playback.presented && mount.querySelector('canvas')
          note = () => player.playback.decoder + ' ' + player.playback.message
          ended = () => player.playback.state === 'ended'
          player
            .open(blob, { protocol: 'file' })
            .then(() => player.play())
            .catch(fail)
          setInterval(() => player.playback.state === 'error' && fail(player.playback.message), 50)
        } else {
          const video = document.createElement('video')
          video.width = 640
          video.height = 360
          video.preload = 'auto'
          mount.append(video)
          const context = new AudioContext()
          const source = context.createMediaElementSource(video)
          listen(context, source)
          source.connect(context.destination)
          await context.resume()
          frame = () => video.readyState >= 2 && video
          ended = () => video.ended
          video.addEventListener('error', () => fail(video.error?.message || 'media error'))
          const url = URL.createObjectURL(blob)
          if (name === 'Video.js') {
            const player = window.videojs(video, { controls: false, preload: 'auto' })
            await new Promise((resolve) => player.ready(resolve))
            player.on('error', () => fail(player.error()?.message))
            player.src({ src: url, type: mime })
            Promise.resolve(player.play()).catch(() => {})
          } else if (name === 'Shaka Player') {
            const player = new window.shaka.Player()
            await player.attach(video)
            player.addEventListener('error', (event) => fail('Shaka ' + event.detail?.code))
            player
              .load(url, 0, mime)
              .then(() => video.play())
              .catch((error) => fail('Shaka ' + (error?.code ?? error)))
          } else {
            video.src = url
            video.play().catch(fail)
          }
        }
        const canvas = document.createElement('canvas')
        canvas.width = 64
        canvas.height = 36
        const context = canvas.getContext('2d', { willReadFrequently: true })
        const spectrum = new Float32Array(1024)
        const colors = ['red', 'green', 'blue']
        let stage = 0
        let heard = 0
        const start = performance.now()
        let failedAt
        while (performance.now() - start < 20000) {
          const source = frame()
          if (source && stage < 3) {
            context.drawImage(source, 0, 0, 64, 36)
            // The middle of the colored block.
            const [r, g, b] = context.getImageData(16, 9, 1, 1).data
            const seen =
              r > 140 && g < 110 && b < 110
                ? 'red'
                : g > 140 && r < 110 && b < 110
                  ? 'green'
                  : b > 140 && r < 110 && g < 110
                    ? 'blue'
                    : ''
            if (seen === colors[stage]) stage++
          }
          if (analyser && heard < 5) {
            analyser.getFloatFrequencyData(spectrum)
            const hz = analyser.context.sampleRate / analyser.fftSize
            let peak = 0
            for (let i = 1; i < spectrum.length; i++) if (spectrum[i] > spectrum[peak]) peak = i
            if (spectrum[peak] > -60 && Math.abs(peak * hz - 1000) < 60) heard++
          }
          if (stage === 3 && heard === 5) break
          // After a failure or the end, allow what already plays a moment to show itself.
          if ((failed || ended()) && !failedAt) failedAt = performance.now()
          if (failedAt && performance.now() - failedAt > 1500) break
          await new Promise((resolve) => setTimeout(resolve, 20))
        }
        return {
          picture: stage === 3,
          sound: heard === 5,
          stage,
          heard,
          seconds: +((performance.now() - start) / 1000).toFixed(1),
          note: (failed ?? '') + (note ? ' ' + note() : ''),
        }
      },
      [engine, fixture, type],
    )
  } catch (error) {
    return { picture: false, sound: false, note: String(error).slice(0, 160) }
  } finally {
    await browser.close()
  }
}

if (import.meta.url === new URL(process.argv[1], 'file://').href) await main()
