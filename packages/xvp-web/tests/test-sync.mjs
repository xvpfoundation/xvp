import assert from 'node:assert/strict'

// Independent players, audio contexts and clocks. Exchange serializable
// samples between two same-origin documents with measured message latency.
export async function checkSync(page, base, delayedRefresh = false, stress = false) {
  const title = base + '/stamped-raw.mp4'
  await page.evaluate(() => {
    const frame = document.createElement('iframe')
    frame.width = '540'
    frame.height = '330'
    frame.src = location.href
    document.body.append(frame)
  })
  await page.waitForFunction(() => window.frames[0].player, null, { timeout: 10000 })
  const second = page.frames()[1]
  if (delayedRefresh)
    await second.evaluate(() => {
      // Delay all display callbacks together, including pending refreshes.
      // The primed audio clock must not depend on the first display tick.
      const refresh = window.requestAnimationFrame.bind(window)
      window.requestAnimationFrame = (callback) =>
        refresh((time) => {
          const wait = window.holdUntil - performance.now()
          if (!(wait > 0)) return callback(time)
          window.lateFrame = true
          setTimeout(() => refresh(callback), wait)
        })
    })
  for (const doc of [page, second]) {
    await doc.evaluate(async (url) => {
      const p = window.player
      p.volume = 0
      await p.open(url, { protocol: 'file' })
      const canvas = document.querySelector('canvas')
      const ctx = new OffscreenCanvas(100, 50).getContext('2d', { willReadFrequently: true })
      window.stamp = () => {
        ctx.drawImage(canvas, 0, 0, 100, 50)
        const pixels = ctx.getImageData(0, 0, 100, 50).data
        let bits = 0
        for (let i = 0; i < 5; i++) if (pixels[4 * (202 + 5 * i)] > 128) bits |= 1 << i
        return bits / 4
      }
      window.channel = new BroadcastChannel('sync-test')
    }, title)
    // Activate each document before a remote play request.
    await doc.click('#play')
    await doc.waitForFunction(() => window.player.playback.currentTime > 0.08, null, {
      timeout: 5000,
    })
    await doc.evaluate(() => window.player.pause())
  }
  await page.evaluate(() => {
    window.sample = window.player.sync.lead('demo_1')
    window.player.seek(1.38)
  })
  await page.waitForFunction(() => window.player.playback.state === 'paused', null, {
    timeout: 5000,
  })
  const first = await page.evaluate(() => window.sample())
  assert.equal(first.position, 1.38)
  const seek = await second.evaluate((message) => {
    const p = window.player
    const f = (window.follow = p.sync.follow('demo_1'))
    for (const bad of [
      { session: 'other' },
      { rate: 0 },
      { sequence: 2 ** 32 },
      { position: -1 },
      { playing: 'false' },
      { duration: 200 },
    ]) {
      if (f.apply({ ...message, ...bad }, 0)) throw Error('Accepted invalid timing')
    }
    if (f.apply(message, 2.1) || f.apply(message, -1)) throw Error('Stale message')
    const result = f.apply(message, 0.5)
    if (f.apply(message, 0)) throw Error('Replay')
    return result
  }, first)
  assert.ok(seek.seek && seek.drift > 0.5)
  const waitPaused = async (position, stamp) => {
    for (const doc of [page, second]) {
      await doc.waitForFunction(
        (t) => {
          const s = window.player.playback
          return s.state === 'paused' && Math.abs(s.currentTime - t) < 0.001
        },
        position,
        { timeout: 5000 },
      )
      assert.equal(await doc.evaluate(() => window.stamp()), stamp)
    }
  }
  await waitPaused(1.38, 1.25)
  await second.evaluate((delay) => {
    window.results = []
    window.channel.onmessage = ({ data }) => {
      const age = Math.max(0, (performance.timeOrigin + performance.now() - data.at) / 1000)
      if (delay && !window.results.length) window.holdUntil = performance.now() + 140
      const result = window.follow.apply(data.sample, age)
      if (result) window.results.push(result)
    }
  }, delayedRefresh)
  await page.evaluate(() => {
    const p = window.player
    window.sendSample = () => {
      const sample = window.sample()
      if (sample)
        window.channel.postMessage({ sample, at: performance.timeOrigin + performance.now() })
    }
    p.playbackRate = 1.25
    p.play()
    window.sendSample()
    window.timer = setInterval(window.sendSample, 80)
  })
  await second.waitForFunction(() => window.player.playback.currentTime > 1.8, null, {
    timeout: 5000,
  })
  const run = await page.evaluate(async () => {
    const observations = []
    const other = window.frames[0]
    for (let i = 0; i < 18; i++) {
      await new Promise((resolve) => setTimeout(resolve, 50))
      observations.push([
        window.player.playback.currentTime,
        other.player.playback.currentTime,
        window.stamp(),
        other.stamp(),
      ])
    }
    clearInterval(window.timer)
    window.player.pause()
    window.player.seek(4.38)
    return observations
  })
  assert.ok(run.at(-1)[1] - run[0][1] > 0.95)
  const drift = Math.max(...run.map(([a, b]) => Math.abs(a - b)))
  assert.ok(drift <= 0.12, 'Unstable clocks ' + JSON.stringify(run))
  for (const [a, b, left, right] of run) {
    assert.ok(
      Math.abs(left - right) <= 0.25 && Math.abs(a - left) < 0.35 && Math.abs(b - right) < 0.35,
      JSON.stringify(run),
    )
  }
  const results = await second.evaluate(() => window.results)
  if (delayedRefresh) assert.equal(await second.evaluate(() => window.lateFrame), true)
  assert.ok(results.length >= 8)
  assert.ok(!results.some((r) => r.seek), 'Unexpected correction ' + JSON.stringify(results))
  await page.waitForFunction(() => window.player.playback.state === 'paused', null, {
    timeout: 5000,
  })
  await page.evaluate(() => window.sendSample())
  await waitPaused(4.38, 4.25)
  // Now use direct delivery. A guest joins mid-play after 200 ms of
  // simulated transit. It must seek forward, then ignore an older sample.
  await page.evaluate(() => {
    const p = window.player
    p.playbackRate = 1
    p.play()
  })
  await page.waitForFunction(() => window.player.playback.currentTime > 4.55, null, {
    timeout: 5000,
  })
  const delayed = await page.evaluate(async (delay) => {
    const other = window.frames[0]
    const before = window.sample()
    const sample = window.sample()
    const at = performance.now()
    await new Promise((resolve) => setTimeout(resolve, 200))
    // Hold only the guest display. Decoder replies and the leader keep
    // running. The playhead must not advance in the middle of a refill.
    if (delay) other.holdUntil = other.performance.now() + 420
    const result = other.follow.apply(sample, (performance.now() - at) / 1000)
    if (other.follow.apply(before, 0)) throw Error('Reordered sample')
    if (delay) {
      const initial = other.player.playback
      const trace = (window.joinTrace = { first: initial.currentTime, count: 0 })
      const probe = () => {
        const { presented, currentTime, state } = other.player.playback
        if (presented > initial.presented) return clearInterval(window.joinTimer)
        trace.count++
        if (currentTime !== initial.currentTime) trace.early ??= { state, currentTime }
      }
      // The picture can appear within 10 ms: it does not wait for the display.
      window.joinTimer = setInterval(probe)
      probe()
    }
    return result
  }, delayedRefresh)
  assert.ok(delayed.seek && delayed.drift >= 0.35)
  await second.waitForFunction(() => window.player.playback.currentTime > 5.1, null, {
    timeout: 5000,
  })
  const joined = await page.evaluate(() => {
    const other = window.frames[0]
    if (window.joinTrace) {
      clearInterval(window.joinTimer)
      if (window.joinTrace.early || other.player.playback.presented < 2)
        throw Error('Playhead before the first picture ' + JSON.stringify(window.joinTrace))
    }
    return [
      window.stamp(),
      other.stamp(),
      window.player.playback.currentTime,
      other.player.playback.currentTime,
    ]
  })
  assert.ok(
    Math.abs(joined[0] - joined[1]) <= 0.25 && Math.abs(joined[2] - joined[3]) <= 0.2,
    JSON.stringify(joined),
  )
  await second.evaluate(() => window.player.pause())
  await page.evaluate(() => window.player.pause())
  await second.evaluate(async (url) => {
    window.channel.close()
    const p = window.player
    const sample = {
      session: 'demo_1',
      sequence: 500,
      duration: p.playback.duration,
      position: 1,
      rate: 1,
      playing: true,
    }
    if (window.follow.apply(sample, 0)) throw Error('Ignored local control')
    const old = p.sync.follow('demo_1')
    const active = p.sync.follow('demo_2')
    old.stop()
    if (old.apply(sample, 0)) throw Error('Old follower')
    const next = { ...sample, session: 'demo_2' }
    const res = active.apply(next, 0.25)
    if (!res?.seek || Math.abs(p.playback.currentTime - 1.25) > 0.05)
      throw Error('No delay correction')
    await p.open(url, { protocol: 'file' })
    if (active.apply({ ...next, sequence: 501 }, 0)) throw Error('Old source')
    const current = p.sync.follow('demo_3')
    current.stop()
    if (current.apply({ ...next, session: 'demo_3' }, 0)) throw Error('Stopped follower')
    const teardown = p.sync.follow('demo_4')
    const report = await p.shutdown()
    if (report.forcedWorkers || teardown.apply({ ...next, session: 'demo_4' }, 0))
      throw Error('Shutdown')
  }, title)
  // Join half a minute in, where the reader holds no data yet.
  const input = { url: base + '/minute.mp4', stress }
  await page.evaluate(async (options) => {
    const { url } = options
    window.channel.close()
    await window.player.open(url, { protocol: 'file' })
    if (window.sample()) throw Error('Stale leader')
    // A cold reader can add another quarter second after delivery. Use
    // a known clock and delay the bytes, independently of message latency.
    const p = window.player
    const bytes = new Uint8Array(await (await fetch(url)).arrayBuffer())
    window.coldDrift = []
    window.coldTiming = []
    // Observe every worker from its first message, including the ones the
    // player prepares ahead of a seek. Listeners added later would run after
    // the SDK's own.
    const send = Worker.prototype.postMessage
    const watched = new WeakSet()
    let onPost, onReply
    Worker.prototype.postMessage = function (...args) {
      if (!watched.has(this)) {
        watched.add(this)
        this.addEventListener('message', ({ data }) => onReply?.(this, data), true)
      }
      return onPost ? onPost(this, ...args) : send.apply(this, args)
    }
    const frames = new WeakMap()
    const close = VideoFrame.prototype.close
    let received = 0,
      closed = 0,
      duplicate = 0,
      peak = 0
    VideoFrame.prototype.close = function () {
      if (frames.has(this)) {
        if (frames.get(this)) closed++
        else duplicate++
        frames.set(this, false)
      }
      return close.call(this)
    }
    for (const [staggered, holdMs, stallMs = 0, requestMs = 0, replace = false] of [
      [false, 260],
      [true, 260],
      [true, 750],
      [true, 260, 145],
      [true, 750, 145],
      [true, 750, 145, 4],
      [true, 1200, 145, 8],
      ...(options.stress ? [[true, 1300, 145, 10]] : []),
      [true, 750, 0, 0, true],
    ]) {
      let release = 0,
        held = false
      const timings = {}
      const mark = (name) => {
        if (timings[name] === undefined) timings[name] = Math.round(performance.now() - at)
      }
      await p.open(
        {
          size: bytes.length,
          async read(offset, count, signal) {
            if (release === undefined) {
              mark('requested')
              release = performance.now() + holdMs
            }
            const delay = release - performance.now()
            if (delay > 0) {
              held = true
              await new Promise((resolve) => setTimeout(resolve, delay))
            }
            signal.throwIfAborted()
            if (release) mark('bytes')
            return bytes.subarray(offset, offset + count)
          },
        },
        { protocol: 'file', software: staggered },
      )
      const guest = p.sync.follow('held')
      const progress = []
      const observe = (event) => {
        const { state, currentTime, dropped } = p.playback
        if (progress.length === 24) progress.shift()
        progress.push([
          event,
          Math.round(performance.now() - at),
          state,
          Math.round(currentTime * 1000),
          pictures,
          dropped,
        ])
      }
      // Pause the video reader after two queued frames. Audio may now
      // prime before a third picture arrives on a busy decoder.
      let replacement,
        video,
        pictures = 0,
        peakBatch = 0,
        splitPending = false,
        continued = false,
        holds = 0,
        heldVideo = false
      if (staggered) {
        onReply = (worker, data) => {
          if (worker !== video) return
          if (data.value instanceof VideoFrame) {
            peakBatch = Math.max(peakBatch, 1 + (data.extra?.length ?? 0))
            if (splitPending) continued = true
            splitPending = Boolean(data.more)
          }
          for (const frame of [data.value, ...(data.extra ?? [])]) {
            if (!(frame instanceof VideoFrame)) continue
            received++
            peak = Math.max(peak, received - closed)
            frames.set(frame, true)
            if (frame.timestamp >= 31000000) {
              pictures++
              mark('picture')
            }
          }
          // Replace before the SDK gets the first half of a split
          // refill. The second message is still in flight.
          if (replace && !replacement && data.more) replacement = p.open(url, { protocol: 'file' })
        }
        onPost = (worker, job, ...rest) => {
          if (replacement) return send.call(worker, job, ...rest)
          if (job?.track === 'video') {
            mark('video')
            video = worker
          }
          const request =
            worker === video &&
            (job === null || job === 'refill' || job === 'refill3' || job === 'refill4')
          if (request && pictures >= 2 && !heldVideo) {
            holds = pictures
            heldVideo = true
            setTimeout(() => {
              observe('release')
              send.call(worker, job, ...rest)
              // The next display callback can arrive ahead of the
              // worker responses queued during a long UI task.
              const end = performance.now() + stallMs
              while (performance.now() < end) {
                // Deliberate main-thread stall.
              }
            }, 65)
            return
          }
          if (request && heldVideo && requestMs) {
            setTimeout(() => send.call(worker, job, ...rest), requestMs)
            return
          }
          send.call(worker, job, ...rest)
        }
      }
      const at = performance.now()
      release = undefined // Arm on the first read, even after a slow worker startup.
      const result = guest.apply(
        {
          session: 'held',
          sequence: 1,
          duration: p.playback.duration,
          position: 31,
          rate: 1,
          playing: true,
        },
        0,
      )
      if (!result?.seek) throw Error('Missing remote seek')
      // A refresh can run between the two transfers. Keep observing the retiring reader.
      while (
        (replace
          ? !replacement || splitPending
          : p.playback.currentTime < 31.6 || p.playback.state !== 'playing') &&
        performance.now() - at < 4000
      ) {
        await new Promise((resolve) => requestAnimationFrame(resolve))
        observe('display')
      }
      const elapsed = (performance.now() - at) / 1000
      const coldGap = 31 + elapsed - p.playback.currentTime
      onPost = onReply = undefined
      if (replace) {
        if (!replacement || !held || holds !== 2 || peakBatch < 2 || peakBatch > 4)
          throw Error('Missed replacement during refill')
        await replacement
        if (!continued || splitPending) throw Error('Lost second transfer during replacement')
        if (p.playback.currentTime !== 0 || p.playback.state !== 'paused')
          throw Error('Stale join after replacement')
        continue
      }
      if (
        staggered !== heldVideo ||
        (staggered && holds !== 2) ||
        peakBatch > 4 ||
        (requestMs > 0 && (peakBatch < 2 || !continued)) ||
        !held ||
        p.playback.state !== 'playing' ||
        Math.abs(coldGap) > 0.2 ||
        Math.abs(window.stamp() - (p.playback.currentTime % 6)) > 0.35
      )
        throw Error(
          'Cold join ' +
            JSON.stringify({
              held,
              staggered,
              heldVideo,
              peakBatch,
              continued,
              timings,
              holds,
              holdMs,
              stallMs,
              requestMs,
              progress,
              pictures,
              coldGap,
              elapsed,
              state: p.playback.state,
            }),
        )
      window.coldDrift.push(Math.round(coldGap * 1000))
      if (staggered) {
        window.coldTiming.push({ holdMs, requestMs, ...timings, start: Math.round(elapsed * 1000) })
      }
    }
    await window.player.shutdown()
    Worker.prototype.postMessage = send
    VideoFrame.prototype.close = close
    window.joinFrames = { received, closed, duplicate, peak }
    // At most two retained pictures when asking for up to seven more.
    if (!received || received !== closed || duplicate || peak > 9)
      throw Error('Join frame ownership ' + JSON.stringify(window.joinFrames))
  }, input)
  console.log(
    'Passed two-player sync, max drift',
    Math.round(drift * 1000),
    'ms, delayed join',
    Math.round((joined[2] - joined[3]) * 1000),
    'ms, cold join',
    await page.evaluate(() => window.coldDrift.join('/')),
    'ms, stamps, transport, local override and retirement',
    await page.evaluate(() => window.joinFrames),
  )
}
