import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdirSync, readFileSync } from 'node:fs'
import { join, resolve } from 'node:path'

// Solid frames keep input bytes small even when a decoded surface is large.
// One additional chroma pair crosses the reader's exact area limit.
const dir = resolve(process.argv[2] ?? '.lab/ios-limits')
mkdirSync(dir, { recursive: true })
for (const size of ['4096x2304', '4098x2304', '7680x4320']) {
  for (const codec of ['ffv1', 'libx264']) {
    const path = join(dir, size + (codec === 'ffv1' ? '.mkv' : '.mp4'))
    const options = codec === 'ffv1' ? ['-level', '3'] : ['-preset', 'ultrafast', '-g', '1']
    execFileSync(
      'ffmpeg',
      [
        '-v',
        'error',
        '-nostdin',
        '-y',
        '-f',
        'lavfi',
        '-i',
        'color=c=red:size=' + size + ':r=4:d=0.5',
        '-c:v',
        codec,
        '-threads',
        '1',
        '-fflags',
        '+bitexact',
        ...options,
        path,
      ],
      { timeout: 60000 },
    )
    const frames = execFileSync(
      'ffprobe',
      [
        '-v',
        'error',
        '-threads',
        '1',
        '-select_streams',
        'v',
        '-show_entries',
        'frame=width,height',
        '-of',
        'json',
        path,
      ],
      { timeout: 30000 },
    )
    assert.deepEqual(
      JSON.parse(frames).frames.map((f) => f.width + 'x' + f.height),
      [size, size],
    )
    const bytes = readFileSync(path)
    console.log(size, codec, bytes.length, createHash('sha256').update(bytes).digest('hex'))
  }
}
