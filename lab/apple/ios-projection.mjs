import { execFileSync } from 'node:child_process'
import { mkdirSync, writeFileSync } from 'node:fs'
import { resolve, join } from 'node:path'
import { shaderSuite } from '../../packages/xvp-web/tests/test-shader.mjs'

// Use precisely the same RGB and tagged YUV quadrants and marker as Web.
const dir = resolve(process.argv[2])
mkdirSync(dir, { recursive: true })
const media = { routes: new Map() }
shaderSuite(media)
shaderSuite(media, true)
for (const [path, serve] of media.routes) {
  serve(null, {
    writeHead() {
      return this
    },
    end(bytes) {
      writeFileSync(join(dir, path.slice(1)), bytes, { flag: 'wx' })
    },
  })
}
// Two opaque RGB frames just over the packed-surface budget.
execFileSync('ffmpeg', [
  '-v',
  'error',
  '-n',
  '-i',
  join(dir, 'quadrants.mov'),
  '-vf',
  'scale=2688:1344:flags=neighbor',
  '-frames:v',
  '2',
  '-c:v',
  'qtrle',
  '-pix_fmt',
  'rgb24',
  join(dir, 'large.mov'),
])
console.log('TEST_RUNNER_XVP_PROJECTION=' + dir)
