// Treat only one duplicate preview at zero as a startup callback. It
// cannot count toward the ten distinct timestamps required for motion.
export function presentationIssue(times) {
  for (const [i, t] of times.entries()) {
    if (!Number.isFinite(t) || t < 0) return 'invalid'
    if (i === 0 || (i === 1 && t === 0 && times[0] === 0)) continue
    if (t === times[i - 1]) return 'repeat'
    if (t < times[i - 1]) return 'reverse'
  }
  return new Set(times).size < 10 ? 'sparse' : undefined
}

// Report a category and the maximum absolute channel error. Only
// synthetic swatches are sampled. Do not send pixels to the collector.
export function rampIssue(actual, expected, prior) {
  const difference = (reference) =>
    Math.max(...actual.flatMap((rgba, i) => rgba.map((v, j) => Math.abs(v - reference[i][j]))))
  if (actual.some((rgba) => rgba[3] !== 255)) return 'alpha'
  if (actual.every((rgba) => rgba.slice(0, 3).every((v) => v === 0))) return 'black'
  if (prior && difference(prior) <= 2) return 'stale'
  if (!expected) return 'order'
  return 'delta ' + difference(expected)
}

// Exercise the same synthetic MP4 through both browser paths. The canvas is
// an SDR observation point and cannot measure the panel's light output.
export async function inspectHdrRoute(player, query, bytes, pq, report, dynamic = false) {
  const hints = await query({
    codec: 'hvc1.2.4.L30.90',
    width: 256,
    height: 96,
    bitrate: bytes.length * 4,
    framerate: 12,
    colorGamut: 'rec2020',
    transferFunction: pq ? 'pq' : 'hlg',
    hdrMetadataType: dynamic ? 'smpteSt2094-40' : pq ? 'smpteSt2086' : undefined,
  })
  const stage = document.querySelector('#stage, main')
  stage.scrollIntoView({ block: 'center', behavior: 'instant' })
  const file = new File([bytes], 'signal.mp4', { type: 'video/mp4' })
  const canvas = document.createElement('canvas')
  canvas.width = 256
  canvas.height = 96
  const ctx = canvas.getContext('2d', { willReadFrequently: true })
  function read(source) {
    ctx.clearRect(0, 0, 256, 96)
    ctx.drawImage(source, 0, 0)
    return Array.from({ length: 8 }, (_, i) =>
      Array.from(ctx.getImageData(16 + 32 * i, 48, 1, 1).data),
    )
  }
  class RampFailure extends Error {
    constructor(phase, actual, expected, prior) {
      super(phase + ' ' + JSON.stringify([actual, expected]))
      this.issue = rampIssue(actual, expected, prior)
    }
  }
  function same(a, b, phase, prior) {
    if (a.some((rgb, i) => rgb.some((v, c) => Math.abs(v - b[i][c]) > 2)))
      throw new RampFailure(phase, a, b, prior)
  }
  class PresentationFailure extends Error {
    constructor(times, drops, issue) {
      super('Presentation ' + issue + ' ' + times)
      // Only generated labels and aggregate counters leave the page.
      this.summary =
        'Presentation ' +
        issue +
        ' ' +
        new Set(times).size +
        ' of ' +
        times.length +
        ' drops ' +
        drops
    }
  }
  async function observe(sdk) {
    let v, url, callback
    const until = async (condition, phase) => {
      const start = performance.now()
      while (!condition()) {
        if (v.error || performance.now() - start > 5000)
          throw Error((sdk ? 'SDK ' : 'Plain ') + phase + ' ' + v.readyState + ' ' + v.currentTime)
        await new Promise((resolve) => setTimeout(resolve, 10))
      }
    }
    try {
      if (sdk) {
        await player.open(file, { protocol: 'file', output: 'browser' })
        v = stage.querySelector('video')
        if (player.playback.decoder !== 'Browser file' || player.playback.state !== 'paused')
          throw Error('Decoder')
      } else {
        v = document.createElement('video')
        v.muted = true
        v.playsInline = true
        // Match the native surface without pushing the SDK stage down or
        // allowing scroll anchoring to move the reference out of view.
        const { left, top, width, height } = stage.getBoundingClientRect()
        Object.assign(v.style, {
          position: 'fixed',
          left: left + 'px',
          top: top + 'px',
          width: width + 'px',
          height: height + 'px',
          objectFit: 'contain',
          pointerEvents: 'none',
          zIndex: '1',
        })
        v.preload = 'auto'
        document.body.append(v)
        url = URL.createObjectURL(file)
        v.src = url
        await until(() => v.readyState >= 2, 'open')
      }
      if (v.videoWidth !== 256 || v.videoHeight !== 96) throw Error('Dimensions')
      const refresh = async () =>
        new Promise((resolve) =>
          requestAnimationFrame(() => requestAnimationFrame(() => resolve())),
        )
      const box = v.getBoundingClientRect()
      const host = stage.getBoundingClientRect()
      if (
        ['left', 'top', 'width', 'height'].some((k) => Math.abs(box[k] - host[k]) > 1) ||
        box.bottom <= 0 ||
        box.top >= innerHeight ||
        !host.width ||
        !host.height
      )
        throw Error('Output size')
      const initial = read(v)
      await refresh()
      const ramp = read(v)
      if (
        ramp.some((rgb) => rgb[3] !== 255) ||
        ramp[0][0] > 20 ||
        ramp[5][0] < 200 ||
        !(ramp[0][0] < ramp[1][0] && ramp[1][0] < ramp[2][0] && ramp[2][0] < ramp[3][0]) ||
        ramp[6][0] <= ramp[6][2] ||
        ramp[7][0] >= ramp[7][2]
      )
        throw new RampFailure((sdk ? 'SDK' : 'Plain') + ' Invalid ramp', ramp)
      const times = []
      function frame(_, meta) {
        times.push(meta.mediaTime)
        callback = v.requestVideoFrameCallback(frame)
      }
      callback = v.requestVideoFrameCallback(frame)
      if (sdk) player.play()
      else await v.play()
      await until(() => v.currentTime >= 1.25 && times.at(-1) >= 1, 'play')
      if (sdk) player.pause()
      else v.pause()
      const shifted = [...ramp.slice(1), ramp[0]]
      const motion = read(v)
      if (dynamic) {
        // The metadata changes at the same time as the patch shift.
        // Match the routes, but allow a different curve for this picture.
        if (
          motion[7][0] > 20 ||
          motion[4][0] < 200 ||
          motion[0][0] <= motion[7][0] ||
          motion[5][0] <= motion[5][2] ||
          motion[6][0] >= motion[6][2] ||
          motion.some((rgb) => rgb[3] !== 255)
        )
          throw Error('Motion')
      } else same(motion, shifted, 'Motion')
      if (sdk) {
        const bitmap = await createImageBitmap(await player.snapshot())
        try {
          same(read(bitmap), dynamic ? motion : shifted, 'Snapshot')
        } finally {
          bitmap.close()
        }
      }
      v.cancelVideoFrameCallback(callback)
      const issue = presentationIssue(times)
      if (issue)
        throw new PresentationFailure(times, v.getVideoPlaybackQuality().droppedVideoFrames, issue)
      if (sdk) player.seek(0.375)
      else v.currentTime = 0.375
      await until(
        () =>
          !v.seeking &&
          Math.abs(v.currentTime - 0.375) < 0.01 &&
          (!sdk || player.playback.state === 'paused'),
        'seek',
      )
      const seeked = read(v)
      await refresh()
      try {
        same(read(v), ramp, (sdk ? 'SDK' : 'Plain') + ' Seek', motion)
      } catch (error) {
        if (!(error instanceof RampFailure) || error.issue !== 'stale') throw error
        // The original sample already failed. Compare alternate readbacks
        // without changing the order or deadline of the acceptance checks.
        // Frame, bitmap, then video after two more animation callbacks.
        // + matches the target, - matches the old picture, x other, . unavailable.
        const compare = (source) => {
          try {
            same(read(source), ramp, 'Diagnostic', motion)
            return '+'
          } catch (mismatch) {
            if (!(mismatch instanceof RampFailure)) return '.'
            return mismatch.issue === 'stale' ? '-' : 'x'
          }
        }
        let sample, bitmap
        let viaFrame = '.',
          viaBitmap = '.'
        try {
          sample = new VideoFrame(v)
          viaFrame = compare(sample)
        } catch {
          // A native video may be drawable without WebCodecs access.
        } finally {
          sample?.close()
        }
        try {
          bitmap = await createImageBitmap(v)
          viaBitmap = compare(bitmap)
        } catch {
          // Keep the original failure when bitmap creation is unsupported.
        } finally {
          bitmap?.close()
        }
        await refresh()
        const trace = ' ' + viaFrame + viaBitmap + compare(v)
        error.issue += trace
        error.message += trace
        throw error
      }
      const { totalVideoFrames, droppedVideoFrames } = v.getVideoPlaybackQuality()
      if (droppedVideoFrames !== 0) throw Error('Dropped video frames ' + droppedVideoFrames)
      if (sdk) {
        same(initial, ramp, 'SDK preview before refresh')
        same(seeked, ramp, 'SDK seek before refresh', motion)
      }
      return {
        ramp,
        motion,
        initialAlpha: initial[0][3],
        seekRed: seeked[0][0],
        initialRepeat: times[1] === 0,
        callbacks: times.length,
        totalVideoFrames,
        droppedVideoFrames,
      }
    } finally {
      if (callback !== undefined) v.cancelVideoFrameCallback(callback)
      if (url) {
        v.removeAttribute('src')
        v.load()
        v.remove()
        URL.revokeObjectURL(url)
      }
    }
  }
  // Preserve the second observation when the first endpoint failed.
  const results = {}
  const failures = []
  for (const route of pq ? ['xvp', 'bare'] : ['bare', 'xvp']) {
    try {
      results[route] = await observe(route === 'xvp')
    } catch (error) {
      // The installed runner accepts only constant labels, never native errors
      // or pixel data. Preserve full diagnostics locally for Playwright.
      const phase = [
        'Decoder',
        'Dimensions',
        'Output size',
        'Invalid ramp',
        'Motion',
        'Snapshot',
        'Presentation',
        'Seek',
        'Dropped video frames',
        'SDK preview before refresh',
        'SDK seek before refresh',
        'open',
        'play',
        'seek',
      ].find((label) => error.message?.includes(label))
      report?.(
        route +
          ' ' +
          (error instanceof PresentationFailure ? error.summary : (phase ?? 'operation')) +
          (error instanceof RampFailure ? ' ' + error.issue : ''),
      )
      failures.push(route + ' ' + error.message)
    }
  }
  if (failures.length) throw Error(failures.join(' / '))
  const { bare, xvp } = results
  same(xvp.ramp, bare.ramp, 'Against video element')
  same(xvp.motion, bare.motion, 'Motion against video element')
  return { hints, bare, xvp }
}

export function dynamicDifference(results, route) {
  const values = results.map((r) => [...r[route].ramp, ...r[route].motion].flat())
  return Math.max(...values[0].map((v, i) => Math.abs(values[1][i] - v)))
}
