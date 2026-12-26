// Writes a film with several angles for the Swift tests, which find it by XVP_ANGLES.
import { createHash } from 'node:crypto'
import { writeFileSync } from 'node:fs'
import { angleFixture } from '../../packages/xvp-web/tests/test-angles.mjs'

const file = process.argv[2] ?? '.lab/ios-angles.mp4'
const bytes = angleFixture()
writeFileSync(file, bytes)
console.log(file, createHash('sha256').update(bytes).digest('hex'))
