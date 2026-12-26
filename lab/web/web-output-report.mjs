// Reads what web-output.mjs recorded: processor time, memory, pictures and gaps in the sound.
import assert from 'node:assert/strict'
import { readFileSync as file, writeFileSync } from 'node:fs'
import { checkPacketDelay } from './web-packets.mjs'
import { validateSustainedStreams } from '../shared/server.mjs'
const sum = (x) => x.reduce((a, b) => a + b, 0)
const maximum = (x) => x.reduce((a, b) => Math.max(a, b), -Infinity)
const mb = (b) => b / 1048576
const round = (n) => Math.round(n * 1000) / 1000
const pct = (items, f) => items.slice().sort((x, y) => x - y)[Math.floor((items.length - 1) * f)]
const js = (s) => JSON.parse(file(s))
const frame = (pts) => Math.round((pts * 60) / 1e6)
export function processCosts(s) {
  const range = s.filter((x) => ['ready', 'running', 'end'].includes(x.phase))
  assert.equal(range[0].phase, 'ready')
  assert.equal(range.at(-1).phase, 'end')
  const wallSeconds = (range.at(-1).at - range[0].at) / 1000
  const names = range[0].processes
  const ids = names.map((p) => p.id).sort()
  const root = names.find((p) => p.type === 'browser').id
  const keys = ['userNs', 'systemNs', 'energyNJ', 'interruptWakeups', 'footprintBytes', 'uptimeUs']
  const every = range.map((sample) => {
    assert.deepEqual(sample.processes.map((p) => p.id).sort(), ids)
    assert.deepEqual(sample.usage.map((p) => p.pid).sort(), ids)
    const map = new Map(sample.usage.map((u) => [u.pid, u]))
    for (const u of sample.usage) {
      assert.ok(u.startTicks && !u.error && u.version === 6)
      for (const k of keys) assert.ok(Number.isSafeInteger(u[k]) && u[k] >= 0, k)
      let p = u
      for (let i = 0; i < ids.length && p.pid !== root; i++) p = map.get(p.ppid)
      assert.equal(p.pid, root)
    }
    return sample.usage
  })
  const byRole = []
  for (const { id, type } of names) {
    const usage = every.map((rows) => rows.find((u) => u.pid === id))
    const cdp = range.map((sample) => sample.processes.find((p) => p.id === id))
    const initial = usage[0],
      last = usage.at(-1)
    for (const [j, row] of usage.entries()) {
      assert.equal(row.startTicks, initial.startTicks)
      assert.equal(cdp[j].type, type)
      if (j)
        for (const k of keys.filter((key) => key !== 'footprintBytes'))
          assert.ok(row[k] >= usage[j - 1][k], k)
    }
    const elapsed = (last.uptimeUs - initial.uptimeUs) * 1e-6
    assert.ok(Math.abs(elapsed - wallSeconds) < 0.15)
    const cpuSeconds = (last.userNs - initial.userNs + last.systemNs - initial.systemNs) * 1e-9
    const browserSeconds = cdp.at(-1).cpuTime - cdp[0].cpuTime
    assert.ok(
      Math.abs(cpuSeconds - browserSeconds) < Math.max(0.05, cpuSeconds * 0.01),
      JSON.stringify({ type, cpuSeconds, browserSeconds }),
    )
    byRole.push({
      type,
      cpuSeconds,
      browserSeconds,
      energyJ: (last.energyNJ - initial.energyNJ) / 1e9,
      wakeups: last.interruptWakeups - initial.interruptWakeups,
      peakMiB: mb(maximum(usage.map((u) => u.footprintBytes))),
    })
  }
  const cpuSeconds = sum(byRole.map((r) => r.cpuSeconds))
  const energy = sum(byRole.map((r) => r.energyJ))
  assert.ok(energy > 0 && cpuSeconds > 0)
  const footprint = every.map((rows) => mb(sum(rows.map((p) => p.footprintBytes))))
  const after = s.find((r) => r.phase === 'disposed')
  return {
    seconds: round(wallSeconds),
    samples: range.length,
    pollMaxMs: round(maximum(range.map((y) => y.end - y.at))),
    cores: round(cpuSeconds / wallSeconds),
    cpuSeconds: round(cpuSeconds),
    cdpSeconds: round(sum(byRole.map((r) => r.browserSeconds))),
    energyJ: round(energy),
    processWatts: round(energy / wallSeconds),
    wakeups: sum(byRole.map((r) => r.wakeups)),
    readyMiB: round(footprint[0]),
    peakMiB: round(maximum(footprint)),
    medianMiB: round(pct(footprint, 0.5)),
    endMiB: round(footprint.at(-1)),
    afterMiB: round(mb(sum(after.usage.map((u) => u.footprintBytes)))),
    byRole: byRole.map((row) =>
      Object.fromEntries(Object.entries(row).map(([k, v]) => [k, k === 'type' ? v : round(v)])),
    ),
  }
}
// Count only handles exposed to JS. Decoder-internal surfaces, color
// conversions, driver transfers and scanout remain outside this check.
export function checkSurfaces(counts, decoded, submitted) {
  assert.ok(submitted > 0 && decoded >= submitted)
  assert.equal(counts.directlyDrawn, submitted, 'Draw did not use the original decoder handle')
  assert.equal(counts.closed, decoded, 'Unreleased VideoFrame handles after shutdown')
  // 32 queued, a retained picture and one delivery in progress.
  assert.ok(Number.isInteger(counts.peak) && counts.peak >= 1 && counts.peak <= 34)
  for (const key of ['copied', 'cloned', 'repeated', 'doubleClose', 'readback'])
    assert.equal(counts[key], 0, key)
}

export function readTrial(dir, n) {
  const inputs = js(dir + '/trials.json')
  const profile = inputs.profile ?? '4k60'
  validateSustainedStreams(inputs.clip.streams, profile)
  const [width, height] = profile === '1080p60' ? [1920, 1080] : [3840, 2160]
  if (profile === '1080p60') assert.deepEqual(inputs.viewport, { width, height })
  const name = inputs.players[n - 1]
  const r = js(dir + '/' + n + '-' + name + '.json')
  const t = r.trace
  assert.deepEqual([r.name, r.index, r.errors], [name, n, []])
  assert.equal(r.power, inputs.power, 'Power source changed')
  assert.deepEqual(
    [t.viewport, t.size, t.before.duration, t.frames[0][1]],
    [[inputs.viewport.width, inputs.viewport.height], [width, height], 130, 0],
  )
  assert.ok(t.frames[0][0] < t.play && t.previewCount >= 1)
  assert.equal(r.disposed.workers, 0)
  assert.ok(r.disposed.devices.every((d) => d === 'closed'))
  assert.equal(t.teardown.remaining, 0)
  assert.ok(r.version)
  assert.deepEqual(
    [r.devices.video, r.devices.compositing, r.devices.canvas],
    ['enabled', 'enabled', 'enabled'],
  )
  assert.ok(r.devices.model.some((s) => s.includes('Metal')))
  const props = new Map()
  for (const { playerId, properties } of r.decoders) {
    if (!props.has(playerId)) props.set(playerId, {})
    for (const { name: field, value } of properties) {
      const x = props.get(playerId)
      if (!x[field]) x[field] = []
      x[field].push(value)
    }
  }
  const tracks = [...props.values()].filter((i) =>
    i.kVideoTracks?.some((s) =>
      JSON.parse(s).some(
        (track) => track.codec === 'h264' && track['coded size'] === width + 'x' + height,
      ),
    ),
  )
  assert.ok(
    tracks.length > 0 &&
      tracks.every(
        (i) =>
          i.kVideoDecoderName?.length &&
          i.kIsPlatformVideoDecoder?.length &&
          i.kIsPlatformVideoDecoder.every((x) => x === 'true'),
      ),
  )
  const decoderNames = [...new Set(tracks.flatMap((i) => i.kVideoDecoderName))]
  assert.ok(r.samples.every((sample) => sample.usage.length === sample.processes.length))
  const cs = processCosts(r.samples)
  assert.equal(cs.samples, r.samples.length - 2)
  const gaps = t.clock.slice(1).map(([wall], i) => (wall - t.clock[i][0]) / 1000)
  const shown = t.frames.map((a) => frame(a[1]))
  const changes = shown.slice(1).map((value, i) => value - shown[i])
  const callbacks = t.frames.length
  const previewMs = round((t.frames[0][0] - t.open) / 1e3)
  const firstMovingMs = round((t.frames.find((x) => x[1] > 0)[0] - t.play) / 1e3)
  const elapsed = round((t.finished - t.play) / 1e6)
  // A brief native wait can end between two animation callbacks. Keep the
  // event count separate because the same stall can appear in both traces.
  const playing = t.events.findIndex(([, event]) => event === 'playing')
  const data = {
    name,
    n,
    version: r.version,
    decoderNames,
    elapsed,
    callbacks,
    previewMs,
    firstMovingMs,
    callbackMaxMs: round(maximum(gaps)),
    callbackP95Ms: round(pct(gaps, 0.95)),
    endTime: t.atFinish.position,
    waitingEvents:
      playing < 0 ? 0 : t.events.slice(playing).filter(([, event]) => event === 'waiting').length,
    stalls: t.states.filter(
      (x, i) => x[1] === 'buffering' && t.states.slice(0, i).some((y) => y[1] === 'playing'),
    ).length,
    ...cs,
  }
  if (inputs.seconds === 130) {
    assert.ok(elapsed >= 129 && elapsed < 131)
    assert.equal(t.atFinish.state, 'ended')
    assert.equal(t.atFinish.position, 130)
    assert.ok(cs.samples > 60 && Math.abs(elapsed - cs.seconds) < 0.5)
  }
  if (name === 'sdk') {
    assert.deepEqual(t.formats, ['NV12'])
    assert.ok(
      t.decode.every(([, stamp, w, h], i) => frame(stamp) === i && w === width && h === height),
    )
    assert.ok(changes.every((x) => x > 0))
    assert.equal(t.atFinish.shown, t.frames.length)
    const inferred = sum(changes.map((x) => x - 1))
    assert.equal(inferred, t.atFinish.missed)
    if (inputs.seconds === 130) {
      assert.equal(t.decode.length, 7800)
      assert.equal(t.atFinish.shown + t.atFinish.missed, 7800)
    }
    if (inputs.trackSurfaces) {
      checkSurfaces(t.surfaces, t.decode.length, t.frames.length)
      data.surfaces = t.surfaces
    }
    data.sdk = { submitted: t.frames.length, dropped: t.atFinish.missed, decoded: t.decode.length }
  } else {
    assert.ok(t.frames.every((row) => row[5] === width && row[6] === height))
    const [, total, dropped, corrupt, decoded] = t.finalQuality
    assert.ok(t.events.some((e) => e[1] === 'playing'))
    if (name === 'element') assert.equal(t.before.decoder, 'Browser file')
    assert.ok(total >= dropped && dropped >= 0)
    assert.ok(
      t.nativeQuality.every(
        (row, i) =>
          i === 0 || (row[1] >= t.nativeQuality[i - 1][1] && row[2] >= t.nativeQuality[i - 1][2]),
      ),
    )
    if (inputs.seconds === 130) {
      assert.deepEqual([total, corrupt, decoded], [7800, 0, 7800])
      if (name === 'element') {
        assert.equal(t.atFinish.missed, dropped)
        assert.equal(t.atFinish.shown, total - dropped)
      }
    }
    const latest = t.frames.at(-1)
    const missed = sum(t.frames.slice(1).map((row, i) => Math.max(0, row[2] - t.frames[i][2] - 1)))
    data.browser = {
      total,
      dropped,
      corrupt,
      decoded,
      net: total - dropped,
      missingCallbacks: missed,
      lastPresented: latest[2],
      lastPTS: latest[1],
    }
  }
  if (inputs.measured) {
    assert.ok(t.audio.length >= 8 && Math.min(...t.audio.map((a) => a[1])) > 0.001)
    assert.ok(t.stall[1] - t.stall[0] >= 450000)
    const prev = t.frames.findLast((f) => f[0] <= t.stall[0])
    const next = t.frames.find((f) => f[0] >= t.stall[1])
    if (name !== 'sdk') assert.ok(next[2] - prev[2] >= 20)
    data.control = {
      duration: (t.stall[1] - t.stall[0]) / 1000,
      previous: prev,
      next,
      audioWindows: t.audio.length,
      minimum: Math.min(...t.audio.map((a) => a[1])),
    }
  }
  return data
}

// Compare like-for-like captures only. The video element and canvas have
// different presentation counters. Neither measures light from the panel.
export function comparePixels(reference, actual) {
  for (const pixels of [reference, actual]) {
    assert.equal(pixels.length, 576)
    assert.ok(pixels.every((value) => Number.isInteger(value) && value >= 0 && value <= 255))
    assert.ok(Math.max(...pixels) - Math.min(...pixels) > 180, 'Missing picture contrast')
  }
  const delta = Math.max(...actual.map((value, i) => Math.abs(value - reference[i])))
  assert.ok(delta <= 2, 'Last picture differs from native video')
  return delta
}

// Managed frames are validated as an ordered stream starting at timestamp
// zero. WebCodecs calls back on the same thread that draws the canvas.
// A late callback alone cannot distinguish decoder delay from JS starvation.
export function lossBursts(frames, decode) {
  const groups = []
  for (let i = 1; i < frames.length; i++) {
    const current = frame(frames[i][1])
    const previous = frame(frames[i - 1][1])
    if (current <= previous + 1) continue
    const burst = { start: (previous + 1) / 60, missing: current - previous - 1 }
    if (decode) {
      const lastDraw = frames[i - 1][0]
      const missing = decode.slice(previous + 1, current)
      assert.equal(missing.length, burst.missing)
      burst.alreadyDelivered = missing.filter(([time]) => time <= lastDraw).length
      burst.drawGapMs = round((frames[i][0] - lastDraw) / 1000)
      burst.firstDeliveryAfterDrawMs = round((missing[0][0] - lastDraw) / 1000)
      burst.maxDeliveryGapMs = round(
        maximum(missing.map(([time], j) => time - decode[previous + j][0])) / 1000,
      )
    }
    groups.push(burst)
  }
  return groups
}

export function reportOutput(dir) {
  const inputs = js(dir + '/trials.json')
  const packets = inputs.mode === 'packets'
  if (packets) {
    assert.deepEqual(inputs.players, ['sdk', 'sdk'])
    assert.equal(inputs.measured, false)
    assert.equal(inputs.trackSurfaces, true)
    assert.deepEqual(inputs.viewport, { width: 3840, height: 2160 })
    assert.equal(inputs.profile, '4k60')
    assert.equal(inputs.seconds, 14)
  } else {
    assert.deepEqual(inputs.players, ['element', 'sdk', 'native', 'native', 'sdk', 'element'])
    assert.deepEqual(
      [inputs.seconds, inputs.mode],
      inputs.measured ? [9, 'stall'] : [130, 'regular'],
    )
  }
  assert.match(inputs.clip.sha256, /^[a-f0-9]{64}$/)
  assert.match(inputs.assets['assets/xvp_bg.wasm'], /^[a-f0-9]{64}$/)
  assert.deepEqual(inputs.args, ['--enable-gpu', '--mute-audio'])
  const reference = packets || inputs.measured ? undefined : js(dir + '/3-native.json').pixels
  const rows = []
  let version
  for (const [i, name] of inputs.players.entries()) {
    const data = readTrial(dir, i + 1)
    version ??= data.version
    assert.equal(data.version, version)
    assert.deepEqual(data.decoderNames, ['VideoToolboxVideoDecoder'])
    const capture = js(dir + '/' + (i + 1) + '-' + name + '.json')
    if (packets) {
      data.packets = capture.packets
      assert.ok(data.elapsed >= 14 && data.elapsed < 14.1)
    }
    if (reference) data.maximumPixelDifference = comparePixels(reference, capture.pixels)
    else {
      assert.equal(capture.pixels.length, 576)
      assert.ok(Math.max(...capture.pixels) - Math.min(...capture.pixels) > 80)
    }
    if (data.sdk) data.skipped = lossBursts(capture.trace.frames, capture.trace.decode)
    rows.push(data)
  }
  writeFileSync(dir + '/summary.json', JSON.stringify({ inputs, rows }, null, 2))
  console.table(
    rows.map((row) => ({
      mode: row.name,
      cpuSeconds: row.cpuSeconds,
      gpuProcessCPU: row.byRole.find((role) => role.type === 'GPU')?.cpuSeconds,
      energyJ: row.energyJ,
      wakeups: row.wakeups,
      peakMiB: row.peakMiB,
      drops: (row.browser ?? row.sdk).dropped,
      waits: row.stalls,
      waitingEvents: row.waitingEvents,
      missingCallbacks: row.browser?.missingCallbacks,
    })),
  )
  if (!inputs.measured)
    for (const row of rows) {
      if (packets) checkPacketDelay(row.packets, row.sdk.decoded)
      assert.equal((row.browser ?? row.sdk).dropped, 0, 'Frames lost during ' + row.name)
      assert.equal(row.stalls, 0, 'Rebuffered during ' + row.name)
      assert.equal(row.waitingEvents, 0, 'Media element waited during ' + row.name)
      if (packets) assert.ok(Math.abs(row.endTime - 14) < 0.05 && row.sdk.submitted >= 838)
    }
  return rows
}
