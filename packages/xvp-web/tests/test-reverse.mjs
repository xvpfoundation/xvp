import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { join } from 'node:path'
import { corpus } from '../../../lab/shared/generate.mjs'

export async function checkReverse(page, base) {
  const title = base + '/stamped-raw.mp4'
  const paused = (t) =>
    page.waitForFunction(
      (time) => {
        const s = window.player.playback
        return !s.reversing && s.state === 'paused' && Math.abs(s.currentTime - time) < 0.001
      },
      t,
      { timeout: 5000 },
    )
  await page.evaluate(async (url) => {
    const p = window.player
    p.volume = 0
    await p.open(url, { protocol: 'file' })
    p.seek(3.25)
    window.starts = 0
    const start = AudioBufferSourceNode.prototype.start
    AudioBufferSourceNode.prototype.start = function (...args) {
      window.outputClock = this.context
      window.starts++
      return start.apply(this, args)
    }
  }, title)
  await paused(3.25)
  await page.evaluate(() => {
    const p = window.player
    const source = document.querySelector('canvas')
    const ctx = new OffscreenCanvas(100, 50).getContext('2d', { willReadFrequently: true })
    let last = p.playback.presented
    const seen = (window.seen = [])
    const stop = p.subscribe((s) => {
      if (!s.reversing || last === s.presented) return
      last = s.presented
      ctx.drawImage(source, 0, 0, 100, 50)
      const pixels = ctx.getImageData(0, 0, 100, 50).data
      let bits = 0
      for (let i = 0; i < 5; i++) if (pixels[4 * (202 + 5 * i)] > 128) bits |= 1 << i
      seen.push([s.currentTime, bits / 4, performance.now()])
    })
    p.playReverse().then(
      (complete) => {
        window.reverseResult = complete
        stop()
      },
      (error) => {
        window.reverseResult = error.name
        stop()
      },
    )
  })
  await page.waitForFunction(() => window.reverseResult !== undefined, null, { timeout: 15000 })
  const [complete, frames, starts] = await page.evaluate(() => [
    window.reverseResult,
    window.seen,
    window.starts,
  ])
  assert.equal(complete, true)
  const expected = JSON.parse(
    execFileSync(
      'ffprobe',
      [
        '-v',
        'error',
        '-select_streams',
        'v:0',
        '-show_entries',
        'frame=pts_time',
        '-of',
        'json',
        join(corpus().dir, 'mp4-h264-aac.mp4'),
      ],
      { encoding: 'utf8' },
    ),
  )
    .frames.map((f) => Number(f.pts_time))
    .filter((t) => t < 3.25)
    .reverse()
  assert.equal(starts, 0)
  assert.deepEqual(
    frames.map((f) => f[0]),
    expected,
  )
  for (const [i, [, stamp]] of frames.entries())
    assert.equal(stamp, Math.floor((expected.length - 1 - i) / 6) / 4)
  const elapsed = frames.at(-1)[2] - frames[0][2]
  assert.ok(elapsed >= 3100 && elapsed < 4600, 'Reverse traversal took ' + elapsed + ' ms')
  await paused(0)
  await page.evaluate(() => window.player.seek(4))
  await paused(4)
  await page.evaluate(() => {
    window.done = window.player.playReverse()
  })
  await page.waitForFunction(() => window.player.playback.currentTime < 3.7, null, {
    timeout: 4000,
  })
  const stopped = await page.evaluate(async () => {
    const p = window.player
    const pos = p.playback.currentTime
    p.pause()
    if (await window.done) throw Error('Pause ignored')
    return pos
  })
  await paused(stopped)
  await page.click('#play')
  try {
    await page.waitForFunction(
      (time) => window.player.playback.currentTime > time + 0.15 && window.starts > 0,
      stopped,
      { timeout: 4000 },
    )
  } catch (error) {
    const trace = await page
      .evaluate(() => {
        const { state, currentTime, presented, dropped, reversing } = window.player.playback
        const clock = window.outputClock
        return {
          state,
          currentTime,
          presented,
          dropped,
          reversing,
          starts: window.starts,
          audio: clock?.state,
          audioTime: clock?.currentTime,
          hidden: document.hidden,
          ranges: window.player.buffered.slice(0, 8),
        }
      })
      .catch(() => null)
    console.error('Forward after reverse', stopped, JSON.stringify(trace))
    throw error
  }
  await page.evaluate(async () => {
    const p = window.player
    const first = p.playReverse()
    p.seek(1.25)
    if (await first) throw Error('Seek ignored')
  })
  await paused(1.25)
  await page.evaluate(async (url) => {
    const p = window.player
    const again = p.playReverse()
    await p.open(url, { protocol: 'file' })
    if ((await again) || p.playback.reversing || p.playback.currentTime !== 0)
      throw Error('Stale reverse output')
  }, title)
  await page.evaluate(async (url) => {
    const p = window.player
    await p.open(url, { protocol: 'file' })
    p.subtitles.select(p.subtitles.list[0].index)
    p.seek(3.2)
  }, base + '/tracks.mkv')
  await paused(3.2)
  await page.waitForFunction(
    () => window.player.playback.activeCues[0]?.text === 'Second line',
    null,
    { timeout: 5000 },
  )
  const cues = await page.evaluate(async () => {
    const p = window.player
    const values = []
    const stop = p.subscribe((s) => {
      if (!s.reversing || s.state !== 'playing') return
      const text = s.activeCues[0]?.text ?? ''
      if (text !== values.at(-1)) values.push(text)
    })
    try {
      if (!(await p.playReverse())) throw Error('Incomplete caption playback')
      return values
    } finally {
      stop()
    }
  })
  assert.deepEqual(cues, ['Second line', '', 'First line', ''])
  await page.evaluate(async (url) => {
    const p = window.player
    await p.open(url, { protocol: 'file' })
    p.seek(0.92)
    p.playbackRate = 0.5
  }, base + '/variable.mp4')
  await paused(0.92)
  const variable = await page.evaluate(async () => {
    const p = window.player
    const points = []
    let last = p.playback.presented
    const stop = p.subscribe((s) => {
      if (!s.reversing || last === s.presented) return
      last = s.presented
      points.push([s.currentTime, performance.now()])
    })
    try {
      if (!(await p.playReverse())) throw Error('Interrupted variable playback')
      return points
    } finally {
      stop()
    }
  })
  assert.deepEqual(
    variable.map((v) => v[0]),
    [0.68, 0.44, 0.4, 0.24, 0.16, 0.04, 0],
  )
  for (const [time, wall] of variable)
    assert.ok(
      Math.abs(wall - variable[0][1] - (0.68 - time) * 2000) < 90,
      'VFR deadline at ' + time,
    )
  await paused(0)
  await page.evaluate(() => window.player.seek(0.92))
  await paused(0.92)
  await page.evaluate(async () => {
    const p = window.player
    const reverse = p.playReverse()
    const shutdown = p.shutdown()
    if (await reverse) throw Error('Reverse outlived shutdown')
    if ((await shutdown).forcedWorkers) throw Error('Forced reverse worker shutdown')
  })
  console.log(
    'Passed reverse',
    frames.length,
    'pictures in',
    Math.round(elapsed),
    'ms, stamps, silence, pause and replacement',
  )
}
