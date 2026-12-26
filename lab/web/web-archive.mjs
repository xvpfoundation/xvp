// Fixed MOV catalogue profiles. Compare whole frames, including edges, and
// both audio channels with a sequential decode in the host FFmpeg executable.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { readFileSync, readdirSync } from 'node:fs'
import { join } from 'node:path'
import { chromium, firefox, webkit } from './browsers.mjs'
import { corpus } from '../shared/generate.mjs'
import { serve } from '../shared/server.mjs'

const raw = process.argv[2] === '--pixels'
assert.deepEqual(process.argv.slice(2), raw ? ['--pixels'] : [])
const sdk = process.env.XVP_SDK ?? 'dist-web'
const files = ['index.js', ...readdirSync(join(sdk, 'assets')).map((name) => 'assets/' + name)]
const { dir } = corpus()
const { server, base } = await serve(0, {
  mediaOnly: true,
  extraFiles: files.map((name) => ['/bench/' + name, join(sdk, name)]),
  installed(_, res) {
    res
      .writeHead(200, { 'Content-Type': 'text/html' })
      .end(
        '<!doctype html><script type="module">import {decodeFile} from "/bench/index.js"; window.decodeFile=decodeFile</script>',
      )
  },
})
const hash = (file) => createHash('sha256').update(readFileSync(file)).digest('hex')
const cases = [
  'mov-qtrle-adpcm_ima_qt.mov',
  'mov-rpza-pcm_s16be.mov',
  'mov-v210-pcm_s24le.mov',
  'mov-r210-pcm_f32be.mov',
]
const formats = ['rgb24', 'rgb555le', 'yuv422p10le', 'gbrp10le']
function reference(path, start, format) {
  const video = format !== 'f32le'
  const output = video
    ? ['-map', '0:v:0', '-frames:v', '6', '-pix_fmt', format, '-f', 'rawvideo']
    : ['-map', '0:a:0', '-t', '0.25', '-f', 'f32le']
  const result = execFileSync(
    'ffmpeg',
    [
      '-v',
      'error',
      '-threads',
      '1',
      '-filter_threads',
      '1',
      '-i',
      path,
      '-ss',
      String(start),
      ...output,
      '-',
    ],
    { timeout: 10000, maxBuffer: 2 * 1024 * 1024 },
  )
  const stride = { rgb24: 3, rgb555le: 2, gbrp10le: 6 }[format] ?? 4
  assert.equal(result.length, video ? 6 * 256 * 144 * stride : 12000 * 2 * 4)
  return result
}
// Separate native sample mismatches from any conversion on the way through
// VideoFrame. Keep the untagged and sRGB controls independent of the gate.
async function ramp() {
  const input = Uint8Array.from({ length: 256 * 12 * 4 }, (_, i) =>
    i % 4 === 3 ? 255 : Math.floor(i / 4) % 256,
  )
  const results = []
  const peak = (data) => Math.max(...data.map((n, i) => Math.abs(n - input[i])))
  for (const transfer of [undefined, 'iec61966-2-1', 'bt709']) {
    for (const primaries of [undefined, 'bt709']) {
      const frame = new VideoFrame(input, {
        format: 'RGBA',
        codedWidth: 256,
        codedHeight: 12,
        timestamp: 0,
        colorSpace: { fullRange: true, matrix: 'rgb', transfer, primaries },
      })
      try {
        const bytes = new Uint8Array(input.length)
        await frame.copyTo(bytes)
        const canvas = new OffscreenCanvas(256, 12).getContext('2d')
        canvas.drawImage(frame, 0, 0)
        results.push({
          transfer,
          primaries,
          format: frame.format,
          copy: peak(bytes),
          canvas: peak(canvas.getImageData(0, 0, 256, 12).data),
        })
      } finally {
        frame.close()
      }
    }
  }
  return results
}
async function inspect({ name, start, layout }) {
  const read = async (format) => (await fetch('/reference/' + format)).arrayBuffer()
  const rgb = new Uint8Array(await read(layout ?? 'rgba'))
  const audio = new Float32Array(await read('f32le'))
  let native
  const ctx = new OffscreenCanvas(256, 144).getContext('2d', { willReadFrequently: true })
  const frames = []
  let pixels = 0,
    peakError = 0,
    soundError = 0,
    pcm = 0,
    maxTimeError = 0,
    format
  let retained, original
  const result = await window.decodeFile('/media/' + name, {
    start,
    end: start + 0.25,
    async [layout ? 'onPixels' : 'onVideo'](frame, time) {
      if (layout) {
        if (
          frame.width !== 256 ||
          frame.height !== 144 ||
          frame.format !== layout ||
          frame.primaries !== 1 ||
          frame.transfer !== 1 ||
          frame.matrix !== (layout === 'yuv422p10le' ? 1 : 0)
        )
          throw Error('Pixel layout or color tags')
        format = frame.format
        const data = frame.data
        if (!retained) {
          retained = data
          original = data.slice()
        }
        if (
          !data.length ||
          data.length * 6 !== rgb.length ||
          data.buffer.byteLength !== data.length
        )
          throw Error('Pixel size')
        const index = frames.length * data.length
        for (let i = 0; i < data.length; i++) {
          const delta = Math.abs(data[i] - rgb[index + i])
          if (delta) pixels++
          peakError = Math.max(peakError, delta)
        }
        frames.push(time)
        return
      }
      if (frame.displayWidth !== 256 || frame.displayHeight !== 144) throw Error('Geometry')
      format ??= frame.format
      if (format !== frame.format) throw Error('Changing format')
      let bytes,
        referencePixels = rgb
      if (format === 'RGBA' || format === 'I422P10') {
        bytes = new Uint8Array(frame.allocationSize())
        await frame.copyTo(bytes)
        if (format === 'I422P10') {
          native ??= new Uint8Array(await read('yuv422p10le'))
          referencePixels = native
        }
      } else {
        ctx.drawImage(frame, 0, 0)
        bytes = ctx.getImageData(0, 0, 256, 144).data
      }
      if (bytes.length !== 256 * 144 * 4) throw Error('Layout')
      const at = frames.length * bytes.length
      for (let j = 0; j < bytes.length; j++) {
        const error = Math.abs(bytes[j] - referencePixels[at + j])
        peakError = Math.max(peakError, error)
        if (error) pixels++
      }
      frames.push(time)
    },
    onAudio({ planes, sampleRate, position }) {
      if (sampleRate !== 48000 || planes.length !== 2) throw Error('PCM format')
      maxTimeError = Math.max(maxTimeError, Math.abs(position - start - pcm / sampleRate))
      for (let j = 0; j < planes[0].length; j++, pcm++)
        for (let c = 0; c < 2; c++)
          soundError = Math.max(soundError, Math.abs(planes[c][j] - audio[pcm * 2 + c]))
    },
  })
  if (layout && (!retained?.length || !retained.every((v, i) => v === original[i])))
    throw Error('First frame changed after delivery')
  return {
    name,
    start,
    format,
    frames,
    pixels,
    peakError,
    pcm,
    soundError,
    maxTimeError,
    ...result,
  }
}
try {
  console.log(
    'SDK',
    hash(join(sdk, 'index.js')),
    execFileSync('ffmpeg', ['-version'], { encoding: 'utf8' }).split('\n')[0],
  )
  for (const name of cases) console.log(name, hash(join(dir, name)))
  for (const engine of [chromium, firefox, webkit]) {
    const browser = await engine.launch(engine === chromium ? { channel: 'chrome' } : {})
    try {
      console.log('Engine', browser.version())
      const page = await browser.newPage()
      const inputs = new Map()
      await page.route(base + '/reference/*', (route) => {
        const body = inputs.get(new URL(route.request().url()).pathname.split('/').pop())
        return route.fulfill({ status: body ? 200 : 404, body })
      })
      await page.goto(base + '/installed')
      await page.waitForFunction(() => !!window.decodeFile, null, { timeout: 5000 })
      if (!raw) console.log('Ramp', JSON.stringify(await page.evaluate(ramp)))
      for (const name of cases)
        for (const start of [0, 3.25]) {
          try {
            inputs.clear()
            const layout = raw ? formats[cases.indexOf(name)] : undefined
            const videoFormats = layout
              ? [layout]
              : name.includes('v210')
                ? ['rgba', 'yuv422p10le']
                : ['rgba']
            for (const format of ['f32le', ...videoFormats])
              inputs.set(format, reference(join(dir, name), start, format))
            const r = await page.evaluate(inspect, { name, start, layout })
            console.log(JSON.stringify(r))
            assert.equal(r.pictures, 6)
            assert.ok(r.frames.every((t, i) => Math.abs(t - start - i / 24) <= 0.000001))
            assert.equal(r.pcm, 12000)
            assert.equal(r.samples, r.pcm)
            assert.ok(r.soundError <= 1e-6 && r.maxTimeError <= 0.000001)
            assert.ok(
              r.peakError <= (raw || r.format === 'I422P10' ? 0 : 1),
              'Full resolution mismatch',
            )
          } catch (e) {
            console.error(name, start, e.message)
            process.exitCode = 1
          }
        }
    } finally {
      await browser.close()
    }
  }
} finally {
  server.closeAllConnections()
  server.close()
}
