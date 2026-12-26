import { mkdirSync, writeFileSync } from 'node:fs'
import { resolve, join } from 'node:path'
import { fixture, frameProfiles } from '../../packages/xvp-web/tests/test-frame-accuracy.mjs'

// Only generated, stamped videos. Reuse the browser comparison's exact
// encoder settings and independently probed presentation timestamps.
const dir = resolve(process.argv[2] ?? '.lab/ios-frames')
mkdirSync(dir, { recursive: true })
const index = []
for (const profile of frameProfiles) {
  const { name, pts, bytes, hash } = fixture(...profile)
  const file = name + '.' + profile[2]
  writeFileSync(join(dir, file), bytes)
  index.push({ file, pts, hash })
  console.log(file, hash)
}
writeFileSync(join(dir, 'index.json'), JSON.stringify(index))
