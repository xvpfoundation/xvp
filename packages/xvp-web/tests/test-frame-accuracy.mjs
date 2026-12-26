import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { createHash } from 'node:crypto'

export const frameProfiles = [
  ['avc', 'libx264', 'mp4', ['-g', '240', '-bf', '3', '-sc_threshold', '0'], true],
  ['bframes', 'libx264', 'mp4', ['-g', '24', '-bf', '3', '-sc_threshold', '0']],
  ['vp9', 'libvpx-vp9', 'webm', ['-deadline', 'realtime', '-cpu-used', '7', '-g', '24']],
  ['mpeg4', 'mpeg4', 'mkv', ['-g', '24', '-bf', '2']],
  ['rpza', 'rpza', 'mov', []],
  ['h263', 'h263', '3gp', []],
]
// Only for the reader of the engine. FFmpeg starts the clock of an AVI file with the
// first picture that it reads and not with the first one that it shows.
const aviProfile = ['avi', 'libx264', 'avi', ['-g', '24', '-bf', '3', '-sc_threshold', '0']]

// The top and bottom rows encode the presentation index and its complement.
// Assign the bits before reordering and read timestamps back from the muxer.
export function fixture(name, codec, extension, options, variable) {
  const temp = mkdtempSync(join(tmpdir(), 'xvp-seek-'))
  try {
    const path = join(temp, name + '.' + extension)
    const filters = ['drawbox=w=128:h=32:x=0:y=0:color=black:t=fill']
    for (let bit = 0; bit < 8; bit++)
      for (let row = 0; row < 2; row++)
        filters.push(
          'drawbox=x=' +
            bit * 16 +
            ':y=' +
            row * 16 +
            ":w=16:h=16:color=white:t=fill:enable='eq(mod(floor(n/" +
            2 ** bit +
            '),2),' +
            (1 - row) +
            ")'",
        )
    if (variable) filters.push('setpts=PTS+floor(N/3)*2')
    execFileSync(
      'ffmpeg',
      [
        '-v',
        'error',
        '-f',
        'lavfi',
        '-i',
        'testsrc2=size=176x144:duration=5:rate=24',
        '-filter_threads',
        '1',
        '-vf',
        filters.join(','),
        '-fps_mode',
        'passthrough',
        '-fflags',
        '+bitexact',
        '-c:v',
        codec,
        '-threads',
        '1',
        ...options,
        path,
      ],
      { timeout: 30000 },
    )
    const frames = JSON.parse(
      execFileSync('ffprobe', [
        '-v',
        'error',
        '-select_streams',
        'v',
        '-show_entries',
        'frame=pts_time,key_frame',
        '-of',
        'json',
        path,
      ]),
    ).frames
    assert.equal(frames.length, 120)
    // AVI has no times but the count of its pictures. The first whole microsecond of a
    // picture shows it.
    const stamp = (frame, i) =>
      extension === 'avi' ? Math.ceil((i / 24) * 1e6) : Math.round(Number(frame.pts_time) * 1e6)
    const pts = frames.map(stamp)
    assert.equal(pts[0], 0)
    assert.ok(pts.every((time, i) => !i || time > pts[i - 1]))
    if (variable) {
      assert.ok(pts.some((time, i) => i && time - pts[i - 1] > 100000))
      assert.equal(frames.filter((f) => f.key_frame).length, 1)
    }
    if (['bframes', 'vp9', 'h263'].includes(name)) assert.equal(frames[72].key_frame, 1)
    const bytes = new Uint8Array(readFileSync(path))
    return { name, pts, bytes, hash: createHash('sha256').update(bytes).digest('hex') }
  } finally {
    rmSync(temp, { recursive: true, force: true })
  }
}

async function check({ name, bytes, pts, software }) {
  const p = window.player
  p.volume = 0
  await p.open(new Blob([bytes]), { protocol: 'file', software })
  const decoder = p.playback.decoder
  if (software && decoder !== 'FFmpeg · WASM') throw Error('Missing forced software decoder')
  const ctx = new OffscreenCanvas(176, 144).getContext('2d', { willReadFrequently: true })
  const read = async (blob) => {
    const image = await createImageBitmap(blob)
    try {
      ctx.drawImage(image, 0, 0, 176, 144)
    } finally {
      image.close()
    }
    const data = ctx.getImageData(0, 0, 128, 32).data
    let value = 0
    for (let i = 0; i < 8; i++) {
      const at = (8 * 128 + i * 16 + 8) * 4
      const top = data[at],
        bottom = data[at + 16 * 128 * 4]
      if (Math.abs(top - bottom) < 128) throw Error('Unreadable stamp ' + top + ' ' + bottom)
      if (top > bottom) value |= 1 << i
    }
    return value
  }
  const observations = []
  async function observe(what, expected, action) {
    const start = performance.now()
    const accepted = action()
    if (accepted === false) throw Error('Rejected ' + what)
    while (p.playback.state !== 'paused') {
      if (performance.now() - start > 5000 || p.playback.state === 'error')
        throw Error(what + ' ' + p.playback.state + ' ' + p.playback.message)
      await new Promise(requestAnimationFrame)
    }
    const elapsed = performance.now() - start
    const actual = await read(await p.snapshot())
    observations.push({ what, expected, actual, at: p.playback.currentTime, elapsed })
  }
  for (const time of [pts[81], pts[17] - 1, pts[48] + 1, pts[72] - 1, pts[24], pts[119], 0]) {
    const target = pts.findLastIndex((t) => t <= time)
    await observe('seek ' + time, target, () => p.seek(time / 1e6))
    const start = performance.now()
    const preview = await read(await p.thumbnail(time / 1e6, 176))
    observations.push({
      what: 'preview ' + time,
      expected: target,
      actual: preview,
      elapsed: performance.now() - start,
    })
    if (target > 0 && target < 119) {
      await observe('next', target + 1, () => p.stepFrame(1))
      await observe('previous', target, () => p.stepFrame(-1))
    }
  }
  return { name, software, decoder, observations }
}

export async function checkAccuracy(page, extended = true) {
  const errors = []
  page.on('console', (message) => {
    if (/VideoFrame.*without.*clos/i.test(message.text())) errors.push(message.text())
  })
  // Count transferred frames without keeping a strong reference. A discarded
  // worker message can also warn without ever reaching this realm.
  await page.evaluate(() => {
    let received = 0,
      closed = 0,
      duplicate = 0,
      peak = 0,
      late = 0
    const frames = new WeakMap()
    const draining = new WeakSet()
    const post = Worker.prototype.postMessage
    const close = VideoFrame.prototype.close
    // A shutdown handler can close a late picture during dispatch.
    // Install first so that receipt always precedes the close callback.
    const Original = window.Worker
    const video = new WeakSet()
    window.Worker = new Proxy(Original, {
      construct(Target, args) {
        const worker = new Target(...args)
        worker.addEventListener('message', ({ data: reply }) => {
          if (!video.has(worker)) return
          const pictures = reply?.frames ?? [reply?.value, ...(reply?.extra ?? [])]
          for (const frame of pictures.filter((value) => value instanceof VideoFrame)) {
            received++
            if (draining.has(worker)) late++
            frames.set(frame, true)
            peak = Math.max(peak, received - closed)
          }
        })
        return worker
      },
    })
    Worker.prototype.postMessage = function (data, ...rest) {
      if (data === 'shutdown') draining.add(this)
      if ((data?.track === 'video' && data.software) || data?.packet) video.add(this)
      return post.call(this, data, ...rest)
    }
    VideoFrame.prototype.close = function () {
      if (frames.has(this)) {
        if (frames.get(this)) closed++
        else duplicate++
        frames.set(this, false)
      }
      return close.call(this)
    }
    window.frameAudit = () => {
      window.Worker = Original
      Worker.prototype.postMessage = post
      VideoFrame.prototype.close = close
      return { received, closed, duplicate, peak, late }
    }
  })
  for (const profile of [...frameProfiles, aviProfile]) {
    if (!extended && profile !== aviProfile && !['bframes', 'mpeg4'].includes(profile[0])) continue
    const clip = fixture(...profile)
    for (const software of profile === aviProfile ? [false] : [true, false]) {
      try {
        const r = await page.evaluate(check, { ...clip, software })
        const bad = r.observations.filter((o) => o.actual !== o.expected)
        console.log(
          JSON.stringify({
            profile: clip.name,
            hash: clip.hash,
            software,
            decoder: r.decoder,
            observations: r.observations,
          }),
        )
        if (bad.length) errors.push([clip.name, software, bad])
      } catch (e) {
        errors.push([clip.name, software, e.message])
      }
    }
  }
  const audit = await page.evaluate(async () => {
    await window.player.shutdown()
    return window.frameAudit()
  })
  console.log('Software frame lifecycle', audit)
  assert.ok(
    audit.received > 0 &&
      audit.received === audit.closed &&
      audit.duplicate === 0 &&
      audit.peak <= 34,
  )
  assert.deepEqual(errors, [])
  console.log('Passed picture stamps for paused seeks, independent previews and adjacent steps')
}
