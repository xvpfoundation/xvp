import { execFileSync } from 'node:child_process'
import assert from 'node:assert/strict'

// Limited-range 10-bit Y, Cb, Cr code values. The last two stripes check
// matrix, channel order and out-of-gamut clipping independently of the ramp.
const patches = [
  [64, 512, 512],
  [300, 512, 512],
  [509, 512, 512],
  [640, 512, 512],
  [721, 512, 512],
  [940, 512, 512],
  [495, 473, 556],
  [495, 556, 473],
]
// FFmpeg zscale to linear BT.709 at npl=100, followed by the documented
// luminance shoulder and sRGB encoding in double precision.
// HLG chromatic patches use BT.2100-3 Table 5, Note 5e instead. The local
// zscale applied gamma separately per component (202,143,123 and 105,164,195).
// The reference applies one common factor 10 * sceneLuminance ** 0.2.
const expected = {
  smpte2084: [
    [0, 0, 0],
    [71, 71, 71],
    [188, 188, 188],
    [236, 236, 236],
    [255, 255, 255],
    [255, 255, 255],
    [255, 147, 111],
    [0, 197, 255],
  ],
  'arib-std-b67': [
    [0, 0, 0],
    [90, 90, 90],
    [159, 159, 159],
    [195, 195, 195],
    [216, 216, 216],
    [255, 255, 255],
    [195, 145, 128],
    [115, 162, 188],
  ],
}
export function hdrFixture(transfer, browser = false) {
  const size = 256 * 96
  const frames = Buffer.alloc(24 * size * 3)
  let offset = 0
  for (let n = 0; n < 24; n++) {
    for (let plane = 0; plane < 3; plane++) {
      const scale = plane ? 2 : 1
      for (let y = 0; y < 96 / scale; y++)
        for (let x = 0; x < 256 / scale; x++) {
          const stripe = (Math.floor((x * scale) / 32) + (n >= 12 ? 1 : 0)) % 8
          // Both values quantize to 105 when rounded to eight bits.
          const fine = plane === 0 && y < 16 && x < 64 && n < 12
          offset = frames.writeUInt16LE(
            fine ? (x < 32 ? 418 : 421) : patches[stripe][plane],
            offset,
          )
        }
    }
  }
  const bytes = execFileSync(
    'ffmpeg',
    [
      '-v',
      'error',
      '-s',
      '256x96',
      '-pix_fmt',
      'yuv420p10le',
      '-r',
      '12',
      '-f',
      'rawvideo',
      '-color_range',
      'tv',
      '-colorspace',
      'bt2020nc',
      '-color_primaries',
      'bt2020',
      '-color_trc',
      transfer,
      '-i',
      '-',
      '-color_range',
      'tv',
      '-colorspace',
      'bt2020nc',
      '-color_primaries',
      'bt2020',
      '-color_trc',
      transfer,
      '-c:v',
      'libx265',
      '-x265-params',
      (browser ? 'crf=8' : 'lossless=1') +
        ':log-level=error:pools=none:wpp=0:frame-threads=1' +
        (browser && transfer === 'smpte2084'
          ? ':master-display=G(8500,39850)B(6550,2300)R(35400,14600)WP(15635,16450)L(100000000,50):max-cll=10000,3000'
          : ''),
      ...(browser ? ['-tag:v', 'hvc1'] : []),
      '-bf',
      '0',
      '-g',
      '12',
      '-movflags',
      'empty_moov+frag_keyframe',
      '-f',
      'mp4',
      '-',
    ],
    { input: frames, timeout: 10000, killSignal: 'SIGKILL' },
  )
  const decoded = execFileSync(
    'ffmpeg',
    ['-v', 'error', '-i', '-', '-pix_fmt', 'yuv420p10le', '-f', 'rawvideo', '-'],
    { input: bytes, maxBuffer: frames.length + 65536 },
  )
  if (browser) {
    assert.equal(decoded.length, frames.length)
    let maximum = 0
    for (let i = 0; i < decoded.length; i += 2)
      maximum = Math.max(maximum, Math.abs(frames.readUInt16LE(i) - decoded.readUInt16LE(i)))
    assert.ok(maximum <= 6, 'Excessive error in Main 10 fixture ' + maximum)
    const details = JSON.parse(
      execFileSync(
        'ffprobe',
        [
          '-v',
          'error',
          '-show_streams',
          '-show_frames',
          '-read_intervals',
          '%+#1',
          '-of',
          'json',
          '-',
        ],
        { input: bytes },
      ),
    )
    const [video] = details.streams
    assert.equal(video.codec_tag_string, 'hvc1')
    assert.equal(video.profile, 'Main 10')
    const metadata = details.frames[0].side_data_list ?? []
    const pq = transfer === 'smpte2084'
    assert.equal(
      metadata.some((s) => s.side_data_type === 'Mastering display metadata'),
      pq,
    )
    assert.equal(
      metadata.some((s) => s.max_content === 10000 && s.max_average === 3000),
      pq,
    )
  } else assert.ok(decoded.equals(frames), 'Fixture is not bit-exact')
  const info = JSON.parse(
    execFileSync(
      'ffprobe',
      [
        '-v',
        'error',
        '-show_entries',
        'stream=color_space,color_range,color_primaries,color_transfer,pix_fmt',
        '-of',
        'json',
        '-',
      ],
      { input: bytes },
    ),
  ).streams[0]
  assert.deepEqual(info, {
    color_space: 'bt2020nc',
    color_primaries: 'bt2020',
    color_range: 'tv',
    color_transfer: transfer,
    pix_fmt: 'yuv420p10le',
  })
  return new Uint8Array(bytes)
}

export async function checkHdr(page, base) {
  const check = async (transfer, shift, mode = 'canvas') => {
    const values = await page.evaluate(async (source) => {
      const p = window.player
      const bitmap =
        source === 'canvas'
          ? document.querySelector('canvas')
          : await createImageBitmap(
              source === 'thumbnail' ? await p.thumbnail(1.375, 256) : await p.snapshot(),
            )
      const canvas = document.createElement('canvas')
      canvas.width = 256
      canvas.height = 96
      const ctx = canvas.getContext('2d', { willReadFrequently: true })
      ctx.drawImage(bitmap, 0, 0)
      bitmap.close?.()
      return Array.from({ length: 8 }, (_, i) => [...ctx.getImageData(16 + 32 * i, 48, 1, 1).data])
    }, mode)
    for (const [i, pixel] of values.entries()) {
      const want = [...expected[transfer][(i + shift) % 8], 255]
      assert.ok(
        pixel.every((v, c) => Math.abs(v - want[c]) <= 2),
        [transfer, mode, i, pixel, want].join(' '),
      )
    }
  }
  for (const transfer of Object.keys(expected)) {
    await page.evaluate(
      async ({ data, queued }) => {
        const p = window.player
        p.volume = 0
        const source = new File([data], 'bars.mp4', { type: 'video/mp4' })
        const options = { toneMapping: 'sdr' }
        if (queued) await p.queue.replace([{ source, options }])
        else await p.open(source, { protocol: 'file', ...options })
        if (p.playback.decoder !== 'FFmpeg · WASM') throw Error('Missing software path')
      },
      { data: hdrFixture(transfer), queued: transfer === 'arib-std-b67' },
    )
    await check(transfer, 0)
    const levels = await page.evaluate(() => {
      const ctx = document.querySelector('canvas').getContext('2d')
      return [16, 48].map((x) => ctx.getImageData(x, 8, 1, 1).data[0])
    })
    assert.deepEqual(levels, transfer === 'smpte2084' ? [138, 140] : [133, 134])
    await check(transfer, 1, 'thumbnail')
    await check(transfer, 0)
    await page.click('#play')
    await page.waitForFunction(() => window.player.playback.currentTime > 1.2, null, {
      timeout: 5000,
    })
    await page.evaluate(() => window.player.pause())
    await check(transfer, 1, 'snapshot')
    const reverse = await page.evaluate(async () => {
      const p = window.player
      const ctx = document.querySelector('canvas').getContext('2d')
      const pixels = []
      let last = p.playback.presented
      const unsubscribe = p.subscribe((state) => {
        if (!state.reversing || last === state.presented) return
        last = state.presented
        pixels.push([state.currentTime, ...ctx.getImageData(208, 48, 1, 1).data])
      })
      try {
        if (!(await p.playReverse())) throw Error('Interrupted reverse playback')
        return pixels
      } finally {
        unsubscribe()
      }
    })
    assert.ok(reverse[0][0] >= 1 && reverse.at(-1)[0] === 0)
    for (const [t, ...rgba] of reverse) {
      const want = [...expected[transfer][t >= 1 ? 7 : 6], 255]
      assert.ok(
        rgba.every((v, i) => Math.abs(v - want[i]) <= 2),
        [t, rgba, want].join(' '),
      )
    }
    await page.evaluate(() => window.player.seek(0.375))
    await page.waitForFunction(
      () =>
        window.player.playback.state === 'paused' &&
        Math.abs(window.player.playback.currentTime - 0.375) < 0.001,
      null,
      { timeout: 5000 },
    )
    await check(transfer, 0)
    console.log(
      'Passed HDR mapping',
      transfer,
      '10-bit HEVC, preview, timed change, snapshot, reverse and seek',
    )
  }
  await page.evaluate(async (url) => {
    const p = window.player
    for (const [path, kind, options, reason] of [
      ['/vod.mpd', 'dash', { toneMapping: 'sdr' }, 'managed file'],
      ['/movie.mp4', 'file', { toneMapping: 'invalid' }, 'Unknown tone mapping'],
      ['/movie.mp4', 'file', { toneMapping: 'sdr' }, 'BT.2020'],
    ]) {
      const refused = await p.open(url + path, { protocol: kind, ...options }).then(
        () => false,
        (error) => {
          if (!String(error).includes(reason)) throw error
          return true
        },
      )
      if (!refused) throw Error('Unexpected mapping acceptance')
    }
    await p.open(url + '/movie.mp4', { protocol: 'file' })
  }, base)
  await page.click('#play')
  await page.waitForFunction(() => window.player.playback.currentTime > 0.3, null, {
    timeout: 5000,
  })
  await page.evaluate(() => window.player.pause())
  console.log('Passed incompatible HDR input and SDR replacement')
}
