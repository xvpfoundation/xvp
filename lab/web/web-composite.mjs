// Keep the observer outside the page's main thread. Capture only the local
// synthetic marker test, never a user's desktop or an existing browser.
import { createCanvas, loadImage } from '@napi-rs/canvas'
import { chromium } from 'playwright'
import { execFileSync, spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync, mkdirSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import assert from 'node:assert/strict'
import { instrument } from './probe.mjs'
import { observeTones } from './tone-counter.mjs'
import { processCosts } from './web-output-report.mjs'
import { prepareWorkerOutput } from './web-worker-output.mjs'
import { serve } from '../shared/server.mjs'

const [label, ...selection] = process.argv.slice(2)
assert.match(label ?? '', /^[a-z0-9-]{1,60}$/)
const plan = [
  ['managed', 0],
  ['browser', 0],
  ['native', 0],
  ['native', 450],
  ['browser', 450],
  ['managed', 450],
  ['managed', 650],
  ['browser', 650],
  ['native', 650],
]
const hd = selection[0] === '--worker-hd'
if (hd) assert.equal(process.platform, 'darwin', 'Native process accounting requires macOS')
const viewport = hd ? { width: 1920, height: 1080 } : { width: 320, height: 180 }
if (hd || selection[0] === '--worker') {
  selection.shift()
  plan.splice(
    0,
    plan.length,
    ['page', 0],
    ['worker', 0],
    ['worker', 450],
    ['page', 450],
    ['page', 650],
    ['worker', 650],
    ['worker', 650, 6],
    ['worker', 650, 14],
    ['worker', 650, 24],
  )
}
const filter = selection.map((s) => Number(s))
assert.ok(filter.every((n) => Number.isInteger(n) && n >= 1 && n <= plan.length))
const directory = '.lab/composite-' + label
mkdirSync(directory)
const duration = 12
const sha = (path) => createHash('sha256').update(readFileSync(path)).digest('hex')
const assets = ['index.js', ...readdirSync('dist-web/assets').map((s) => 'assets/' + s)]
const extraFiles = assets.map((s) => ['/bench/' + s, 'dist-web/' + s])
const build = Object.fromEntries(assets.map((s) => [s, sha('dist-web/' + s)]))
const installed = (_, res) =>
  res
    .writeHead(200, { 'Content-Type': 'text/html' })
    .end(
      '<!doctype html><style>body{margin:0;background:black}main,video{display:block;width:100vw;height:100vh}</style><main></main><input type=file hidden>',
    )
async function prepare(kind) {
  const stage = document.querySelector('main')
  const file = document.querySelector('input').files[0]
  if (kind === 'native') {
    const video = document.createElement('video')
    stage.append(video)
    const ready = new Promise((resolve, reject) => {
      video.onloadeddata = resolve
      video.onerror = () => reject(Error('Failed native open'))
    })
    video.src = URL.createObjectURL(file)
    await ready
  } else {
    const { createPlayer } = await import('/bench/index.js')
    window.player = await createPlayer(stage)
    await window.player.open(file, { protocol: 'file', output: kind })
  }
  const video = document.querySelector('video')
  if (!!video !== (kind !== 'managed')) throw Error('Incorrect output')
  if (video) {
    // Establish the audio path before the first sample. Never start the
    // element until the audio worklet is ready.
    window.meter = window.prepareMeter(video)
  }
  await window.meter.context.resume()
}
async function run(stallMs) {
  const audio = window.meter.context
  const trial = window.outputTrial
  const p = window.player
  const v = document.querySelector('video')
  const target = v ?? document.querySelector('canvas')
  const ctx = document.createElement('canvas').getContext('2d', { willReadFrequently: true })
  const time = () => performance.timeOrigin + performance.now()
  const clock = [],
    flashes = []
  let bright = false,
    stall
  const sample = () => clock.push([time(), audio.currentTime * 1000])
  sample()
  if (trial) trial.start()
  else if (p) p.play()
  else await v.play()
  for (;;) {
    await new Promise(requestAnimationFrame)
    sample()
    if (time() - clock[0][0] > 20000 || p?.playback.state === 'error')
      throw Error('Marker playback timed out')
    ctx.drawImage(target, 0, 0, 16, 9)
    const white = ctx.getImageData(8, 4, 1, 1).data[0] > 128
    if (white && !bright) flashes.push(audio.currentTime * 1000)
    bright = white
    const position = trial ? trial.position() : p ? p.playback.currentTime : v.currentTime
    if (stallMs && !stall && position >= 2.18) {
      sample()
      const start = time()
      while (time() - start < stallMs) {
        /* deliberate main-thread interruption */
      }
      sample()
      stall = [start, time(), position]
    }
    if (trial ? position >= 12 : v ? v.ended : p.playback.state === 'ended') break
  }
  if (stallMs && !stall) throw Error('Control did not run')
  const pcm = await window.finishTones()
  const output = await trial?.finish()
  const drops = output
    ? output.records.filter((r) => r[3]).length
    : p
      ? p.playback.dropped
      : v.getVideoPlaybackQuality().droppedVideoFrames
  return {
    clock,
    flashes,
    stall,
    pcm,
    drops,
    output,
    decoder: trial ? 'decodeFile' : (p?.playback.decoder ?? 'native'),
  }
}
async function capture(browser, base, kind, delay, capacity) {
  const page = await browser.newPage({ viewport })
  const session = await page.context().newCDPSession(page)
  const errors = []
  page.on('pageerror', (e) => errors.push(e.message))
  await page.addInitScript(instrument)
  await page.goto(base + '/installed')
  await page.locator('input').setInputFiles(clip)
  if (kind === 'page' || kind === 'worker')
    await page.evaluate(prepareWorkerOutput, {
      offThread: kind === 'worker',
      capacity,
      ...viewport,
    })
  else await page.evaluate(prepare, kind)
  await observeTones(page)
  const frames = []
  session.on('Page.screencastFrame', ({ data, metadata, sessionId }) => {
    void session.send('Page.screencastFrameAck', { sessionId }).catch((e) => errors.push(e.message))
    if (frames.length >= 1500 || data.length > 50000) {
      errors.push('Unexpected capture volume')
      return
    }
    frames.push({ time: metadata.timestamp * 1000, data })
  })
  await session.send('Page.startScreencast', {
    format: 'png',
    maxWidth: 160,
    maxHeight: 90,
    everyNthFrame: 1,
  })
  const costs = []
  const host = hd ? await browser.newBrowserCDPSession() : undefined
  const sample = async (phase) => {
    if (!host) return
    const at = performance.now()
    const { processInfo } = await host.send('SystemInfo.getProcessInfo')
    const processes = processInfo.filter((row) => row.id > 0)
    const usage = JSON.parse(
      execFileSync(
        sampler,
        processes.map((row) => String(row.id)),
        { encoding: 'utf8', timeout: 1500 },
      ),
    )
    costs.push({ phase, at, processes, usage, end: performance.now() })
  }
  await sample('ready')
  let pending
  const timer = hd
    ? setInterval(() => {
        if (!pending)
          pending = sample('running')
            .catch((e) => errors.push(e.message))
            .finally(() => {
              pending = undefined
            })
      }, 1000)
    : undefined
  let result
  try {
    result = await page.evaluate(run, delay)
  } finally {
    clearInterval(timer)
    await pending
  }
  await sample('end')
  await session.send('Page.stopScreencast')
  await page.evaluate(async () => {
    if (window.outputTrial) await window.outputTrial.shutdown()
    else if (window.player) await window.player.shutdown()
    else URL.revokeObjectURL(document.querySelector('video').src)
  })
  await sample('disposed')
  const samples = []
  const ctx = createCanvas(1, 1).getContext('2d')
  for (const { data, time } of frames) {
    const image = await loadImage(Buffer.from(data, 'base64'))
    ctx.drawImage(image, 0, 0, 1, 1)
    samples.push([time, ctx.getImageData(0, 0, 1, 1).data[0]])
  }
  return { ...result, samples, errors, costs: hd ? costs : undefined }
}
function score(pcm, video) {
  const result = spawnSync('sh', ['script/lab.sh', 'sync-check', String(duration), '0'], {
    input: JSON.stringify({ ...pcm, video }),
    encoding: 'utf8',
  })
  return { passed: result.status === 0, output: (result.stdout + result.stderr).trim() }
}
assert.equal(build['assets/xvp_bg.wasm'], sha('packages/xvp-web/generated/xvp_bg.wasm'))
const root = mkdtempSync(join(tmpdir(), 'xvp-swap-'))
const mediaDir = join(root, 'clip')
const clip = join(mediaDir, 'sync.mp4')
const sampler = join(root, 'usage')
let server
try {
  if (hd) {
    execFileSync('clang', [
      '-O2',
      '-Wall',
      '-Wextra',
      '-Werror',
      'lab/web/browser-usage.c',
      '-o',
      sampler,
    ])
    execFileSync('sh', ['script/lab.sh', 'sync-hd-clip', mediaDir])
  } else execFileSync('sh', ['script/lab.sh', 'sync-clip', mediaDir, String(duration)])
  const lab = await serve(0, { mediaOnly: true, extraFiles, installed })
  server = lab.server
  for (const [index, [kind, delay, limit]] of plan.entries()) {
    if (filter.length && !filter.includes(index + 1)) continue
    const browser = await chromium.launch({ args: ['--enable-gpu', '--mute-audio'] })
    const capacity = kind === 'page' || kind === 'worker' ? (limit ?? 30) : undefined
    const report = { kind, delay, capacity, version: browser.version(), fixture: sha(clip), build }
    try {
      const result = (report.result = await capture(browser, lab.base, kind, delay, capacity))
      assert.deepEqual(result.errors, [])
      if (hd) {
        report.cost = processCosts(result.costs)
        assert.ok(report.cost.samples >= 12)
      }
      const { samples, clock, flashes, pcm, drops, stall } = result
      const offsets = clock.map(([wall, audio]) => wall - audio).sort((a, b) => a - b)
      const origin = offsets[Math.floor(offsets.length / 2)]
      const spread = offsets.at(-1) - offsets[0]
      const video = []
      let last = 0,
        bright = false
      for (const [wall, level] of samples) {
        assert.ok(Number.isFinite(wall) && wall >= last)
        last = wall
        if (level > 128 && !bright) video.push(wall - origin)
        bright = level > 128
      }
      const composite = score(pcm, video)
      const main = score(pcm, flashes)
      const during = stall
        ? samples.filter(([wall]) => wall >= stall[0] && wall <= stall[1]).length
        : 0
      Object.assign(report, { spread, origin, video, composite, main, during })
      console.log(
        kind,
        delay,
        'samples',
        samples.length,
        'during',
        during,
        'spread',
        spread.toFixed(2),
        'drops',
        drops,
        'PCM',
        pcm.audio.length,
        'main',
        flashes.length,
        'swap',
        video.length,
      )
      console.log('swap', composite.output, 'main', main.output)
      // Preserve the original page gate even when swaps continued during
      // the block. Reject an uncertain mapping across the two clocks.
      report.passed = main.passed && composite.passed && drops === 0 && spread <= 20
      if (!report.passed) process.exitCode = 1
    } catch (error) {
      report.passed = false
      report.error = error.message
      console.error(kind, delay, error.message)
      process.exitCode = 1
    } finally {
      await browser.close()
      writeFileSync(join(directory, String(index + 1) + '.json'), JSON.stringify(report) + '\n', {
        flag: 'wx',
      })
    }
  }
} finally {
  server?.closeAllConnections()
  server?.close()
  rmSync(root, { recursive: true, force: true })
}
