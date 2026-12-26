// Re-encode the 120 stamped pictures at 60 fps. A frame-rate conversion
// filter can duplicate frames, so read back every marker after encoding.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'

const folder = resolve(process.argv[2] ?? '.lab/ios-frames')
const source = resolve(folder, 'bframes.mp4')
// A sparse alternate uses every twelfth marker in the original 24 fps
// presentation. Each picture must be independently decodable.
const sparse = process.argv[3] === '--trick'
const step = sparse ? 12 : 1
const fps = sparse ? 2 : 60
const target = resolve(folder, sparse ? 'trick.mp4' : 'markers.mp4')
const sha256 = (name) => createHash('sha256').update(readFileSync(name)).digest('hex')
const reference = JSON.parse(readFileSync(resolve(folder, 'index.json'))).find(
  (r) => r.file === 'bframes.mp4',
)
assert.equal(sha256(source), reference.hash)
const ffmpeg = (args, input) =>
  execFileSync('ffmpeg', ['-v', 'error', ...args], {
    input,
    timeout: 30000,
    maxBuffer: 8 * 1024 * 1024,
  })
const raw = ffmpeg(['-i', source, '-pix_fmt', 'yuv420p', '-f', 'rawvideo', '-'])
assert.equal(raw.length, (120 * 176 * 144 * 3) / 2)
const stride = raw.length / 120
const count = 120 / step
const selected = Array.from({ length: count }, (_, i) =>
  raw.subarray(i * step * stride, (i * step + 1) * stride),
)
ffmpeg(
  [
    '-n',
    '-f',
    'rawvideo',
    '-pix_fmt',
    'yuv420p',
    '-video_size',
    '176x144',
    '-framerate',
    String(fps),
    '-i',
    '-',
    '-c:v',
    'libx264',
    '-threads',
    '1',
    '-g',
    sparse ? '1' : '60',
    '-bf',
    sparse ? '0' : '3',
    '-sc_threshold',
    '0',
    '-video_track_timescale',
    '60000',
    '-fflags',
    '+bitexact',
    target,
  ],
  Buffer.concat(selected),
)
const pixels = ffmpeg(['-i', target, '-f', 'rawvideo', '-pix_fmt', 'gray', '-'])
assert.equal(pixels.length, count * 176 * 144)
const { frames } = JSON.parse(
  execFileSync('ffprobe', [
    '-v',
    'error',
    '-select_streams',
    'v',
    '-show_entries',
    'frame=pts_time,key_frame',
    '-of',
    'json',
    target,
  ]),
)
assert.equal(frames.length, count)
for (const [index, frame] of frames.entries()) {
  assert.equal(Math.round(Number(frame.pts_time) * 1e6), Math.round((index * 1e6) / fps))
  if (sparse) assert.equal(frame.key_frame, 1)
  for (let bit = 0; bit < 8; bit++) {
    const start = index * 176 * 144 + 8 * 176 + bit * 16 + 8
    const diff = pixels[start] - pixels[start + 16 * 176]
    assert.ok(Math.abs(diff) >= 128)
    assert.equal(diff > 0, Boolean((index * step) & (1 << bit)))
  }
}
console.log(target, sha256(target))
