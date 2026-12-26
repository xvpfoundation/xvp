// A six-second video-only motion test. The centre band identifies every
// picture using complementary patches, including when a window is scaled.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'

const file = resolve(process.argv[2])
const width = 640
const height = 360
const frames = 360
const pixels = width * height
const ffmpeg = (args, input) =>
  execFileSync('ffmpeg', ['-nostdin', '-v', 'error', ...args], {
    input,
    timeout: 60000,
    maxBuffer: frames * pixels * 2,
  })
const source = ffmpeg([
  '-f',
  'lavfi',
  '-i',
  'testsrc2=size=640x360:rate=60:duration=6',
  '-pix_fmt',
  'yuv420p',
  '-f',
  'rawvideo',
  '-',
])
assert.equal(source.length, frames * pixels * 1.5)
for (let frame = 0; frame < frames; frame++) {
  const offset = frame * pixels * 1.5
  const word = 0xb000 | (frame << 3) | 5
  for (let y = 132; y < 228; y++) {
    for (let bit = 0; bit < 16; bit++) {
      const start = offset + y * width + 64 + bit * 32
      const white = Boolean(word & (1 << bit)) === y < 180
      source.fill(white ? 235 : 16, start, start + 32)
    }
  }
  for (let plane = 0; plane < 2; plane++) {
    const chroma = offset + pixels + (plane * pixels) / 4
    for (let y = 66; y < 114; y++) {
      const start = chroma + (y * width) / 2 + 32
      source.fill(128, start, start + 256)
    }
  }
}
ffmpeg(
  [
    '-n',
    '-f',
    'rawvideo',
    '-pixel_format',
    'yuv420p',
    '-video_size',
    '640x360',
    '-framerate',
    '60',
    '-i',
    '-',
    '-c:v',
    'libx264',
    '-threads',
    '1',
    '-g',
    '120',
    '-bf',
    '3',
    '-sc_threshold',
    '0',
    '-video_track_timescale',
    '60000',
    '-fflags',
    '+bitexact',
    file,
  ],
  source,
)
// Check the encoded file in display order. Never infer an index from time.
const decoded = ffmpeg([
  '-i',
  file,
  '-fps_mode',
  'passthrough',
  '-f',
  'rawvideo',
  '-pix_fmt',
  'gray',
  '-',
])
assert.equal(decoded.length, frames * pixels)
for (let frame = 0; frame < frames; frame++) {
  let word = 0
  for (let bit = 0; bit < 16; bit++) {
    const x = frame * pixels + 80 + bit * 32
    const diff = decoded[x + 156 * width] - decoded[x + 204 * width]
    assert.ok(Math.abs(diff) >= 180)
    if (diff > 0) word |= 1 << bit
  }
  assert.equal(word & 0xf007, 0xb005)
  assert.equal((word >> 3) & 511, frame)
}
console.log(frames, createHash('sha256').update(readFileSync(file)).digest('hex'))
