import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import init, { TsFragment } from '../../packages/xvp-web/generated/xvp.js'

await init({ module_or_path: readFileSync('packages/xvp-web/generated/xvp_bg.wasm') })

function ffmpeg(options, input) {
  return execFileSync('ffmpeg', ['-v', 'error', '-xerror', ...options, 'pipe:1'], {
    input,
    timeout: 10000,
  })
}

function clip(rate, channels, options = []) {
  return ffmpeg([
    '-f',
    'lavfi',
    '-i',
    'testsrc2=size=160x90:rate=30000/1001',
    '-f',
    'lavfi',
    '-i',
    'sine=sample_rate=' + rate,
    '-t',
    '0.8',
    '-c:v',
    'libx264',
    '-threads',
    '1',
    '-g',
    '60',
    '-c:a',
    'aac',
    '-ac',
    String(channels),
    '-omit_video_pes_length',
    '0',
    ...options,
    '-f',
    'mpegts',
  ])
}

const rates = (bits) => ['-b:v', '-minrate', '-maxrate', '-bufsize'].flatMap((o) => [o, bits])

// The independent demuxer must find every packet at the original time. Check
// decoded pictures and PCM separately so an MP4 with valid boxes and damaged
// sample contents cannot pass on timestamps alone.
function probe(input) {
  const { packets } = JSON.parse(
    execFileSync(
      'ffprobe',
      [
        '-v',
        'error',
        '-show_entries',
        'packet=stream_index,dts_time,pts_time,flags',
        '-of',
        'json',
        'pipe:0',
      ],
      { input, timeout: 10000 },
    ),
  )
  return [0, 1].map((id) => packets.filter((p) => p.stream_index === id))
}

function decode(input, track) {
  return ffmpeg(
    [
      '-threads',
      '1',
      '-i',
      'pipe:0',
      '-map',
      '0:' + track,
      '-fps_mode',
      'passthrough',
      '-f',
      'hash',
      '-hash',
      'sha256',
    ],
    input,
  )
    .toString()
    .trim()
}

// Every packet at the same time, and the same pictures and samples in it. A clock that
// starts over makes the demuxer count from below zero.
function compare(input, mp4, rate, turn = 0) {
  const source = probe(input).filter((packets) => packets.length)
  const result = probe(mp4).filter((packets) => packets.length)
  assert.equal(result.length, source.length)
  for (const [track, packets] of source.entries()) {
    assert.equal(result[track].length, packets.length)
    for (const [i, packet] of packets.entries()) {
      const mapped = result[track][i]
      assert.equal(mapped.flags.includes('K'), packet.flags.includes('K'))
      for (const field of ['dts_time', 'pts_time']) {
        const delta = Math.abs(Number(mapped[field]) - Number(packet[field]) - turn)
        assert.ok(delta <= 1 / rate + (turn && 1e-5), [track, i, field, delta].join(' '))
      }
    }
    assert.equal(decode(mp4, track), decode(input, track))
  }
}

// One PES per unit at 44.1 kHz. Otherwise probing a pipe can infer inner
// timestamps by adding truncated 90 kHz durations. The 48 kHz case covers
// multiple units per PES and a video clock beyond 32 bits.
for (const [rate, channels, options] of [
  [44100, 1, ['-muxdelay', '0']],
  [48000, 2, ['-profile:v', 'baseline', '-bf', '0', '-output_ts_offset', '50000']],
]) {
  test('HLS preserves every picture, sample and timestamp at ' + rate + ' Hz', () => {
    const input = clip(rate, channels, options)
    const fragment = TsFragment.convert(input, false)
    assert.ok(fragment)
    const times = probe(input).flat()
    assert.ok(times.length > 40)
    assert.equal(fragment.origin, Math.min(...times.map((p) => Number(p.pts_time))))
    compare(input, fragment.into_bytes(), rate)
  })
}

// What other encoders write. Without FFmpeg the player also takes the second half.
const x264 = (settings) => ['-x264-params', settings]
const kinds = {
  'surround sound': [6],
  'pictures alone': [2, ['-an']],
  'sound alone': [2, ['-vn']],
  slices: [2, x264('slices=4')],
  'buffering rules': [2, [...x264('nal-hrd=cbr'), ...rates('300k')]],
  halves: [2, [...x264('tff=1'), '-vf', 'crop=160:88']],
  'ten bits': [2, ['-pix_fmt', 'yuv420p10le']],
  'scaling lists': [2, [...x264('cqm=jvt'), '-profile:v', 'high']],
}
const alone = {
  'a second sound': [2, ['-map', '0:v', '-map', '1:a', '-map', '1:a']],
  'pictures that end early': [2, ['-vf', 'trim=end_frame=4']],
  'pictures at any time': [2, ['-vf', "select='not(eq(mod(n,5),3))'", '-fps_mode', 'vfr']],
  'one picture': [2, ['-vf', 'trim=end_frame=1']],
  'few samples': [2, ['-ar', '22050']],
  'a clock that starts over': [2, ['-output_ts_offset', '95443.4', '-muxdelay', '0']],
}
for (const [name, [channels, options]] of Object.entries({ ...kinds, ...alone }))
  test('HLS keeps every picture and sample: ' + name, () => {
    const input = clip(48000, channels, options)
    if (name in alone) assert.equal(TsFragment.convert(input, false), undefined)
    const fragment = TsFragment.convert(input, name in alone)
    assert.ok(fragment)
    const turn = name.includes('clock') ? 2 ** 33 / 90000 : 0
    compare(input, fragment.into_bytes(), name === 'few samples' ? 22050 : 48000, turn)
  })

test('HLS declines damaged, unsupported and ambiguous streams without retaining state', () => {
  const input = clip(48000, 2)
  const bad = Buffer.from(input)
  bad[3 * 188] = 0
  for (const data of [
    bad,
    input.subarray(1),
    input.subarray(0, -1),
    clip(48000, 2, ['-c:v', 'mpeg2video']),
    clip(48000, 2, ['-c:a', 'ac3']),
  ]) {
    assert.equal(TsFragment.convert(data, false), undefined)
    assert.equal(TsFragment.convert(data, true), undefined)
  }
  const bytes = TsFragment.convert(input, false).into_bytes()
  // Exercise an error in each packet with the same WASM heap. Corrupt
  // elementary payloads can still be valid at the container level.
  for (let offset = 0; offset < input.length; offset += 188) {
    const copy = Buffer.from(input)
    copy[offset + 1] |= 0x80
    assert.equal(TsFragment.convert(copy, true), undefined)
  }
  assert.deepEqual(TsFragment.convert(input, false).into_bytes(), bytes)
})
