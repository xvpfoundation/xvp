// These functions execute in a fresh browser context per case. Keep the production
// player free of test hooks and observe its actual outputs at the DOM boundary.
export function instrument() {
  // Measure upstream of a zero-gain sink. Muting the player itself would
  // invalidate the silence, volume, seek and synchronization checks.
  const connect = AudioNode.prototype.connect
  AudioNode.prototype.connect = function (destination, ...args) {
    if (!(destination instanceof AudioDestinationNode))
      return connect.call(this, destination, ...args)
    const sink = this.context.createGain()
    sink.gain.value = 0
    if (this instanceof GainNode) {
      window.meter = this.context.createAnalyser()
      connect.call(this, window.meter)
    }
    connect.call(this, sink, ...args)
    return connect.call(sink, destination)
  }

  // Route native media through the same silent graph before playback can
  // start, including replacement elements after a live reconnect.
  const play = HTMLMediaElement.prototype.play
  const meters = new WeakMap()
  let audio
  window.videoMeter = (video) => meters.get(video)
  window.prepareMeter = (video) => {
    if (!meters.has(video)) {
      audio ??= new AudioContext()
      const meter = audio.createAnalyser()
      audio.createMediaElementSource(video).connect(meter).connect(audio.destination)
      meters.set(video, meter)
    }
    return meters.get(video)
  }
  HTMLMediaElement.prototype.play = function () {
    try {
      if (!meters.has(this)) void window.prepareMeter(this).context.resume()
    } catch (error) {
      this.muted = true
      return Promise.reject(error)
    }
    return play.call(this)
  }
}

export async function probe(item) {
  // The player keeps its controls and its picture in a shadow root.
  const element = document.querySelector('xvp-player')
  const $ = (selector) =>
    document.querySelector(selector) ?? element.shadowRoot.querySelector(selector)
  const text = (selector) => $(selector).textContent
  const state = () => text('#state')
  /** The canvas that files draw into. A stream has a video element. */
  const screen = () => $('#screen canvas')
  const clock = () => performance.now()
  const frame = () => new Promise((resolve) => requestAnimationFrame(resolve))
  const metrics = {}
  const recent = []
  let firstDrop
  let stopWaiting
  let stopTiming
  let stopEvents
  let failureEvents
  function timeFirstFrame(start) {
    // A file draws a VideoFrame into the player canvas. MSE presents through
    // a video element and can deliver its first picture after readiness.
    const prototype = CanvasRenderingContext2D.prototype
    const draw = prototype.drawImage
    let video, callback
    const observer = new MutationObserver(() => {
      const current = $('video')
      if (!current?.requestVideoFrameCallback || video === current) return
      if (video) video.cancelVideoFrameCallback(callback)
      video = current
      callback = video.requestVideoFrameCallback(record)
    })
    function stop() {
      observer.disconnect()
      if (video) video.cancelVideoFrameCallback(callback)
      if (prototype.drawImage === timedDraw) prototype.drawImage = draw
    }
    function record() {
      metrics.firstFrameMs = Math.round(clock() - start)
      stop()
    }
    function timedDraw(source, ...args) {
      draw.call(this, source, ...args)
      if (source instanceof VideoFrame && this.canvas.isConnected) record()
    }
    observer.observe(element.shadowRoot, { childList: true, subtree: true })
    prototype.drawImage = timedDraw
    return stop
  }
  const result = (status, reason) => ({
    status,
    reason,
    ...metrics,
    ...(firstDrop ? { firstDrop } : {}),
  })
  const check = (condition, message) => {
    if (!condition) throw Error(message)
  }
  async function until(predicate, timeout, message) {
    const end = clock() + timeout
    do {
      await frame()
      if (state() === 'error') throw Error(text('#audio-warning'))
      if (predicate()) return
    } while (clock() < end)
    throw Error(message + ' (' + state() + ')')
  }
  async function recover() {
    $('#sample').click()
    await until(
      () => state() === 'paused' && text('#name') === 'Night Signal' && +text('#frames') > 0,
      5000,
      'Sample failed to reopen',
    )
  }
  const thumb = document.createElement('canvas')
  thumb.width = 100
  thumb.height = 50
  const ctx = thumb.getContext('2d', { willReadFrequently: true })
  function picture() {
    const source = $('video') ?? screen()
    ctx.drawImage(source, 0, 0, 100, 50)
    const { data } = ctx.getImageData(0, 0, 100, 50)
    let bits = 0
    for (let bit = 0; bit < 5; bit++) if (data[4 * (202 + 5 * bit)] > 128) bits |= 1 << bit
    return { data, time: bits / 4 }
  }
  function difference(a, b) {
    let total = 0
    for (let i = 0; i < a.length; i += 4) total += Math.abs(a[i] - b[i])
    return total
  }
  function peakReader(meter) {
    const samples = new Float32Array(meter.fftSize)
    return () => {
      meter.getFloatTimeDomainData(samples)
      let level = 0
      for (const sample of samples) level = Math.max(level, Math.abs(sample))
      return level
    }
  }
  async function observe() {
    if (item.video === 'none') {
      const readPeak = peakReader(window.meter)
      await until(
        () => {
          metrics.peak = Math.max(metrics.peak ?? 0, +readPeak().toFixed(5))
          return metrics.peak > 0.001 && element.currentTime > 0.5
        },
        4000,
        'No audio progression',
      )
      check(+text('#frames') === 0, 'Audio-only playback produced video frames')
      return
    }
    let video = $('video')
    let meter = video && !video.muted ? window.videoMeter(video) : window.meter
    check(meter, 'Missing audio meter')
    let readPeak = peakReader(meter)
    const first = picture()
    const start = clock()
    let delta = 0,
      peak = 0,
      changed = false
    const windowMs =
      item.soakMs ||
      ({ 'one-fps': 1450, 'audio-delay': 1300, 'audio-ends-first': 2300 }[item.id] ?? 800)
    let previous = first.data
    let lastMotion = start
    let lastSound = start
    const waiting = () => metrics.bufferingEvents++
    if (item.soakMs && video) {
      // Polling can miss a brief background transition. Distinguish a JS
      // request (including the demo visibility handler) from a pause event
      // with no corresponding page call. Never collect stacks or URLs.
      const events = []
      // Attach only on failure, keeping periodic snapshots compact.
      failureEvents = events
      const record = (type) => {
        events.push({
          wallMs: Date.now(),
          type,
          visible: !document.hidden,
          mediaTime: video.currentTime,
        })
        if (events.length > 32) events.shift()
      }
      const controller = new AbortController()
      for (const type of [
        'visibilitychange',
        'freeze',
        'resume',
        'play',
        'playing',
        'pause',
        'waiting',
        'stalled',
        'ended',
        'error',
      ]) {
        for (const root of [document, element.shadowRoot])
          root.addEventListener(
            type,
            (event) => {
              if (event.target === video || event.target === document) record(type)
            },
            { capture: true, signal: controller.signal },
          )
      }
      const options = { signal: controller.signal }
      navigator.mediaDevices?.addEventListener(
        'devicechange',
        () => record('devicechange'),
        options,
      )
      meter.context.addEventListener('sinkchange', () => record('sinkchange'), options)
      meter.context.addEventListener(
        'statechange',
        () => record('audio-' + meter.context.state),
        options,
      )
      const media = HTMLMediaElement.prototype
      const originalPause = media.pause
      media.pause = function () {
        if (this === video) record('pause-call')
        return originalPause.call(this)
      }
      stopEvents = () => {
        media.pause = originalPause
        controller.abort()
      }
      metrics.bufferingEvents = 0
      metrics.elementReplacements = 0
      video.addEventListener('waiting', waiting)
      stopWaiting = () => video?.removeEventListener('waiting', waiting)
    }
    let nextSample = 0
    let lastSample = 0
    const initialPosition = video?.currentTime
    let tailSeen = false
    do {
      await new Promise((resolve) => setTimeout(resolve, 50))
      if (state() === 'error') throw Error(text('#audio-warning'))
      if (stopWaiting) {
        const active = $('video')
        if (active && active !== video) {
          stopWaiting()
          video = active
          video.addEventListener('waiting', waiting)
          metrics.elementReplacements++
        }
        // A replacement may be attached before play() connects the meter.
        // Keep both gap clocks running while it has no output.
        const currentMeter = active && (active.muted ? window.meter : window.videoMeter(active))
        if (currentMeter !== meter) {
          meter = currentMeter
          readPeak = meter && peakReader(meter)
        }
      }
      const visible =
        !stopWaiting || (video.isConnected && video.readyState >= video.HAVE_CURRENT_DATA)
      const current = visible ? picture() : { data: previous, time: first.time }
      delta = Math.max(delta, difference(first.data, current.data))
      changed ||= current.time > first.time
      const level = readPeak?.() ?? 0
      if (item.soakMs) {
        const now = clock()
        metrics.maxSampleGapMs = Math.max(
          metrics.maxSampleGapMs ?? 0,
          Math.round(now - start - lastSample),
        )
        lastSample = now - start
        metrics.maxMotionGapMs = Math.max(metrics.maxMotionGapMs ?? 0, Math.round(now - lastMotion))
        metrics.maxSoundGapMs = Math.max(metrics.maxSoundGapMs ?? 0, Math.round(now - lastSound))
        const moved = visible && difference(previous, current.data) > 500
        previous = current.data
        metrics.observedMs = Math.round(now - start)
        recent.push({
          elapsedMs: metrics.observedMs,
          wallMs: Date.now(),
          state: state(),
          visible: !document.hidden,
          mediaTime: video?.currentTime,
          paused: video?.paused,
          seeking: video?.seeking,
          ended: video?.ended,
          bufferedEnd: video?.buffered.length
            ? video.buffered.end(video.buffered.length - 1)
            : undefined,
          dropped: video?.getVideoPlaybackQuality().droppedVideoFrames,
          ready: video?.readyState,
          frames: video?.getVideoPlaybackQuality().totalVideoFrames,
          audioTime: meter?.context.currentTime,
          audioState: meter?.context.state,
          level: +level.toFixed(5),
          moved,
        })
        if (recent.length > 120) recent.shift()
        // The UI can redraw its counters later or replace an element before
        // the next sample. Keep the 2 s preceding the first native drop.
        if (!firstDrop && recent.at(-1).dropped > 0) firstDrop = recent.slice(-41)
        if (now - start >= nextSample || now - start >= windowMs) {
          const sample = {
            ...metrics,
            frames: +text('#frames'),
            drops: +text('#drops'),
            retries: +text('#retries'),
          }
          if (video) {
            const ranges = video.buffered
            sample.playheadMs = Math.round((video.currentTime - initialPosition) * 1000)
            if (ranges.length) {
              sample.bufferSpanMs = Math.round(
                (ranges.end(ranges.length - 1) - ranges.start(0)) * 1000,
              )
              sample.aheadMs = Math.round(
                (ranges.end(ranges.length - 1) - video.currentTime) * 1000,
              )
            }
          }
          await window.recordPlaybackSample(sample)
          nextSample = (Math.floor((now - start) / 30000) + 1) * 30000
        }
        check(metrics.maxSampleGapMs < 3000, 'Live observation suspended for three seconds')
        check(
          now - lastMotion < 3000,
          video?.paused && !video.ended
            ? 'Playback paused during live soak'
            : 'Frozen picture during live soak',
        )
        check(now - lastSound < 3000, 'Missing sound during live soak')
        if (moved) lastMotion = now
        if (level > 0.001) lastSound = now
      }
      peak = Math.max(peak, level)
      const position = element.currentTime
      if (item.id === 'audio-delay' && position < 0.45)
        check(level < 0.001, 'Delayed audio played too early')
      if (item.id === 'audio-ends-first' && position > 1.8) {
        check(level < 0.001, 'Stale audio after track ended')
        tailSeen = true
      }
    } while (item.soakMs ? lastSample < windowMs : clock() - start < windowMs)
    stopWaiting?.()
    stopWaiting = undefined
    if (item.id === 'audio-ends-first') check(tailSeen, 'Picture stalled at the audio endpoint')
    metrics.peak = +peak.toFixed(5)
    metrics.frames = +text('#frames')
    metrics.drops = +text('#drops')
    metrics.motion = item.stamped ? changed : delta > 500
    check(metrics.frames >= 2, 'No frame progression')
    check(
      metrics.motion === (item.expect !== 'freeze'),
      metrics.motion ? 'Freeze control moved' : 'Picture did not advance',
    )
    const audible = item.audio !== 'none' && item.expect !== 'mute' && !text('#audio-warning')
    const signal = peak > 0.001
    check(signal === audible, audible ? 'No audio signal' : 'Unexpected audio signal')
  }
  function paused() {
    const button = $('#play')
    return (
      state() === 'paused' &&
      !button.disabled &&
      button.ariaLabel === 'Play' &&
      ($('video')?.paused ?? true)
    )
  }
  async function pause() {
    // This is a toggle. A tab switch can already have paused the demo, or a
    // delayed observation can outlive a short file. Never resume or replay it.
    const button = $('#play')
    check(
      !button.disabled && button.ariaLabel === 'Pause',
      'Playback interrupted before pause (' + state() + ', ' + button.ariaLabel + ')',
    )
    button.click()
    // The animation callback for the probe can precede the player's render.
    let settled = 0
    await until(
      () => {
        settled = paused() ? settled + 1 : 0
        return settled >= 2
      },
      2000,
      'Pause failed',
    )
  }
  async function seek() {
    const input = $('#seek')
    check(!input.disabled, 'Seeking unavailable')
    const target = 3.25
    const video = $('video')
    const frames = +text('#frames')
    const initial = item.video === 'none' ? undefined : picture()
    // We write the slider ourselves. Require independent evidence from the
    // media element or the canvas. Audio-only files have neither, so wait for
    // the player to publish its accessible playhead after the scrub.
    let published = false
    let progress
    if (!video && !initial) {
      progress = new MutationObserver(() => (published = true))
      progress.observe(input, { attributes: true, attributeFilter: ['aria-valuetext'] })
    }
    const moved = () => {
      if (video) return !video.seeking && Math.abs(video.currentTime - target) < 0.15
      return initial ? +text('#frames') > frames : published
    }
    const start = clock()
    try {
      input.valueAsNumber = target
      input.dispatchEvent(new Event('input'))
      input.dispatchEvent(new Event('change'))
      await until(
        () => paused() && Math.abs(element.currentTime - target) < 0.15 && moved(),
        6000,
        'Seek timed out',
      )
    } finally {
      progress?.disconnect()
    }
    metrics.seekClockMs = Math.round(clock() - start)
    // The element can finish seeking before the compositor presents its picture.
    // Keep the original deadline and include presentation lag in the measured seek.
    if (initial) {
      metrics.staleSeekFrames = 0
      const deadline = Math.min(start + 6000, clock() + 500)
      for (;;) {
        await frame()
        check(paused(), 'Playback resumed during paused seek (' + state() + ')')
        const after = picture()
        if (item.stamped) metrics.pictureSeconds = after.time
        const matched = item.stamped
          ? Math.abs(after.time - target) <= 0.25
          : difference(initial.data, after.data) > 500
        if (matched) break
        metrics.staleSeekFrames++
        check(
          clock() < deadline,
          item.stamped
            ? 'Seek landed at ' + after.time + 's instead of ' + target + 's'
            : 'Seek left stale pixels',
        )
      }
    }
    metrics.seekMs = Math.round(clock() - start)
  }
  async function checkSeekAudio() {
    // Start from a silent analyser so pre-seek samples cannot satisfy the check.
    const readPeak = peakReader(window.meter)
    await until(() => readPeak() < 0.001, 1000, 'Sound continued while paused')
    $('#play').click()
    await until(
      () => {
        if (state() !== 'playing' || element.currentTime <= 3.36) return false
        metrics.seekPeak = +readPeak().toFixed(5)
        return metrics.seekPeak > 0.001
      },
      2500,
      'Missing audio after seek',
    )
  }
  // Each probe owns a fresh page. Trace only the player's canvas so this
  // measurement never counts the lab's own thumbnail reads as presentations.
  let draws = 0,
    mismatch
  if (item.cadence) {
    // Estimate the browser's callback budget before starting the decoder.
    // Keep throttled runs subject to the same strict timestamp checks.
    const start = await frame()
    let end = start
    for (let i = 0; i < 18; i++) end = await frame()
    if (end > start) metrics.idleCallbackHz = +(18000 / (end - start)).toFixed(1)
    const canvas = screen().getContext('2d')
    const draw = canvas.drawImage
    // Keep only the first few draws. They can straddle audio startup
    // and the change from an unmeasured to a measured display clock.
    metrics.initialPictures = []
    canvas.drawImage = function (source, ...args) {
      draw.call(this, source, ...args)
      if (!(source instanceof VideoFrame)) return
      const ordinal = Math.round((source.timestamp * item.cadenceFps) / 1e6)
      if (draws < 12) {
        const audio = window.meter?.context
        metrics.initialPictures.push({
          ordinal,
          wallMs: clock(),
          audioMs: audio && audio.currentTime * 1000,
          latencyMs: audio && (audio.outputLatency || audio.baseLatency || 0) * 1000,
        })
      }
      if (ordinal !== draws && !mismatch) mismatch = 'Expected frame ' + draws + ', drew ' + ordinal
      draws++
    }
  }
  async function cadence() {
    const expected = 6 * item.cadenceFps
    // Measure the demo's work separately from the frame oracle. Observe
    // only these nodes so timeline and subtitle updates cannot skew counts.
    metrics.counterWrites = 0
    metrics.controlWrites = 0
    const changes = new MutationObserver((records) => {
      for (const record of records) {
        if (record.type === 'attributes') metrics.controlWrites++
        else metrics.counterWrites++
      }
    })
    for (const id of ['frames', 'drops', 'frame-summary', 'drop-summary'])
      changes.observe($('#' + id), { childList: true })
    for (const id of ['cc', 'pip', 'go-live'])
      changes.observe($('#' + id), { attributes: true, attributeFilter: ['hidden', 'disabled'] })
    // Avoid synchronous readbacks during playback. Check the last picture once.
    const readPeak = peakReader(window.meter)
    const start = clock()
    let last = start,
      callbacks = 0,
      gap = 0,
      peak = 0
    await until(
      () => {
        const now = clock()
        callbacks++
        gap = Math.max(gap, now - last)
        last = now
        peak = Math.max(peak, readPeak())
        return state() === 'ended'
      },
      12000,
      'Full clip did not end',
    )
    changes.disconnect()
    if (last > start) metrics.playbackCallbackHz = +((callbacks * 1000) / (last - start)).toFixed(1)
    metrics.maxRefreshGapMs = +gap.toFixed(2)
    metrics.frames = +text('#frames')
    metrics.drops = +text('#drops')
    metrics.draws = draws
    metrics.peak = +peak.toFixed(5)
    metrics.pictureSeconds = picture().time
    check(peak > 0.001 && metrics.pictureSeconds >= 5.5, 'Missing audio or final picture')
    check(!mismatch, mismatch)
    check(
      text('#frames') === text('#frame-summary') && text('#drops') === text('#drop-summary'),
      'Final frame counters disagree',
    )
    check(
      draws === expected && metrics.frames === expected && metrics.drops === 0,
      'Incomplete frame sequence',
    )
    return result('pass', 'All ' + expected + ' frames drawn in order')
  }
  try {
    if (item.software && item.protocol === 'file') $('#decode-mode').value = 'software'
    $('#url-open').click()
    $('#url').value = new URL(item.path, location.href).href
    $('#protocol').value = item.protocol
    const start = clock()
    if (item.video !== 'none' && item.expect !== 'reject') stopTiming = timeFirstFrame(start)
    $('#url-dialog form').requestSubmit()
    const end = start + 18000
    while ($('#url-dialog').open && clock() < end) {
      check(!$('#url').validationMessage, $('#url').validationMessage)
      await frame()
    }
    // Playlist resolution is asynchronous. Let the new player paint its state
    // before accepting a paused state left over from the previous source.
    await frame()
    while (!['paused', 'error'].includes(state()) && clock() < end) await frame()
    if (state() === 'error') {
      // The recovery sample can draw a new frame before this probe returns.
      stopTiming?.()
      const reason = text('#audio-warning')
      check(reason && !/timed out/i.test(reason), reason || 'Empty error')
      check(text('#status') && !text('#retry').hidden, 'The player does not say that it failed')
      await recover()
      if (item.expect === 'reject') {
        if (item.id === 'oversize') check(reason.includes('64 MiB'), reason)
        if (item.id === 'missing') check(reason.includes('404'), reason)
        if (['garbage', 'truncated'].includes(item.id))
          check(/media header|known duration/.test(reason), reason)
        return result('control', reason)
      }
      return result(
        /^Unsupported (video|audio) (codec|configuration)/.test(reason) ? 'unsupported' : 'fail',
        reason,
      )
    }
    check(
      !$('#url-dialog').open && state() === 'paused' && text('#name') === location.host,
      'Open timed out',
    )
    if (item.id === 'playlist')
      check(
        $('#entry').options.length === 2 && /hls/i.test(text('#demuxer')),
        'Expected two M3U entries and HLS playback',
      )
    if (item.id === 'dash')
      check(text('#demuxer') === 'DASH · Rust', 'Rust DASH playback did not start')
    check(item.expect !== 'reject', 'Invalid media was accepted')
    metrics.readyMs = Math.round(clock() - start)
    metrics.decoder = text('#decoder')
    // Joining between key pictures must not cost the platform decoder.
    if (item.id === 'live-join' && 'chrome' in window)
      check(metrics.decoder.startsWith('WebCodecs'), 'Joined broadcast fell back to software video')
    if (item.protocol === 'file') {
      if (item.software) check(metrics.decoder === 'FFmpeg · WASM', 'Software decoder not selected')
      const canvas = screen()
      if (item.video !== 'none') metrics.size = [canvas.width, canvas.height]
      metrics.duration = element.duration
      if (item.id === 'nonzero-start' || item.container === 'ivf' || item.video === 'none')
        check(Math.abs(metrics.duration - 6) < 0.2, 'Incorrect duration ' + metrics.duration + 's')
      if (item.id === 'odd-size')
        check(
          canvas.width === 481 && canvas.height === 271,
          'Padding changed the visible dimensions',
        )
      if (item.id === 'rotated')
        check(canvas.width === 270 && canvas.height === 480, 'Incorrect rotation dimensions')
      if (item.id === 'anamorphic')
        check(canvas.width === 640 && canvas.height === 270, 'Incorrect aspect ratio')
    }
    const video = $('video')
    if (item.live && !video)
      check($('#timeline').hidden && $('#go-live').disabled, 'Unseekable broadcast offered replay')
    const subtitles = item.id.startsWith('captions-')
    if (subtitles || item.id === 'audio-tracks') {
      const picker = $(subtitles ? '#text-track' : '#audio-track')
      check(picker.options.length >= 2, 'Missing track options')
      picker.selectedIndex = 1
      picker.dispatchEvent(new Event('change'))
      if (!subtitles) {
        await until(() => picker.ariaBusy === 'false', 4000, 'Track change did not finish')
        await until(
          () => state() === 'paused' && $('#audio-track').selectedIndex === 1,
          4000,
          'Audio selection did not persist',
        )
      }
    }
    const play = clock()
    if (item.cadence) {
      const schedule = AudioBufferSourceNode.prototype.start
      AudioBufferSourceNode.prototype.start = function (...args) {
        metrics.firstScheduledMs ??= args[0] * 1000
        return schedule.apply(this, args)
      }
    }
    $('#play').click()
    await until(() => state() === 'playing', 5000, 'Playback did not start')
    metrics.playMs = Math.round(clock() - play)
    if (item.cadence) return await cadence()
    await observe()
    if (item.expect === 'recover') {
      await until(
        () =>
          +text('#retries') > 0 &&
          state() === 'playing' &&
          (video
            ? $('video') !== video
            : text('#transport') === 'Rust · WASM' && +text('#frames') > 0),
        15000,
        'No recovery',
      )
      metrics.retries = +text('#retries')
      await observe()
    }
    await pause()
    if (item.live && video) {
      // A short stream has no timeline. What can be replayed is a matter of the SDK.
      const { player } = element
      const live = $('#go-live')
      check(player.playback.liveWindow && !live.hidden, 'Live replay unavailable')
      const bounds = (ranges) =>
        Array.from({ length: Math.min(ranges.length, 8) }, (_, i) => [
          ranges.start(i),
          ranges.end(i),
        ])
      const snapshot = () => {
        const range = player.playback.liveWindow
        return {
          current: video.currentTime,
          seeking: video.seeking,
          paused: video.paused,
          ready: video.readyState,
          window: [range.start, range.end],
          seekable: bounds(video.seekable),
          buffered: bounds(video.buffered),
          disabled: live.disabled,
        }
      }
      const replay = {
        setLiveSeekableRange: Boolean(window.MediaSource?.prototype.setLiveSeekableRange),
        start: snapshot(),
      }
      metrics.replay = replay
      const [windowStart, windowEnd] = replay.start.window
      check(windowEnd > windowStart && Number.isFinite(windowEnd), 'Invalid live window')
      check(replay.start.current > windowStart + 0.3, 'No history to rewind')
      const settled = () =>
        video.paused && !video.seeking && video.readyState >= HTMLMediaElement.HAVE_CURRENT_DATA
      const rewindStart = clock()
      player.seek(windowStart)
      replay.rewindRequested = snapshot()
      try {
        await until(
          () => settled() && Math.abs(video.currentTime - windowStart) < 0.15,
          4000,
          'Live rewind failed',
        )
        replay.rewound = snapshot()
      } catch (error) {
        // A rolling manifest may have evicted the requested time while
        // fetching it. Preserve both ends of the window without hiding a miss.
        replay.rewindFailed = snapshot()
        throw error
      } finally {
        replay.rewindMs = Math.round(clock() - rewindStart)
      }
      player.goLive()
      replay.requested = snapshot()
      // The DASH fixture publishes six seconds at once and polls every 500 ms. HLS
      // wants viewers three segments of two seconds behind the end.
      const offset = 6.5
      try {
        await until(
          () =>
            settled() &&
            video.currentTime > replay.rewound.current + 0.15 &&
            video.currentTime >= windowEnd - offset - 0.1,
          4000,
          'Return to live failed',
        )
      } finally {
        replay.finished = snapshot()
      }
      metrics.replaySeconds = +(windowEnd - windowStart).toFixed(2)
    }
    if (!item.live && item.expect !== 'freeze') await seek()
    if (subtitles)
      await until(
        () => text('[data-xvp-captions]') === 'مرحبا بالعالم',
        4000,
        'Missing Arabic cue after seek',
      )
    metrics.decoder = text('#decoder')
    // FFmpeg would take over without a word.
    if (item.protocol === 'file' && item.video === 'mpeg4' && !item.software)
      check(metrics.decoder.startsWith('XVP video'), 'XVP did not decode the picture itself')
    if (text('#audio-warning')) return result('partial', text('#audio-warning'))
    if (
      (item.protocol === 'file' || (video?.muted && !item.live)) &&
      item.audio !== 'none' &&
      item.id !== 'audio-ends-first' &&
      !['freeze', 'mute'].includes(item.expect)
    )
      await checkSeekAudio()
    if (item.expect === 'freeze' || item.expect === 'mute')
      return result(
        'control',
        item.expect === 'freeze' ? 'Frozen picture detected' : 'Silent track detected',
      )
    return result('pass', item.live ? 'Live playback' : 'Playback and seek')
  } catch (error) {
    if (recent.length) metrics.recent = recent
    if (failureEvents) metrics.events = failureEvents
    return result('fail', error.message)
  } finally {
    stopWaiting?.()
    stopTiming?.()
    stopEvents?.()
  }
}
