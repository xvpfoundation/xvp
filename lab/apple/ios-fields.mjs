import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdirSync, writeFileSync } from 'node:fs'
import { resolve, join } from 'node:path'
import { fieldSuite, filmSuite } from '../../packages/xvp-web/tests/test-shader.mjs'

// Preserve the same independently decoded field and film references as Web.
const dir = resolve(process.argv[2])
mkdirSync(dir, { recursive: true })
const media = { routes: new Map() }
fieldSuite(media)
filmSuite(media)
for (const [path, serve] of media.routes) {
  serve(null, {
    writeHead() {
      return this
    },
    end(bytes) {
      const name = path.slice(1)
      writeFileSync(join(dir, name), bytes, { flag: 'wx' })
      // Exercise the same fields through the planar YUV reader. Keep the
      // vertical chroma resolution until the field reconstruction is done.
      const planar = join(dir, 'yuv-' + name)
      const args = ['-v', 'error', '-i', '-', '-pix_fmt', 'yuv444p']
      execFileSync(
        'ffmpeg',
        [...args, '-n', '-c:v', 'libx264', '-qp', '0', '-g', '10', '-threads', '1', planar],
        { input: bytes },
      )
      const reference = execFileSync('ffmpeg', [...args, '-f', 'rawvideo', '-'], {
        input: bytes,
        maxBuffer: 2e6,
      })
      const decoded = execFileSync(
        'ffmpeg',
        ['-v', 'error', '-i', planar, '-pix_fmt', 'yuv444p', '-f', 'rawvideo', '-'],
        { maxBuffer: 2e6 },
      )
      assert.ok(reference.equals(decoded), 'Lossless YUV field conversion changed samples')
    },
  })
}
// Independent 4:2:0 reference, with a different value on every plane
// and film frame. Build the 2:3 pairing explicitly at 30000/1001 fps.
const size = (128 * 64 * 3) / 2
const input = Buffer.alloc(size * 60)
const phase = [0, 0, 1, 1, 1, 2, 2, 3, 3, 3]
for (let n = 0; n < 60; n++) {
  let offset = n * size
  for (const [width, height, start, delta] of [
    [128, 64, 24, 4],
    [64, 32, 58, 3],
    [64, 32, 200, -3],
  ]) {
    for (let y = 0; y < height; y++) {
      const film = Math.floor(n / 5) * 4 + phase[2 * (n % 5) + (y % 2)]
      input.fill(start + film * delta, offset, offset + width)
      offset += width
    }
  }
}
const encode = (name, count) => {
  const path = join(dir, name + '.mov')
  const bytes = input.subarray(0, count * size)
  execFileSync(
    'ffmpeg',
    [
      '-v',
      'error',
      '-n',
      '-f',
      'rawvideo',
      '-pix_fmt',
      'yuv420p',
      '-s',
      '128x64',
      '-r',
      '30000/1001',
      '-i',
      '-',
      '-f',
      'lavfi',
      '-i',
      'sine=frequency=600:sample_rate=48000:duration=2.002',
      '-c:a',
      'pcm_s16le',
      '-c:v',
      'libx264',
      '-qp',
      '0',
      '-g',
      '10',
      '-threads',
      '1',
      path,
    ],
    { input: bytes },
  )
  const check = execFileSync(
    'ffmpeg',
    ['-v', 'error', '-i', path, '-map', '0:v', '-f', 'rawvideo', '-pix_fmt', 'yuv420p', '-'],
    { maxBuffer: 2e6 },
  )
  assert.ok(check.equals(bytes))
}
encode('fractional', 60)
encode('incomplete', 58)
console.log('TEST_RUNNER_XVP_FIELDS=' + dir)
