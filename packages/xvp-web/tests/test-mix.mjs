import { execFileSync } from 'node:child_process'
import { installMeters, spatialTones } from './tone-probe.js'

async function metersAndFiles(page) {
  await page.evaluate(installMeters)
}

export async function checkMix(page, base) {
  await metersAndFiles(page)
  await page.evaluate(async () => {
    const p = window.player
    await p.open(window.wave(6), { protocol: 'file' })
    p.sound.setMix({ left: [0, 0, 1, 0, 0, 0], right: [0, 0, 0, 0, 0, 1] })
  })
  await page.click('#play')
  await page.waitForFunction(() => window.player.playback.currentTime > 0.15, null, {
    timeout: 5000,
  })
  await page.evaluate(async () => {
    const p = window.player
    const signal = window.signal
    await signal('route', [0, 0, 1, 0, 0, 0], [0, 0, 0, 0, 0, 1])
    const left = [0.5, 0, 0.25, 0, 0.25, 0]
    const right = [0, 0.5, 0.25, 0, 0, 0.25]
    p.sound.setMix({ left, right })
    for (const invalid of [
      () => p.sound.setMix({ left: [1, 0], right }),
      () => p.sound.setMix({ left, right: [1, -1, 0, 0, 0, 0] }),
      () => p.sound.setMix({ left: [0, 0, 0, NaN, 0, 0], right }),
      () => p.sound.setLevel({ peak: 0, gainDb: 6 }),
      () => p.sound.setLevel({ peak: 1, gainDb: Infinity }),
    ]) {
      let refused = false
      try {
        invalid()
      } catch (e) {
        refused = e instanceof RangeError
      }
      if (!refused) throw Error('Invalid input accepted')
    }
    await signal('downmix', left, right)
    const scaled = (factor) => [left, right].map((row) => row.map((x) => factor * x))
    p.sound.setLevel({ peak: 0.25, gainDb: -6.0206 })
    await signal('track gain', ...scaled(0.5))
    p.sound.setLevel({ peak: 0.25, integratedLufs: -24, targetLufs: -18 })
    await signal('target', ...scaled(10 ** 0.3))
    if (p.sound.setLevel({ peak: 0.8, gainDb: 9 }) !== 1.25) throw Error('Peak ignored')
    await signal('peak', ...scaled(1.25))
    p.pause()
    await p.open(window.wave(2), { protocol: 'file' })
  })
  await page.click('#play')
  await page.waitForFunction(() => window.player.playback.currentTime > 0.15, null, {
    timeout: 5000,
  })
  await page.evaluate(async () => {
    const p = window.player
    await window.signal('replace', [1, 0], [0, 1])
    p.sound.setMix({ left: [0, 1], right: [1, 0] })
    await window.signal('swap', [0, 1], [1, 0])
    p.sound.setMix(null)
    await window.signal('bypass', [1, 0], [0, 1])
    p.pause()
  })
  await page.evaluate(async (url) => {
    const p = window.player
    await p.open(url, { protocol: 'file' })
    p.sound.setMix({ left: [1], right: [0] })
    p.sound.setLevel({ peak: 0.2, gainDb: -6.0206 })
  }, base + '/tracks.mkv')
  await page.click('#play')
  await page.waitForFunction(() => window.player.playback.currentTime > 0.15, null, {
    timeout: 5000,
  })
  await page.evaluate(async () => {
    const p = window.player
    await window.signal('first track', [0.25], [0], () => 330)
    await p.tracks.select('audio', p.tracks.list.find((t) => !t.selected).index)
  })
  await page.waitForFunction(() => window.player.playback.state === 'playing', null, {
    timeout: 5000,
  })
  await page.evaluate(async () => {
    await window.signal('second track', [0.5], [0.5], () => 660)
    window.player.pause()
  })
  console.log('Passed six-channel routing, stereo downmix, measured levels and track replacement')
}

export async function checkSilence(page) {
  await metersAndFiles(page)
  const paused = () =>
    page.waitForFunction(() => window.player.playback.state === 'paused', null, { timeout: 5000 })
  await page.evaluate(async () => {
    const p = window.player
    await p.open(window.wave(2, [3, 1.5]), { protocol: 'file' })
    for (const settings of [{ minimum: 0.1 }, { thresholdDb: -2 }, { minimum: NaN }]) {
      let rejected = false
      try {
        await p.sound.skipSilence(settings)
      } catch {
        rejected = true
      }
      if (!rejected) throw Error('Invalid settings accepted')
    }
    const blocked = p.sound.skipSilence().then(
      () => false,
      (e) => e.name === 'AbortError',
    )
    p.setLoop({ start: 0, end: 1 })
    if (!(await blocked)) throw Error('Scan escaped new loop')
    p.setLoop(null)
    if (await p.sound.skipSilence({ minimum: 2 })) throw Error('Short gap accepted')
    if (p.playback.currentTime !== 0) throw Error('Unexpected seek')
    if (!(await p.sound.skipSilence())) throw Error('Missed silent passage')
  })
  await paused()
  await page.evaluate(() => {
    const time = window.player.playback.currentTime
    if (Math.abs(time - 1.42) > 0.00005)
      throw Error('Expected the earlier channel minus preroll, got ' + time)
  })
  await page.click('#play')
  await page.waitForFunction(() => window.player.playback.currentTime > 1.6, null, {
    timeout: 4000,
  })
  await page.evaluate(async () => {
    await window.signal('after silence', [0, 0], [0, 1])
    const p = window.player
    p.pause()
    if (await p.sound.skipSilence()) throw Error('Skipped audible channel')
    p.seek(0)
  })
  await paused()
  await page.click('#play')
  await page.waitForFunction(() => window.player.playback.currentTime > 0.1, null, {
    timeout: 4000,
  })
  await page.evaluate(async () => {
    if (!(await window.player.sound.skipSilence())) throw Error('Missed playing gap')
  })
  await page.waitForFunction(
    () => window.player.playback.currentTime > 1.6 && window.player.playback.state === 'playing',
    null,
    { timeout: 4000 },
  )
  await page.evaluate(async () => {
    await window.signal('still playing', [0, 0], [0, 1])
    const p = window.player
    p.pause()
    await p.open(window.wave(2, [6, 6]), { protocol: 'file' })
    if (await p.sound.skipSilence()) throw Error('Skipped to unobserved sound')
    const controller = new AbortController()
    const rejected = async (job) => {
      try {
        await job
      } catch (error) {
        if (error.name === 'AbortError') return
        throw error
      }
      throw Error('Expected cancellation')
    }
    const job = rejected(p.sound.skipSilence({ signal: controller.signal }))
    controller.abort()
    await job
    const newer = rejected(p.sound.skipSilence())
    p.seek(2.5)
    await newer
  })
  await paused()
  await page.evaluate(async () => {
    const p = window.player
    if (Math.abs(p.playback.currentTime - 2.5) > 0.001) throw Error('Stale audio scan')
    const pending = p.sound.skipSilence().then(
      () => false,
      (e) => e.name === 'AbortError',
    )
    await p.open(window.wave(2), { protocol: 'file' })
    if (!(await pending) || p.playback.currentTime !== 0) throw Error('Seek crossed replacement')
  })
  console.log(
    'Passed silence scan, earlier channel, paused and playing PCM, cancellation and replacement',
  )
}

export async function checkPitch(page, base) {
  await metersAndFiles(page)
  const wait = (expected) =>
    page.waitForFunction((state) => window.player.playback.state === state, expected, {
      timeout: 5000,
    })
  const measure = async (label, ratio) => {
    await wait('playing')
    await page.evaluate(
      async ({ label: name, ratio: transpose }) => {
        const p = window.player
        const start = p.playback.currentTime
        await window.signal(name, [1, 0], [0, 1], (i) => 375 * (i + 1) * transpose)
        if (p.playback.currentTime - start < 0.1) throw Error('Frozen media clock')
      },
      { label, ratio },
    )
  }
  await page.evaluate(async () => {
    const p = window.player
    await p.open(window.wave(6), { protocol: 'file' })
    p.sound.setPitch(1)
    await p.open(window.wave(2), { protocol: 'file' })
    p.playbackRate = 1.5
    for (const bad of [Infinity, NaN, -13, 13]) {
      try {
        p.sound.setPitch(bad)
        throw Error('Invalid pitch accepted')
      } catch (e) {
        if (!(e instanceof RangeError)) throw e
      }
    }
  })
  await wait('paused')
  await page.click('#play')
  await measure('preserve', 1)
  await page.evaluate(() => window.player.sound.setPitch(7))
  await measure('transpose', 2 ** (7 / 12))
  await page.evaluate(() => {
    const p = window.player
    p.playbackRate = 0.75
    p.pause()
    p.sound.setPitch(-12)
    p.seek(3.125)
  })
  await wait('paused')
  await page.evaluate(() => {
    const p = window.player
    if (Math.abs(p.playback.currentTime - 3.125) > 0.00005) throw Error('Seek lost')
  })
  await page.click('#play')
  await measure('seek', 0.5)
  await page.evaluate(() => (window.player.playbackRate = 1.25))
  await measure('change speed', 0.5)
  await page.evaluate(() => window.player.sound.setPitch(null))
  await measure('linked', 1.25)
  await page.evaluate(async () => {
    const p = window.player
    p.sound.setPitch(12)
    await p.open(window.wave(2), { protocol: 'file' })
    p.playbackRate = 1
  })
  await page.click('#play')
  await measure('replace', 1)
  await page.evaluate(async (url) => {
    const p = window.player
    await p.open(url, { protocol: 'file' })
    p.sound.setPitch(12)
  }, base + '/tracks.mkv')
  await wait('paused')
  await page.click('#play')
  await wait('playing')
  await page.evaluate(async () => {
    await window.signal('octave', [0.5], [0.5], () => 660)
    window.player.pause()
  })
  console.log('Passed independent pitch, preservation, seek, rate, cancellation and reset')
}

export async function checkSpatial(page) {
  await metersAndFiles(page)
  await page.evaluate(() => window.player.open(window.wave(6), { protocol: 'file' }))
  await page.click('#play')
  await page.waitForFunction(() => window.player.playback.currentTime > 0.15, null, {
    timeout: 5000,
  })
  await page.evaluate(spatialTones)
  await page.evaluate(async () => {
    const p = window.player
    p.sound.setSpatial({ objects: [{ channel: 4, x: 1, y: 0, z: 0, gain: 1 }] })
    p.pause()
    await p.open(window.wave(2), { protocol: 'file' })
  })
  await page.click('#play')
  await page.waitForFunction(() => window.player.playback.currentTime > 0.15, null, {
    timeout: 5000,
  })
  await page.evaluate(async () => {
    const p = window.player
    await window.signal('reset', [1, 0], [0, 1])
    p.sound.setSpatial({ objects: [{ channel: 1, x: -1, y: 0, z: 0, gain: 1 }] })
    await window.signal('second left', [0, 1], [0, 0])
    p.sound.setSpatial(null)
    await window.signal('bypass', [1, 0], [0, 1])
    p.pause()
  })
  console.log('Passed spatial object positions, edits, distance, HRTF, matrix and reset')
}

export async function checkDynamics(page) {
  await metersAndFiles(page)
  const playing = (time) =>
    page.waitForFunction(
      (t) => window.player.playback.state === 'playing' && window.player.playback.currentTime > t,
      time,
      { timeout: 5000 },
    )
  await page.evaluate(async () => {
    const p = window.player
    // 375 Hz common dialogue and 750 Hz with opposite polarity in each ear.
    const bytes = await window.wave(2).arrayBuffer()
    const pcm = new Int16Array(bytes, 44)
    for (let i = 0; i < pcm.length; i += 2) {
      const mid = pcm[i] / 2,
        side = pcm[i + 1] / 2
      pcm[i] = Math.round(mid + side)
      pcm[i + 1] = Math.round(mid - side)
    }
    await p.open(new File([bytes], 'center.wav', { type: 'audio/wav' }), { protocol: 'file' })
  })
  await page.click('#play')
  await playing(0.15)
  await page.evaluate(async () => {
    const p = window.player
    await window.signal('unmixed', [0.5, 0.5], [0.5, 0.5])
    p.sound.setDialogueBoost(20 * Math.log10(2))
    for (const invalid of [-1, 13, NaN, Infinity, '6']) {
      try {
        p.sound.setDialogueBoost(invalid)
      } catch (e) {
        if (e instanceof RangeError) continue
        throw e
      }
      throw Error('Invalid dialogue boost accepted')
    }
    await window.signal('preserve mid halve side', [0.5, 0.25], [0.5, 0.25])
    p.sound.setDialogueBoost(null)
    await window.signal('restore width', [0.5, 0.5], [0.5, 0.5])
    p.pause()
    // 0.25 amplitude left, 0.03125 right. The quiet ear must follow the
    // louder ear while both play, then recover during a left-channel gap.
    const bytes = await window.wave(2).arrayBuffer()
    const pcm = new Int16Array(bytes, 44)
    for (let i = 0; i < pcm.length; i += 2) {
      if (i >= 2 * 2 * 48000) pcm[i] = 0
      pcm[i + 1] = Math.round(pcm[i + 1] / 8)
    }
    await p.open(new File([bytes], 'linked.wav', { type: 'audio/wav' }), { protocol: 'file' })
    const curve = { thresholdDb: 20 * Math.log10(0.0625), ratio: 2, releaseMs: 50 }
    for (const invalid of [
      { thresholdDb: 1 },
      { thresholdDb: -61 },
      { ratio: 0 },
      { ratio: NaN },
      { releaseMs: Infinity },
      { releaseMs: 19 },
      { ratio: '2' },
    ]) {
      try {
        p.sound.setDynamicRange({ ...curve, ...invalid })
      } catch (e) {
        if (e instanceof RangeError) continue
        throw e
      }
      throw Error('Invalid curve accepted')
    }
    p.sound.setDynamicRange(curve)
    curve.ratio = 1
  })
  await page.waitForFunction(() => window.player.playback.state === 'paused', null, {
    timeout: 5000,
  })
  await page.click('#play')
  await playing(0.2)
  await page.evaluate(() => window.signal('linked peak', [0.5, 0], [0, 0.0625]))
  await playing(2.4)
  await page.evaluate(async () => {
    await window.signal('released', [0, 0], [0, 0.125])
    window.player.seek(0.375)
  })
  await playing(0.6)
  await page.evaluate(async () => {
    await window.signal('linked after seek', [0.5, 0], [0, 0.0625])
    window.player.sound.setDynamicRange(null)
  })
  await playing(1)
  await page.evaluate(async () => {
    const p = window.player
    await window.signal('bypass after play', [1, 0], [0, 0.125])
    p.sound.setDynamicRange({ thresholdDb: -30, ratio: 4, releaseMs: 500 })
    p.sound.setDialogueBoost(12)
    await p.open(window.wave(2), { protocol: 'file' })
  })
  await page.click('#play')
  await playing(0.15)
  await page.evaluate(async () => {
    const p = window.player
    await window.signal('new source', [1, 0], [0, 1])
    p.pause()
    await p.open(window.wave(1), { protocol: 'file' })
    let rejected = false
    try {
      p.sound.setDialogueBoost(3)
    } catch {
      rejected = true
    }
    if (!rejected) throw Error('Mono accepted as stereo')
    await p.open(window.wave(6), { protocol: 'file', software: true })
    p.sound.setMix({ left: [0, 0, 1, 0, 0, 0], right: [0, 0, 0, 0, 0, 1] })
    p.sound.setDynamicRange({ thresholdDb: 20 * Math.log10(0.0625), ratio: 2, releaseMs: 50 })
  })
  await page.waitForFunction(() => window.player.playback.state === 'paused', null, {
    timeout: 5000,
  })
  await page.click('#play')
  await playing(0.15)
  await page.evaluate(async () => {
    await window.signal('six channel compression', [0, 0, 0.5, 0, 0, 0], [0, 0, 0, 0, 0, 0.5])
    window.player.pause()
  })
  const aac = execFileSync('ffmpeg', [
    '-v',
    'error',
    '-f',
    'lavfi',
    '-i',
    'aevalsrc=0.25*sin(2*PI*375*t)|0.03125*sin(2*PI*750*t):s=48000:d=3',
    '-c:a',
    'aac',
    '-b:a',
    '256k',
    '-movflags',
    'empty_moov+frag_keyframe',
    '-f',
    'mp4',
    '-',
  ])
  await page.evaluate(async (data) => {
    const p = window.player
    await p.open(new File([data], 'tone.m4a', { type: 'audio/mp4' }), { protocol: 'file' })
    p.sound.setDynamicRange({ thresholdDb: 20 * Math.log10(0.0625), ratio: 2, releaseMs: 50 })
  }, new Uint8Array(aac))
  await page.waitForFunction(() => window.player.playback.state === 'paused', null, {
    timeout: 5000,
  })
  await page.click('#play')
  await playing(0.4)
  const decoder = await page.evaluate(async () => {
    await window.signal('AAC linked compression', [0.5, 0], [0, 0.0625])
    window.player.pause()
    return window.player.playback.decoder
  })
  console.log('Passed six-channel software and stereo AAC compression', decoder)
  console.log(
    'Passed centered dialogue, side attenuation, linked peaks, release, seek, bypass and source reset',
  )
}
