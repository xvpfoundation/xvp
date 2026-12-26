// Writes songs that follow each other without a gap to a folder for the tests, which find it by
// XVP_SEQUENCE.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdirSync } from 'node:fs'
import { resolve, join } from 'node:path'

const dir = resolve(process.argv[2])
mkdirSync(dir, { recursive: true })
for (const [name, codec, channels] of [
  ['stereo.flac', 'flac', 2],
  ['stereo.m4a', 'alac', 2],
  ['mono.wav', 'pcm_s16le', 1],
]) {
  const pcm = Buffer.alloc(44100 * 2 * channels)
  for (let n = 0; n < 44100; n++) {
    pcm.writeInt16LE(((n * 71) % 31001) - 15500, n * channels * 2)
    if (channels === 2) pcm.writeInt16LE(12000 - ((n * 11) % 24001), n * 4 + 2)
  }
  const path = join(dir, name)
  execFileSync(
    'ffmpeg',
    [
      '-v',
      'error',
      '-n',
      '-f',
      's16le',
      '-ar',
      '44100',
      '-ac',
      String(channels),
      '-i',
      '-',
      '-c:a',
      codec,
      path,
    ],
    { input: pcm },
  )
  const check = execFileSync('ffmpeg', ['-v', 'error', '-i', path, '-f', 's16le', '-'])
  assert.ok(pcm.equals(check))
}
console.log('TEST_RUNNER_XVP_SEQUENCE=' + dir)
