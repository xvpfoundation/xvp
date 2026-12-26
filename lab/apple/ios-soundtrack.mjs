// Writes a film and separate soundtracks to a folder for the Swift tests, which find it by
// XVP_SOUNDTRACK.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdirSync } from 'node:fs'
import { resolve, join } from 'node:path'

const dir = resolve(process.argv[2])
mkdirSync(dir, { recursive: true })
const picture = join(dir, 'picture.mov')
const soundtrack = join(dir, 'soundtrack.mov')
const short = join(dir, 'short.wav')
function ffmpeg(args, input) {
  return execFileSync('ffmpeg', ['-v', 'error', '-n', ...args], { input, maxBuffer: 2e6 })
}

// 24 fps video with a deliberately different embedded 44.1 kHz mono track.
const size = (128 * 64 * 3) / 2
const frames = Buffer.alloc(72 * size, 128)
for (let n = 0; n < 72; n++) frames.fill(32 + 2 * n, n * size, n * size + 128 * 64)
ffmpeg(
  [
    '-f',
    'rawvideo',
    '-s',
    '128x64',
    '-pix_fmt',
    'yuv420p',
    '-r',
    '24',
    '-i',
    '-',
    '-f',
    'lavfi',
    '-i',
    'sine=frequency=600:sample_rate=44100:duration=3',
    '-c:v',
    'libx264',
    '-qp',
    '0',
    '-g',
    '12',
    '-threads',
    '1',
    '-c:a',
    'pcm_s16le',
    picture,
  ],
  frames,
)
assert.ok(ffmpeg(['-i', picture, '-map', '0:v', '-f', 'rawvideo', '-']).equals(frames))

// Every stereo sample identifies the picture it belongs to, the offset
// into the picture, and the track. The second track swaps the channels.
const tracks = [Buffer.alloc(144000 * 4), Buffer.alloc(144000 * 4)]
for (let n = 0; n < 144000; n++) {
  for (const [i, track] of tracks.entries()) {
    track.writeInt16LE(1000 + Math.floor(n / 2000), n * 4 + i * 2)
    track.writeInt16LE(-100 - (n % 2000), n * 4 + (1 - i) * 2)
  }
}
ffmpeg(
  [
    '-f',
    's16le',
    '-ar',
    '48000',
    '-ac',
    '2',
    '-i',
    '-',
    '-filter_complex',
    '[0:a]pan=stereo|c0=c1|c1=c0[swap]',
    '-map',
    '0:a',
    '-map',
    '[swap]',
    '-metadata:s:a:0',
    'language=eng',
    '-metadata:s:a:1',
    'language=fra',
    '-c:a',
    'pcm_s16le',
    soundtrack,
  ],
  tracks[0],
)
for (const [i, track] of tracks.entries())
  assert.ok(ffmpeg(['-i', soundtrack, '-map', '0:a:' + i, '-f', 's16le', '-']).equals(track))
ffmpeg(['-i', soundtrack, '-map', '0:a:0', '-t', '1', '-c:a', 'copy', short])
console.log('TEST_RUNNER_XVP_SOUNDTRACK=' + dir)
