import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'

// Small file, full coded dimensions. Four half-second colors plus a tiny
// white square at the lower right to detect cropping or a stale thumbnail.
function generate(file) {
  if (!file) throw Error('Provide a fresh output MP4 path.')
  execFileSync('ffmpeg', [
    '-v',
    'error',
    '-n',
    '-f',
    'lavfi',
    '-i',
    [
      'color=black:s=7680x4320:r=24:d=2',
      "drawbox=c=red:t=fill:enable='lt(n,12)'",
      "drawbox=c=lime:t=fill:enable='between(n,12,23)'",
      "drawbox=c=blue:t=fill:enable='between(n,24,35)'",
      "drawbox=c=yellow:t=fill:enable='gte(n,36)'",
      'drawbox=x=7672:y=4312:w=8:h=8:c=white:t=fill',
    ].join(','),
    '-c:v',
    'libx265',
    '-preset',
    'ultrafast',
    '-x265-params',
    'log-level=error:pools=2:frame-threads=1:keyint=12:scenecut=0:bframes=0',
    '-tag:v',
    'hvc1',
    '-movflags',
    '+faststart',
    file,
  ])
  console.log(createHash('sha256').update(readFileSync(file)).digest('hex'))
}
if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href)
  generate(process.argv[2])

export async function check8k(page, path, plain = false) {
  const probe = process.env.XVP_8K_PROBE ?? 'crop'
  if (!['sync', 'worker', 'crop'].includes(probe)) throw Error('Choose sync, worker or crop.')
  await page.evaluate(() => {
    const input = document.createElement('input')
    input.type = 'file'
    document.body.append(input)
  })
  await page.locator('input').setInputFiles(path)
  if (!plain) {
    const bounds = await page.evaluate(async () => {
      const file = document.querySelector('input').files[0]
      const player = window.player
      player.volume = 0
      const jobs = []
      const post = Worker.prototype.postMessage
      Worker.prototype.postMessage = function (message, ...args) {
        if (message?.track) jobs.push(message.track)
        post.call(this, message, ...args)
      }
      const result = []
      for (const software of [false, true]) {
        const start = performance.now()
        const failure = await player.open(file, { protocol: 'file', software }).then(
          () => '',
          (err) => err.message,
        )
        const elapsed = performance.now() - start
        if (
          !failure.includes('oversized video dimensions') ||
          elapsed > 3000 ||
          jobs.some((job) => job !== 'probe')
        )
          throw Error('Managed oversized input ' + JSON.stringify([failure, elapsed, jobs]))
        result.push(Math.round(elapsed))
      }
      return result
    })
    console.log('Passed 8K managed rejection, probe only, ms', bounds)
  }
  await page.evaluate(
    async ([mode, control]) => {
      const file = document.querySelector('input').files[0]
      const player = window.player
      const start = performance.now()
      await player.open(file, { protocol: 'file', output: 'browser' })
      const v = document.querySelector('video')
      const ctx = new OffscreenCanvas(2, 1).getContext('2d', { willReadFrequently: true })
      if (
        player.playback.decoder !== 'Browser file' ||
        v.videoWidth !== 7680 ||
        v.videoHeight !== 4320 ||
        player.playback.state !== 'paused'
      )
        throw Error('Missing 8K preview')
      window.patches = () => {
        ctx.drawImage(v, 3840, 2160, 1, 1, 0, 0, 1, 1)
        ctx.drawImage(v, 7676, 4316, 1, 1, 1, 0, 1, 1)
        const bytes = ctx.getImageData(0, 0, 2, 1).data
        const code =
          Number(bytes[0] > 180) + 2 * Number(bytes[1] > 180) + 4 * Number(bytes[2] > 180)
        return bytes[4] > 180 && bytes[5] > 180 && bytes[6] > 180 ? code : -code
      }
      const preview = window.patches()
      if (preview !== 1) throw Error('Missing initial red or corner ' + preview)
      const readyMs = Math.round(performance.now() - start)
      if (!control) {
        const fullError = await player.snapshot().then(
          () => '',
          (err) => err.message,
        )
        if (!fullError.includes('oversized picture')) throw Error('Unexpected full 8K snapshot')
        const png = await createImageBitmap(await player.snapshot(320))
        try {
          if (png.width !== 320 || png.height !== 180) throw Error('Incorrect 8K snapshot size')
          ctx.drawImage(png, 160, 90, 1, 1, 0, 0, 1, 1)
          const [r, g, b] = ctx.getImageData(0, 0, 1, 1).data
          if (r < 180 || g > 50 || b > 50) throw Error('Incorrect 8K snapshot pixel')
        } finally {
          png.close()
        }
      }
      window.result8k = {
        readyMs,
        frames: [],
        colors: [],
        sizes: [],
      }
      // Keep an identical synchronous control. An 8K canvas readback can
      // itself block multiple frame callbacks even for a single source pixel.
      const source = `
      const ctx = new OffscreenCanvas(2, 1).getContext('2d',{willReadFrequently:true})
      async function patch(v, x, y) {
        const rect = { x, y, width: 2, height: 2 }
        const bytes = new Uint8Array(v.allocationSize({rect}))
        const planes = await v.copyTo(bytes, {rect})
        const [luma, u, vPlane] = planes
        return [bytes[luma.offset],bytes[u.offset],bytes[vPlane?.offset ?? u.offset+1]]
      }
      onmessage = async ({ data: {v, crop, index} }) => {
        try {
          if(crop && ['NV12','I420'].includes(v.format)){
            const center=await patch(v,3840,2160)
            const corner=await patch(v,7676,4316)
            const near = (a,b) => a.every((value,i)=>Math.abs(value-b[i])<=12)
            const expected = [[81,90,240],[144,54,34],[41,240,110],[210,16,146]]
            const color = [1,2,4,3][expected.findIndex(ref=>near(center,ref))]
            postMessage([index,near(corner,[235,128,128])?color:0,v.format])
            return
          }
          ctx.drawImage(v, 3840, 2160, 1, 1, 0, 0, 1, 1)
          ctx.drawImage(v, 7676, 4316, 1, 1, 1, 0, 1, 1)
          const b = ctx.getImageData(0,0,2,1).data
          const color = Number(b[0]>180) + 2*Number(b[1]>180) + 4*Number(b[2]>180)
          postMessage([index,b[4]>180 && b[5]>180 && b[6]>180 ? color : -color,'canvas'])
        } finally { v.close() }
      }`
      const url = URL.createObjectURL(new Blob([source], { type: 'text/javascript' }))
      const worker = mode !== 'sync' && new Worker(url)
      if (worker)
        worker.onmessage = ({ data: [index, value, format] }) => {
          window.result8k.colors[index] = value
          window.result8k.format = format
        }
      window.finishProbe = () => {
        if (worker) worker.terminate()
        URL.revokeObjectURL(url)
      }
      const frame = (_, m) => {
        const r = window.result8k
        const i = Math.round(m.mediaTime * 24)
        r.frames.push(i)
        if (!r.sizes.length || m.width !== 7680 || m.height !== 4320)
          r.sizes.push([m.width, m.height])
        if (i % 12 === 6) {
          if (worker) {
            const sample = new VideoFrame(v)
            worker.postMessage({ v: sample, crop: mode === 'crop', index: (i - 6) / 12 }, [sample])
          } else r.colors.push(window.patches())
        }
        window.nextFrame = v.requestVideoFrameCallback(frame)
      }
      window.nextFrame = v.requestVideoFrameCallback(frame)
    },
    [probe, plain],
  )
  await page.click('#play')
  await page.waitForFunction(() => window.player.playback.state === 'ended', null, {
    timeout: 6500,
  })
  await page
    .waitForFunction(() => window.result8k.colors.filter(Boolean).length === 4, null, {
      timeout: 1500,
    })
    .catch(() => {})
  const result = await page.evaluate(() => {
    window.finishProbe()
    const v = document.querySelector('video')
    v.cancelVideoFrameCallback(window.nextFrame)
    const q = v.getVideoPlaybackQuality()
    return { ...window.result8k, total: q.totalVideoFrames, dropped: q.droppedVideoFrames }
  })
  console.log('8K browser file', JSON.stringify(result))
  for (const [t, color] of [
    [1.25, 4],
    [0.75, 2],
  ]) {
    await page.evaluate((time) => window.player.seek(time), t)
    await page.waitForFunction(
      ([time, expected]) => {
        const s = window.player.playback
        const video = document.querySelector('video')
        return (
          !video.seeking &&
          s.state === 'paused' &&
          Math.abs(time - s.currentTime) < 0.001 &&
          window.patches() === expected
        )
      },
      [t, color],
      { timeout: 3500 },
    )
  }
  await page.evaluate(async () => {
    const p = window.player
    await p.shutdown()
    if (document.querySelector('video')) throw Error('Element survived shutdown')
  })
  console.log('Passed 8K browser seeks and retirement')
  // Frame 0 is already visible at open. Registration may also observe it.
  const seen = result.frames[0] === 0 ? result.frames.slice(1) : result.frames
  if (
    result.total !== 48 ||
    result.dropped ||
    result.sizes.length !== 1 ||
    result.sizes[0].join() !== '7680,4320' ||
    seen.length !== 47 ||
    seen.some((i, index) => i !== index + 1) ||
    result.colors.join() !== '1,2,4,3'
  )
    throw Error('Missing or incorrect 8K presentation samples')
  console.log('Passed 8K motion and markers')
}
