import { execFileSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { instrument } from '../../../lab/web/probe.mjs'
import { ask, expect, seek, test, toggle } from './browser.mjs'

// Each 1.6 s fragment contains exactly 40 pictures or 75 AAC packets.
// The encoder adds one packet of priming, so supply just 224 packets of PCM.
function splitMedia(info) {
  const files = new Map()
  files.set(
    'master.m3u8',
    [
      '#EXTM3U',
      '#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="sound",NAME="English",DEFAULT=YES,URI="a.m3u8"',
      '#EXT-X-STREAM-INF:BANDWIDTH=200000,AUDIO="sound"',
      'v.m3u8',
    ].join('\n'),
  )
  for (const [kind, source, options] of [
    [
      'v',
      "color=red:size=160x90:rate=25:duration=4.8,drawbox=color=blue:t=fill:enable='gte(n,80)'",
      ['-c:v', 'libx264', '-preset', 'ultrafast', '-g', '40', '-bf', '0'],
    ],
    [
      'a',
      "sine=frequency=1100:sample_rate=48000,atrim=end_sample=229376,volume=0:enable='lt(t,3.2)'",
      ['-c:a', 'aac', '-b:a', '64k'],
    ],
  ]) {
    const playlist = kind + '.m3u8'
    execFileSync(
      'ffmpeg',
      [
        '-v',
        'error',
        '-threads',
        '1',
        '-filter_threads',
        '1',
        '-f',
        'lavfi',
        '-i',
        source,
        ...options,
        '-threads',
        '1',
        '-avoid_negative_ts',
        'make_zero',
        '-f',
        'hls',
        '-hls_time',
        '1.6',
        '-hls_segment_type',
        'fmp4',
        '-hls_playlist_type',
        'vod',
        '-hls_fmp4_init_filename',
        kind + '.mp4',
        '-hls_segment_filename',
        kind + '%d.m4s',
        playlist,
      ],
      { cwd: info.outputPath() },
    )
    const manifest = readFileSync(info.outputPath(playlist), 'utf8')
    files.set(playlist, manifest.replace(kind + '1.m4s', '#EXT-X-GAP\n' + kind + '1.m4s'))
    for (const suffix of ['.mp4', '0.m4s', '2.m4s']) {
      files.set(kind + suffix, readFileSync(info.outputPath(kind + suffix)))
    }
  }
  return files
}

test('split HLS joins both tracks across a shared gap', async ({ page }, info) => {
  const files = splitMedia(info)
  const requests = []
  await page.route('**/split-hls/*', (route) => {
    const path = new URL(route.request().url()).pathname.split('/').at(-1)
    requests.push(path)
    if (!files.has(path)) return route.fulfill({ status: 404 })
    const contentType = path.endsWith('.m3u8')
      ? 'application/vnd.apple.mpegurl'
      : path.startsWith('a')
        ? 'audio/mp4'
        : 'video/mp4'
    return route.fulfill({ contentType, body: files.get(path) })
  })
  await page.addInitScript(instrument)
  await page.goto('/')
  await page.locator('#stats').click()
  await expect(page.locator('#state')).toHaveText('paused')
  await page.locator('#url-open').click()
  await page.locator('#url').fill(new URL('/split-hls/master.m3u8', page.url()).href)
  await page.locator('#protocol').selectOption('hls')
  await page.getByRole('button', { name: 'Load video' }).click()
  await expect(page.locator('#demuxer')).toHaveText('HLS · Rust')
  const video = page.locator('video')
  await expect
    .poll(() =>
      video.evaluate(
        (v) => v.buffered.length === 2 && v.buffered.start(0) < 0.01 && v.buffered.end(1) > 4.78,
      ),
    )
    .toBe(true)
  // The time that is missing stays, and playback jumps over it.
  expect(await video.evaluate((v) => v.duration)).toBeCloseTo(4.8, 1)

  // Measure decoded outputs. Both files omit 1.6–3.2 s, so the blue picture
  // and sine wave from 3.2 s must appear together after 1.6 s of playback.
  const sample = () =>
    video.evaluate((v) => {
      const ctx = document.createElement('canvas').getContext('2d')
      ctx.drawImage(v, 0, 0, 1, 1)
      const [red, , blue] = ctx.getImageData(0, 0, 1, 1).data
      const meter = v.muted ? window.meter : window.videoMeter(v)
      const samples = new Float32Array(meter.fftSize)
      meter.getFloatTimeDomainData(samples)
      return {
        red: red > 200,
        blue: blue > 200,
        audible: samples.some((value) => Math.abs(value) > 0.01),
        after: v.currentTime >= 1.6,
      }
    })
  await toggle(page)
  await expect
    .poll(sample, { intervals: [100] })
    .toEqual({ red: true, blue: false, audible: false, after: false })
  await expect
    .poll(sample, { intervals: [100] })
    .toEqual({ red: false, blue: true, audible: true, after: true })
  await expect(page.locator('#state')).toHaveText('ended')
  await ask(page, ({ player }) => player.pause())
  await seek(page, 0.4)
  await expect(page.locator('#state')).toHaveText('paused')
  await expect
    .poll(() => video.evaluate((v) => (v.seeking ? -1 : v.currentTime)))
    .toBeCloseTo(0.4, 2)
  await expect.poll(sample).toEqual({ red: true, blue: false, audible: false, after: false })
  await expect(page.locator('#retries')).toHaveText('0')
  expect(requests).not.toContain('a1.m4s')
  expect(requests).not.toContain('v1.m4s')
})
