import assert from 'node:assert/strict'
import test from 'node:test'
import { checkSurfaces, comparePixels, lossBursts, processCosts } from './web-output-report.mjs'

import { checkPacketDelay } from './web-packets.mjs'
import { validateSustainedStreams } from '../shared/server.mjs'

test('HD and UHD runs require different full-length sources', () => {
  const video = {
    codec_type: 'video',
    codec_name: 'h264',
    width: 1920,
    height: 1080,
    pix_fmt: 'yuv420p',
    avg_frame_rate: '60/1',
    nb_frames: '7800',
    duration: '130',
  }
  const audio = {
    codec_type: 'audio',
    codec_name: 'aac',
    channels: 2,
    sample_rate: '48000',
    duration: '130',
  }
  validateSustainedStreams([video, audio], '1080p60')
  assert.throws(() => validateSustainedStreams([video, audio]), /4K60/)
  for (const delta of [
    { width: 3840, height: 2160 },
    { nb_frames: '7799' },
    { avg_frame_rate: '60000/1001' },
  ])
    assert.throws(
      () => validateSustainedStreams([{ ...video, ...delta }, audio], '1080p60'),
      /1080P60/,
    )
  assert.throws(() => validateSustainedStreams([video, audio], '720'), /Unknown/)
})

test('visible last picture excludes the hidden blank canvas and detects a changed pixel', () => {
  const values = Array.from({ length: 576 }, (_, i) => i % 240)
  assert.equal(
    comparePixels(
      values,
      values.map((v) => v + 2),
    ),
    2,
  )
  assert.throws(() => comparePixels(values, Array(576).fill(0)), /contrast/)
  assert.throws(() => comparePixels(values, values.with(245, 10)), /differs/)
  assert.throws(() => comparePixels(values, values.slice(1)))
})

test('managed skips use media timestamps, independently of page callback latency', () => {
  const stamps = [3508, 3509, 3518, 3519, 3521].map((n, i) => [
    i * 1000000,
    Math.round((n * 1e6) / 60),
  ])
  assert.deepEqual(lossBursts(stamps), [
    { start: 58.5, missing: 8 },
    { start: 3520 / 60, missing: 1 },
  ])
})

test('a missed picture can arrive before or after the last successful draw', () => {
  const decode = [0, 1000, 90000, 91000].map((time, i) => [time, Math.round((i * 1e6) / 60)])
  const frames = [
    [2000, 0],
    [100000, 50000],
  ]
  assert.deepEqual(lossBursts(frames, decode), [
    {
      start: 1 / 60,
      missing: 2,
      alreadyDelivered: 1,
      drawGapMs: 98,
      firstDeliveryAfterDrawMs: -1,
      maxDeliveryGapMs: 89,
    },
  ])
  assert.throws(() => lossBursts(frames, decode.slice(0, 2)))
})

function sample(phase, t) {
  const usage = [1, 2].map((pid) => ({
    pid,
    ppid: 1,
    startTicks: String(pid),
    version: 6,
    uptimeUs: 1e6 * t,
    userNs: 100000000 * t,
    systemNs: 50000000 * t,
    footprintBytes: 1048576 * (pid === 1 ? t : 6 - t),
    interruptWakeups: 5 * t,
    energyNJ: 1e9 * t,
  }))
  return {
    phase,
    at: 1e3 * t,
    end: 1e3 * t + 1,
    usage,
    processes: usage.map(({ pid }) => ({
      id: pid,
      type: pid === 1 ? 'browser' : 'GPU',
      cpuTime: 0.15 * t,
    })),
  }
}
test('measure only the playback interval and sum simultaneous footprints', () => {
  const cost = processCosts(['empty', 'ready', 'running', 'end', 'disposed'].map(sample))
  assert.equal(cost.cpuSeconds, 0.6)
  assert.equal(cost.wakeups, 20)
  assert.equal(cost.energyJ, 4)
  assert.equal(cost.peakMiB, 6)
  assert.equal(cost.byRole[1].cpuSeconds, 0.3)
})

test('reject PID reuse, missing samples, unknown ancestry and contradictory clocks', () => {
  for (const change of [
    (s) => {
      s.usage[1].startTicks = '42'
    },
    (s) => {
      s.usage.pop()
    },
    (s) => {
      s.usage[1].ppid = 2
    },
    (s) => {
      s.usage[1].interruptWakeups = 0
    },
    (s) => {
      s.usage[0].energyNJ = null
    },
    (s) => {
      s.processes[0].cpuTime += 1
    },
  ]) {
    const traces = ['empty', 'ready', 'running', 'end', 'disposed'].map(sample)
    change(traces[3])
    assert.throws(() => processCosts(traces))
  }
})

test('the surface audit distinguishes skipped pictures from copied, leaked or replaced handles', () => {
  const counts = {
    peak: 12,
    closed: 540,
    directlyDrawn: 514,
    repeated: 0,
    copied: 0,
    cloned: 0,
    doubleClose: 0,
    readback: 0,
  }
  checkSurfaces(counts, 540, 514)
  for (const key of Object.keys(counts)) {
    const value = key === 'peak' ? 35 : counts[key] + 1
    assert.throws(() => checkSurfaces({ ...counts, [key]: value }, 540, 514))
    const missing = { ...counts }
    delete missing[key]
    assert.throws(() => checkSurfaces(missing, 540, 514))
  }
  assert.throws(() => checkSurfaces({ ...counts, closed: 539 }, 540, 514))
  assert.throws(() => checkSurfaces({ ...counts, directlyDrawn: 513 }, 540, 514))
})

test('delayed local video requires actual holds, ordered packets and bounded queues', () => {
  const valid = {
    requests: 856,
    received: 857,
    consumed: 849,
    unexpected: 0,
    peak: 8,
    bytes: 103000,
    peakBytes: 307633,
    largest: 115893,
    holds: Array.from({ length: 9 }, (_, i) => [90 * (i + 1), 135]),
  }
  checkPacketDelay(valid, 849)
  for (const delta of [
    { requests: 0 },
    { peak: 9 },
    { consumed: 848 },
    { unexpected: 1 },
    { peakBytes: 2 ** 21 },
    { holds: valid.holds.slice(1) },
    { holds: valid.holds.map(([n]) => [n, 4]) },
  ])
    assert.throws(() => checkPacketDelay({ ...valid, ...delta }, 849))
})
