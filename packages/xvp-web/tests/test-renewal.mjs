// A browser decoder can fail while the media is fine, or at one damaged place. While
// FFmpeg is off there is no other decoder, so a new one has to go on.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

const LENGTH = 12
const run = (tool, options, cwd) =>
  execFileSync(tool, ['-v', 'error', ...options], { cwd, stdio: ['ignore', 'pipe', 'inherit'] })

/** The bytes of a track's packets: position, size, seconds and whether it is a key. */
function packets(path, track) {
  const entries = 'packet=pos,size,pts_time,flags'
  const list = run('ffprobe', [
    '-select_streams',
    track,
    '-show_entries',
    entries,
    '-of',
    'json',
    path,
  ])
  return JSON.parse(list).packets.map(({ pos, size, pts_time, flags }) => [
    ...[pos, size, pts_time].map(Number),
    flags.startsWith('K'),
  ])
}

/** Films that turn red, green and blue, each for a second, with a tone at 1 kHz. Some
 * are damaged after five seconds, and some begin their groups of pictures openly. */
export function renewalFiles() {
  const dir = mkdtempSync(join(tmpdir(), 'xvp-renewal-'))
  const files = new Map()
  try {
    const colors = ['red', 'lime', 'blue'].map((name, i) => `color=${name}:320x180:25:1[c${i}]`)
    const graph = [
      ...colors,
      `[c0][c1][c2]concat=3,loop=-1:75,trim=duration=${LENGTH}[film]`,
      `testsrc2=160x180:25:${LENGTH}[noise]`,
      '[film][noise]overlay=160:0,format=yuv420p',
    ].join(';')
    const tone = `sine=1000:sample_rate=48000:duration=${LENGTH}`
    const make = (name, ...codecs) => {
      const input = ['-nostdin', '-f', 'lavfi', '-i', graph, '-f', 'lavfi', '-i', tone]
      run('ffmpeg', [...input, ...codecs, name], dir)
      files.set(name, readFileSync(join(dir, name)))
    }
    const x264 = ['-c:v', 'libx264', '-preset', 'ultrafast', '-bf', '2', '-c:a', 'aac']
    const open = 'keyint=25:min-keyint=25:open-gop=1'
    make('sound.mp4', ...x264, '-g', '50')
    make('open-h264.mp4', ...x264, '-x264-params', open)
    const x265 = ['-c:v', 'libx265', '-preset', 'fast', '-tag:v', 'hvc1', '-c:a', 'aac']
    make('open-hevc.mp4', ...x265, '-x265-params', `log-level=error:bframes=3:${open}`)
    const whole = files.get('sound.mp4')
    const damage = (name, track, choose) => {
      const bytes = Buffer.from(whole)
      const later = packets(join(dir, 'sound.mp4'), track).filter(([, , time]) => time >= 5)
      // A length in front of each picture says where the next part begins. Leave it.
      const head = track === 'v' ? 4 : 0
      for (const [pos, size] of choose(later))
        for (let at = pos + head; at < pos + size; at++) bytes[at] = (at * 197) % 251
      files.set(name, bytes)
    }
    damage('one-picture.mp4', 'v', (all) => all.slice(3, 4))
    damage('key-picture.mp4', 'v', (all) => all.filter(([, , , key]) => key).slice(0, 1))
    damage('some-sound.mp4', 'a', (all) => all.slice(3, 9))
    damage('no-end.mp4', 'v', (all) => all.slice(125))
    damage('no-picture.mp4', 'v', () => packets(join(dir, 'sound.mp4'), 'v'))
  } finally {
    rmSync(dir, { recursive: true })
  }
  return files
}

/** Runs in the page before the application, to take decoders away from it. */
export function decoderThief() {
  const active = {}
  window.decodersMade = { video: 0, audio: 0 }
  for (const [kind, name] of [
    ['video', 'VideoDecoder'],
    ['audio', 'AudioDecoder'],
  ])
    window[name] = class extends window[name] {
      constructor(init) {
        super(init)
        active[kind] = { decoder: this, error: init.error }
        window.decodersMade[kind]++
      }
    }
  window.loseDecoder = (kind, reason) => {
    const { decoder, error } = active[kind]
    if (decoder.state !== 'configured') return false
    decoder.close()
    error(new DOMException('The test took this decoder away.', reason))
    return true
  }
  /** Whether the picture on the canvas is the one for the current time. */
  window.inTime = () => {
    const color = window.color(document.querySelector('#stage canvas'))
    const { currentTime } = window.player.playback
    // The canvas can be a picture ahead of or behind the clock.
    return [-0.06, 0, 0.06].some(
      (off) => ['red', 'green', 'blue'][Math.floor(currentTime + off) % 3] === color,
    )
  }
  /** Play up to a time, and tell what was missing on the way. */
  window.playThrough = async (to) => {
    const p = window.player
    const seen = { wrong: 0, quiet: 0, samples: 0 }
    const limit = performance.now() + 15000
    await p.play()
    while (p.playback.currentTime < to && p.playback.state !== 'ended') {
      const { state, message } = p.playback
      if (state === 'error') throw Error(message)
      if (performance.now() > limit) throw Error('Stuck in ' + state)
      await new Promise((resolve) => setTimeout(resolve, 20))
      seen.samples++
      if (!window.inTime()) seen.wrong++
      if (Math.abs((window.pitch() ?? 0) - 1000) > 60) seen.quiet++
    }
    return { ...seen, message: p.playback.message, decoder: p.playback.decoder }
  }
}

/** Every check opens its film while FFmpeg is off. */
export async function checkRenewal(page) {
  const open = (name) =>
    page.evaluate(async (file) => window.player.open(await window.fetchFile(file)), name)
  const through = (to) => page.evaluate((time) => window.playThrough(time), to)
  const seek = (time) =>
    page.evaluate(async (target) => {
      const p = window.player
      p.pause()
      p.seek(target)
      const limit = performance.now() + 5000
      while (p.playback.state !== 'paused' || Math.abs(p.playback.currentTime - target) > 0.05) {
        if (p.playback.state === 'error') throw Error(p.playback.message)
        if (performance.now() > limit) throw Error('No picture at ' + target)
        await new Promise(requestAnimationFrame)
      }
      await new Promise((resolve) => setTimeout(resolve, 50))
      return window.inTime()
    }, time)

  await open('sound.mp4')
  await through(0.5)
  for (const [kind, reason] of [
    ['video', 'EncodingError'],
    ['audio', 'EncodingError'],
    ['video', 'QuotaExceededError'],
    ['audio', 'QuotaExceededError'],
    ['video', 'EncodingError'],
  ]) {
    const { lost, time } = await page.evaluate(
      ([track, name]) => ({
        lost: window.loseDecoder(track, name),
        time: window.player.playback.currentTime,
      }),
      [kind, reason],
    )
    assert.ok(lost, 'No ' + kind + ' decoder to lose')
    const seen = await through(time + 0.8)
    assert.equal(seen.message, '', kind)
    assert.equal(seen.decoder, 'WebCodecs', kind)
    assert.ok(seen.wrong < 10 && seen.quiet < 10, JSON.stringify([kind, reason, seen]))
  }
  // A page in the background loses its decoder more than once while it is paused. It
  // does not take a new one until it needs one.
  assert.ok(await seek(6.5))
  const made = await page.evaluate(async () => {
    const before = window.decodersMade.video
    for (let i = 0; i < 12; i++) {
      window.loseDecoder('video', 'QuotaExceededError')
      await new Promise((resolve) => setTimeout(resolve, 30))
    }
    return window.decodersMade.video - before
  })
  assert.ok(made <= 1, made + ' decoders for a paused player')
  const resumed = await through(7.6)
  assert.ok(resumed.wrong < 10 && resumed.quiet < 10, JSON.stringify(resumed))

  // The pictures come back with the next independent one, two seconds later at most.
  for (const [name, wrong, quiet] of [
    ['one-picture.mp4', 80, 10],
    ['key-picture.mp4', 160, 10],
    ['some-sound.mp4', 5, 40],
  ]) {
    await open(name)
    assert.ok(await seek(4.6), name)
    const seen = await through(8.5)
    assert.equal(seen.message, '', name)
    assert.ok(seen.wrong < wrong && seen.quiet < quiet, JSON.stringify([name, seen]))
    const after = await through(9.5)
    assert.ok(after.wrong < 5 && after.quiet < 5, JSON.stringify([name, after]))
    // To seek into the damage must not end it either.
    await seek(5.6)
    await through(6.5)
  }
  await open('no-end.mp4')
  await seek(9.5)
  await through(LENGTH)
  // The clock can be there a moment before the player says so.
  await page.waitForFunction(() => window.player.playback.state === 'ended', null, {
    timeout: 1000,
  })

  // Firefox has no HEVC on every system.
  const hevc = await page.evaluate(
    async () => (await VideoDecoder.isConfigSupported({ codec: 'hvc1.1.6.L93.B0' })).supported,
  )
  for (const name of hevc ? ['open-h264.mp4', 'open-hevc.mp4'] : ['open-h264.mp4']) {
    await open(name)
    for (const time of [5.5, 3.02, 9.4, 0.5, 7.5]) assert.ok(await seek(time), `${name} at ${time}`)
    const seen = await through(8.6)
    assert.equal(seen.decoder, 'WebCodecs')
    assert.ok(seen.wrong < 5 && seen.quiet < 10, JSON.stringify([name, seen]))
    const image = await page.evaluate(async () => {
      const picture = await createImageBitmap(await window.player.thumbnail(4.5, 160))
      return window.color(picture)
    })
    assert.equal(image, 'green', name)
  }

  // Nothing helps a film without a single picture. It has to say so soon.
  await open('sound.mp4')
  const start = Date.now()
  const failure = await page.evaluate(async () => {
    const file = await window.fetchFile('no-picture.mp4')
    return window.refusal(() => window.player.open(file))
  })
  assert.equal(failure.message, 'This file needs FFmpeg, which is turned off.')
  assert.ok(Date.now() - start < 6000)
  console.log('Passed lost decoders, damaged media and open groups of pictures without FFmpeg')
}
