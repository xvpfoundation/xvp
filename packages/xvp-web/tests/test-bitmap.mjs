import { createCanvas, loadImage } from '@napi-rs/canvas'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

// Synthetic PGS display sets. A 120×32 image has two 50-pixel bars
// separated by a transparent 20-pixel gap. A separate empty set clears it.
export function displaySet(t, show) {
  const segment = (type, bytes) => {
    const head = Buffer.alloc(13)
    head.write('PG')
    head.writeUInt32BE(t * 90000, 2)
    head[10] = type
    head.writeUInt16BE(bytes.length, 11)
    return Buffer.concat([head, Buffer.from(bytes)])
  }
  const comp = segment(22, [
    2,
    208,
    1,
    224,
    0x10,
    0,
    t * 2,
    128,
    0,
    0,
    Number(show),
    ...(show ? [0, 1, 0, 0, 1, 44, 1, 134] : []),
  ])
  const end = segment(128, [])
  if (!show) return Buffer.concat([comp, end])
  const pixels = Array.from({ length: 32 }, () => [
    0,
    128 + 50,
    1,
    0,
    20,
    0,
    128 + 50,
    2,
    0,
    0,
  ]).flat()
  const size = pixels.length + 4
  return Buffer.concat([
    comp,
    segment(23, [1, 0, 1, 44, 1, 134, 0, 120, 0, 32]),
    segment(20, [0, 0, 0, 16, 128, 128, 0, 1, 235, 128, 128, 255, 2, 81, 240, 90, 255]),
    segment(21, [0, 1, 0, 192, 0, size >> 8, size & 255, 0, 120, 0, 32, ...pixels]),
    end,
  ])
}

export function bitmapFixture({ motion = false } = {}) {
  const cwd = mkdtempSync(join(tmpdir(), 'xvp-bitmap-'))
  try {
    writeFileSync(
      join(cwd, 'marks.sup'),
      Buffer.concat([
        displaySet(0.5, true),
        displaySet(2, false),
        displaySet(3, true),
        displaySet(4.5, false),
      ]),
    )
    const args = [
      '-v',
      'error',
      '-f',
      'lavfi',
      '-i',
      motion ? 'testsrc2=s=720x480:d=6:r=24' : 'color=black:s=720x480:d=6:r=24',
      '-itsoffset',
      '0.5',
      '-fix_sub_duration',
      '-i',
      'marks.sup',
      '-map',
      '0:v',
      '-map',
      '1:s',
      '-map',
      '1:s',
      '-map',
      '1:s',
      '-c:v',
      'libx264',
      '-preset',
      'ultrafast',
      '-g',
      '24',
      '-c:s:0',
      'copy',
      '-c:s:1',
      'dvdsub',
      '-c:s:2',
      'dvbsub',
      'variants.mkv',
    ]
    execFileSync('ffmpeg', args, { cwd })
    return readFileSync(join(cwd, 'variants.mkv'))
  } finally {
    rmSync(cwd, { recursive: true, force: true })
  }
}

export async function checkBitmaps(page) {
  const file = bitmapFixture()
  await page.evaluate(async (base64) => {
    const bytes = Uint8Array.from(atob(base64), (c) => c.charCodeAt(0))
    const p = window.player
    window.replacementBitmapFile = new Blob([bytes])
    await p.open(window.replacementBitmapFile, { protocol: 'file' })
    const codecs = p.subtitles.list.map((t) => t.codec)
    if (codecs.join() !== 'hdmv_pgs_subtitle,dvd_subtitle,dvb_subtitle')
      throw Error('Missing bitmap streams ' + codecs)
    p.subtitles.load('1\n00:00:00,500 --> 00:00:04,500\nSidecar\n')
    p.seek(1)
  }, file.toString('base64'))
  const seek = async (time) => {
    await page.evaluate((t) => window.player.seek(t), time)
    await page.waitForFunction(
      (t) =>
        window.player.playback.state === 'paused' &&
        Math.abs(window.player.playback.currentTime - t) < 0.05,
      time,
      { timeout: 5000 },
    )
  }
  const picture = async () => {
    await page.waitForFunction(
      () => window.player.playback.subtitleError || document.querySelector('[data-xvp-bitmap]'),
      null,
      { timeout: 5000 },
    )
    await page.evaluate(() => {
      const p = window.player
      if (p.playback.subtitleError) throw Error(p.playback.subtitleError)
      const image = document.querySelector('[data-xvp-bitmap]')
      if (!image || image.width !== 120 || image.height !== 32)
        throw Error('Unexpected region ' + [image?.width, image?.height])
      const ctx = image.getContext('2d')
      const pixel = (x) => Array.from(ctx.getImageData(x, 10, 1, 1).data)
      const w = pixel(15),
        gap = pixel(60),
        r = pixel(100)
      if (
        !w.every((c) => c >= 240) ||
        gap[3] !== 0 ||
        r[0] < 230 ||
        r[1] > 25 ||
        r[2] > 25 ||
        r[3] < 240
      )
        throw Error('Incorrect colors ' + [w, gap, r])
      const plane = image.parentElement.getBoundingClientRect(),
        box = image.getBoundingClientRect()
      if (
        !plane.width ||
        Math.abs((box.left - plane.left) / plane.width - 300 / 720) > 0.005 ||
        Math.abs((box.top - plane.top) / plane.height - 390 / 480) > 0.005
      )
        throw Error('Wrong bitmap position ' + [image.style.cssText, plane.width, plane.height])
      if (!p.playback.activeCues.some((c) => c.text === 'Sidecar')) throw Error('Lost text sidecar')
    })
  }
  await page.waitForFunction(
    () => window.player.playback.state === 'paused' && window.player.playback.currentTime > 0.95,
    null,
    { timeout: 5000 },
  )
  for (const i of [0, 1, 2]) {
    await page.evaluate(
      (index) => window.player.subtitles.select(window.player.subtitles.list[index].index),
      i,
    )
    await picture()
    // Sample the browser's composition as well as the decoded region.
    const shot = await loadImage(
      await page.locator('[data-xvp-bitmap]').screenshot({ scale: 'css' }),
    )
    const ctx = createCanvas(shot.width, shot.height).getContext('2d')
    ctx.drawImage(shot, 0, 0)
    const at = (x) => [...ctx.getImageData(Math.floor(x * shot.width), 2, 1, 1).data]
    const [white, gap, red] = [at(0.2), at(0.5), at(0.8)]
    if (
      !white.every((c) => c > 225) ||
      gap.slice(0, 3).some((c) => c > 25) ||
      red[0] < 225 ||
      red[1] > 25 ||
      red[2] > 25
    )
      throw Error('Composite mismatch ' + [white, gap, red])
    await page.click('#play')
    await page.waitForFunction(() => window.player.playback.currentTime > 2.2, null, {
      timeout: 5000,
    })
    await page.evaluate(() => {
      window.player.pause()
      if (window.player.playback.subtitleError || document.querySelector('[data-xvp-bitmap]'))
        throw Error('Failed to clear')
    })
    await page.evaluate(() => window.player.subtitles.setDelay(1))
    await picture()
    await page.evaluate(() => window.player.subtitles.setDelay(0))
    await seek(3.5)
    await picture()
    await seek(1)
    await picture()
    console.log('Passed bitmap subtitle track', i)
  }
  await page.evaluate(() => {
    const p = window.player
    p.subtitles.select(null)
    p.subtitles.select(p.subtitles.list[0].index)
    p.subtitles.select(null)
  })
  await page.waitForFunction(() => !document.querySelector('[data-xvp-bitmap]'), null, {
    timeout: 5000,
  })
  await page.evaluate(() => {
    if (!window.player.playback.activeCues.some((c) => c.text === 'Sidecar'))
      throw Error('Sidecar removed')
  })

  // Move the first region beyond the edge of its declared 720 px canvas.
  const damaged = Buffer.from(file)
  const placement = damaged.indexOf(displaySet(0.5, true).subarray(10, 32))
  if (placement < 0) throw Error('Missing composition segment')
  damaged.writeUInt16BE(700, placement + 18)
  await page.evaluate(async (base64) => {
    const p = window.player
    await p.open(new Blob([Uint8Array.from(atob(base64), (c) => c.charCodeAt(0))]), {
      protocol: 'file',
    })
    p.subtitles.select(p.subtitles.list[0].index)
  }, damaged.toString('base64'))
  await page.waitForFunction(() => window.player.playback.subtitleError, null, { timeout: 5000 })
  await page.evaluate(() => {
    if (document.querySelector('[data-xvp-bitmap]')) throw Error('Displayed invalid placement')
    const p = window.player
    p.subtitles.select(p.subtitles.list[1].index)
    p.subtitles.load('1\n00:00:00,500 --> 00:00:04,500\nSidecar\n')
  })
  await seek(1)
  await picture()
  await page.evaluate(async () => {
    const p = window.player
    p.subtitles.select(p.subtitles.list[0].index)
    await p.open(window.replacementBitmapFile, { protocol: 'file' })
    if (p.playback.subtitleError || document.querySelector('[data-xvp-bitmap]'))
      throw Error('Obsolete bitmap reader')
  })
  console.log('Passed bitmap delay, cancellation, invalid placement, fallback and replacement')
}
