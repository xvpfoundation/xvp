import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { corpus } from '../../../lab/shared/generate.mjs'
import { installMeters } from './tone-probe.js'

// Keep the five-bit time stamp on each view. Different geometry and GOPs
// catch stale configurations even when the stream indexes change correctly.
export function angleFixture() {
  const root = mkdtempSync(join(tmpdir(), 'xvp-angles-'))
  try {
    const path = join(root, 'angles.mp4')
    execFileSync('ffmpeg', [
      '-v',
      'error',
      '-i',
      join(corpus().dir, 'mp4-h264-aac.mp4'),
      '-f',
      'lavfi',
      '-i',
      'sine=frequency=750:sample_rate=48000:duration=6',
      '-filter_complex',
      '[0:v]scale=320:180,drawbox=x=80:y=45:w=160:h=90:c=blue:t=fill[other]',
      '-map',
      '0:v',
      '-map',
      '0:a',
      '-map',
      '[other]',
      '-map',
      '1:a',
      '-c',
      'copy',
      '-c:v:1',
      'libx264',
      '-g:v:1',
      '13',
      '-pix_fmt:v:1',
      'yuv420p',
      '-c:a:1',
      'aac',
      '-b:a:1',
      '128k',
      '-metadata:s:v:0',
      'handler_name=Front',
      '-metadata:s:v:1',
      'handler_name=Side',
      '-movflags',
      '+faststart',
      path,
    ])
    return readFileSync(path)
  } finally {
    rmSync(root, { recursive: true, force: true })
  }
}

export async function checkAngles(page) {
  await page.evaluate(installMeters)
  await page.evaluate(async (encoded) => {
    const p = window.player
    const bytes = Uint8Array.from(atob(encoded), (c) => c.charCodeAt(0))
    const file = (window.angles = new File([bytes], 'angles.mp4', { type: 'video/mp4' }))
    const info = await p.probe(file)
    if (
      info.video?.length !== 2 ||
      info.video[0].index !== 0 ||
      info.video[1].index !== 2 ||
      !info.video[1].label.includes('Side') ||
      info.audio.length !== 2
    )
      throw Error('Catalog ' + JSON.stringify(info))
    const ctx = new OffscreenCanvas(100, 50).getContext('2d', { willReadFrequently: true })
    window.checkView = (side, time, source = document.querySelector('canvas')) => {
      ctx.drawImage(source, 0, 0, 100, 50)
      const data = ctx.getImageData(0, 0, 100, 50).data
      const center = 4 * 2550
      let bits = 0
      for (let i = 0; i < 5; i++) if (data[4 * (202 + 5 * i)] > 128) bits |= 1 << i
      if ((data[center + 2] > 220 && data[center] < 40) !== side || Math.abs(bits / 4 - time) > 0.3)
        throw Error(
          'Unexpected image ' +
            JSON.stringify({
              side,
              time,
              stamp: bits / 4,
              rgb: Array.from(data.slice(center, center + 3)),
            }),
        )
    }
    await p.open(file, { protocol: 'file' })
    window.checkView(false, 0)
    await p.tracks.select('audio', 3)
    p.seek(1.38)
    await p.tracks.select('video', 2)
  }, angleFixture().toString('base64'))
  const wait = (time, playing = false) =>
    page.waitForFunction(
      ([at, running]) => {
        const s = window.player.playback
        if (s.state === 'error') throw Error(s.message)
        return running
          ? s.state === 'playing' && s.currentTime > at
          : s.state === 'paused' && Math.abs(s.currentTime - at) < 0.001
      },
      [time, playing],
      { timeout: 5000 },
    )
  await wait(1.38)
  await page.evaluate(async () => {
    const p = window.player
    window.checkView(true, 1.38)
    if (document.querySelector('canvas').width !== 320) throw Error('Stale angle geometry')
    const frame = await createImageBitmap(await p.thumbnail(2.12, 320))
    try {
      window.checkView(true, 2.12, frame)
    } finally {
      frame.close()
    }
    for (const i of [1, 3, -1, 0.5, 999]) {
      const reason = await p.tracks.select('video', i).then(
        () => null,
        (e) => e.name,
      )
      if (reason !== 'RangeError') throw Error('Invalid video ' + i)
    }
    if (
      p.tracks.list
        .filter((t) => t.selected)
        .map((t) => t.index)
        .join() !== '3,2'
    )
      throw Error('Lost selection')
  })
  await page.click('#play')
  await wait(1.7, true)
  await page.evaluate(async () => {
    const p = window.player
    await window.signal('other', [0, 0.5], [0, 0.5])
    window.checkView(true, p.playback.currentTime)
    await p.tracks.select('video', null)
  })
  await wait(2.1, true)
  await page.evaluate(async () => {
    const p = window.player
    await window.signal('front', [0, 0.5], [0, 0.5])
    p.pause()
    window.checkView(false, p.playback.currentTime)
    await p.open(window.angles, { protocol: 'file', software: true })
    await p.sound.setExternal(window.wave(2))
    await p.tracks.select('video', 2)
    p.seek(3.38)
  })
  await wait(3.38)
  await page.evaluate(async () => {
    const p = window.player
    window.checkView(true, 3.38)
    if (!p.playback.externalAudio) throw Error('Lost soundtrack')
    const pending = p.playReverse()
    while (p.playback.currentTime > 3 && p.playback.reversing)
      await new Promise((r) => requestAnimationFrame(r))
    window.checkView(true, p.playback.currentTime)
    p.pause()
    if (await pending) throw Error('Reverse ran to end')
    const stale = p.tracks.select('video', 0).then(
      () => false,
      (e) => e.name,
    )
    await p.open(window.angles, { protocol: 'file' })
    if ((await stale) !== 'AbortError') throw Error('Angle outlived file')
    window.checkView(false, 0)
    if ((await p.shutdown()).forcedWorkers) throw Error('Leaked reader')
  })
  console.log(
    'Passed two embedded camera angles, stamped seek, thumbnail, reverse, active audio and replacement',
  )
}
