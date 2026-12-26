import { execFileSync } from 'node:child_process'
import assert from 'node:assert/strict'

// Synthetic ST 2094-40 application 4 test vector. A single full-frame
// window with different tone curves on either side of the keyframe.
// This exercises signaling and continuity, not authoring conformance.
export function dynamicPayload(second) {
  let bits = ''
  const write = (width, value) => {
    assert.ok(Number.isInteger(value) && value >= 0 && value < 2 ** width)
    bits += value.toString(2).padStart(width, '0')
  }
  write(8, 1) // application version
  write(2, 1) // windows
  write(27, 1000)
  write(1, 0) // no target peak map
  for (let i = 0; i < 3; i++) write(17, 100000)
  write(17, 14500)
  const distribution = [
    [1, 0],
    [5, 0],
    [10, 0],
    [25, 10],
    [50, 1000],
    [75, 10000],
    [90, 100000],
    [95, 100000],
    [99, 100000],
  ]
  write(4, distribution.length)
  for (const [rank, value] of distribution) {
    write(7, rank)
    write(17, value)
  }
  write(10, 125)
  write(1, 0) // no mastering peak map
  write(1, 1) // tone curve
  write(12, 512)
  write(12, second ? 2048 : 1536)
  write(4, 3)
  for (const anchor of [400, 700, 900]) write(10, anchor)
  write(1, 0) // no saturation mapping
  const payload = [0xb5, 0, 0x3c, 0, 1, 4]
  for (let i = 0; i < bits.length; i += 8)
    payload.push(parseInt(bits.slice(i, i + 8).padEnd(8, '0'), 2))
  assert.ok(payload.length < 255)
  return Buffer.from(payload)
}
function metadata(second) {
  const payload = dynamicPayload(second)
  const sei = [0, 0, 0, 1, 39 << 1, 1, 4, payload.length]
  for (const byte of [...payload, 128]) {
    if (!sei.at(-2) && !sei.at(-1) && byte <= 3) sei.push(3)
    sei.push(byte)
  }
  return Buffer.from(sei)
}
function convert(input, ...args) {
  return execFileSync('ffmpeg', ['-v', 'error', ...args, '-'], {
    input,
    maxBuffer: 4 << 20,
    timeout: 10000,
  })
}
function remux(mp4, include) {
  const annex = convert(mp4, '-i', '-', '-c', 'copy', '-bsf:v', 'hevc_mp4toannexb', '-f', 'hevc')
  const parts = []
  let count = 0,
    start = 0
  for (let i = 0; i + 5 < annex.length; i++) {
    if (annex[i] || annex[i + 1] || annex[i + 2] !== 1) continue
    if (((annex[i + 3] >> 1) & 63) > 31) continue
    assert.ok(annex[i + 5] & 128, 'Expected one slice per picture')
    const offset = i > 0 && annex[i - 1] === 0 ? i - 1 : i
    parts.push(annex.subarray(start, offset))
    if (include) parts.push(metadata(count >= 12))
    count++
    start = offset
  }
  assert.equal(count, 24)
  parts.push(annex.subarray(start))
  return convert(
    Buffer.concat(parts),
    '-f',
    'hevc',
    '-framerate',
    '12',
    '-i',
    '-',
    '-c',
    'copy',
    '-tag:v',
    'hvc1',
    '-movflags',
    'empty_moov+frag_keyframe',
    '-f',
    'mp4',
  )
}

export function hdrPair(mp4) {
  const clips = [remux(mp4, false), remux(mp4, true)]
  for (const [index, input] of clips.entries()) {
    const { frames, streams } = JSON.parse(
      execFileSync(
        'ffprobe',
        ['-v', 'error', '-show_frames', '-show_streams', '-of', 'json', '-'],
        { input, timeout: 10000 },
      ),
    )
    assert.equal(streams.length, 1)
    assert.equal(streams[0].codec_tag_string, 'hvc1')
    assert.equal(streams[0].color_transfer, 'smpte2084')
    assert.equal(streams[0].color_primaries, 'bt2020')
    assert.equal(frames.length, 24)
    for (const [n, frame] of frames.entries()) {
      assert.ok(Math.abs(Number(frame.pts_time) - n / 12) < 0.0001)
      const list = frame.side_data_list ?? []
      assert.ok(list.some((m) => m.max_content === 10000 && m.max_average === 3000))
      assert.ok(list.some((m) => m.side_data_type === 'Mastering display metadata'))
      const dynamic = list.filter((m) => m.side_data_type.includes('2094-40'))
      assert.equal(dynamic.length, index)
      if (index) {
        assert.equal(dynamic[0].knee_point_y, n < 12 ? '1536/4095' : '2048/4095')
        assert.equal(dynamic[0].num_bezier_curve_anchors, 3)
      }
    }
  }
  const pixels = (bytes) => convert(bytes, '-i', '-', '-pix_fmt', 'yuv420p10le', '-f', 'rawvideo')
  const baseline = pixels(mp4)
  for (const clip of clips) assert.ok(pixels(clip).equals(baseline), 'Changed base pictures')
  return clips.map((clip) => new Uint8Array(clip))
}
