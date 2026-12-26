import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { resolve, join } from 'node:path'
import { serveCaptions } from '../../packages/xvp-web/tests/cea-media.mjs'

// Preserve the same four service identifiers, controls and words as Web.
const dir = resolve(process.argv[2])
mkdirSync(dir)
serveCaptions(new Map(), dir, 1, true)
for (const [file, parts] of [
  ['services.ts', ['captions0.ts', 'captions1.ts', 'captions2.ts']],
  ['services.mp4', ['cc-init.mp4', 'frag0.m4s', 'frag1.m4s', 'frag2.m4s']],
]) {
  const buffers = parts.map((name) => readFileSync(join(dir, name)))
  writeFileSync(join(dir, file), Buffer.concat(buffers), { flag: 'wx' })
}
console.log('TEST_RUNNER_XVP_CEA=' + dir)
