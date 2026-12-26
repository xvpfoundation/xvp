// Optional fixtures shared by the catalogue-style test and the SDK reference runner.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'

// Match the five quarter-second timestamp bits sampled by the lab probe.
const stamp = ['drawbox=x=0:y=0:w=50:h=10:color=black:t=fill']
for (let bit = 0; bit < 5; bit++) {
  const enabled = `mod(floor(t*4/${1 << bit}),2)`
  stamp.push(`drawbox=x=${10 * bit}:y=0:w=10:h=10:color=white:t=fill:enable='${enabled}'`)
}

export const cases = [
  {
    codec: 'msrle',
    extension: 'avi',
    video: true,
    options: ['-vf', stamp.join(','), '-pix_fmt', 'pal8'],
  },
  { codec: 'mlp', extension: 'mkv', options: ['-strict', 'experimental'] },
  { codec: 'pcm_s32be', extension: 'aiff' },
  // Give each LATM packet its own PES timestamp. The default groups enough
  // packets to leave the last quarter second out of FFmpeg's duration estimate.
  {
    codec: 'aac_latm',
    encoder: 'aac',
    extension: 'ts',
    options: ['-mpegts_flags', '+latm', '-pes_payload_size', '0'],
  },
  { codec: 'ra_144', encoder: 'real_144', extension: 'mkv', rate: 8000 },
  { codec: 'ac3', extension: 'ac3' },
  { codec: 'eac3', extension: 'eac3' },
  { codec: 'dts', encoder: 'dca', extension: 'dts', options: ['-strict', 'experimental'] },
]

export function generate(file, { codec, encoder = codec, video, rate = 48000, options = [] }) {
  const source = video
    ? 'testsrc2=size=200x100:rate=12:duration=6'
    : 'sine=frequency=1100:sample_rate=' + rate + ':duration=6'
  const input = [
    '-v',
    'error',
    '-threads',
    '1',
    '-filter_threads',
    '1',
    '-f',
    'lavfi',
    '-i',
    source,
  ]
  execFileSync('ffmpeg', [...input, ...options, '-c', encoder, '-threads', '1', file])
  const fields = 'stream=codec_name,channels,sample_rate,width,height,pix_fmt:format=duration'
  const metadata = JSON.parse(
    execFileSync('ffprobe', ['-v', 'error', '-show_entries', fields, '-of', 'json', file]),
  )
  const properties = video
    ? { width: 200, height: 100, pix_fmt: 'pal8' }
    : { channels: 1, sample_rate: String(rate) }
  assert.deepEqual(metadata.streams, [{ codec_name: codec, ...properties }])
  assert.ok(Math.abs(Number(metadata.format.duration) - 6) < 0.05)
}
