// Writes HDR films to a folder for the Swift tests, which find it by XVP_HDR.
import { mkdirSync, writeFileSync } from 'node:fs'
import { resolve, join } from 'node:path'
import { dynamicPayload, hdrPair } from '../../packages/xvp-web/tests/hdr-plus.mjs'
import { hdrFixture } from '../../packages/xvp-web/tests/test-hdr.mjs'

const dir = resolve(process.argv[2])
mkdirSync(dir, { recursive: true })
for (const transfer of ['smpte2084', 'arib-std-b67'])
  writeFileSync(join(dir, transfer + '.mp4'), hdrFixture(transfer), { flag: 'wx' })
const [fixed, dynamic] = hdrPair(hdrFixture('smpte2084', true))
writeFileSync(join(dir, 'hdr10.mp4'), fixed, { flag: 'wx' })
writeFileSync(join(dir, 'hdr-plus.mp4'), dynamic, { flag: 'wx' })
for (const index of [0, 1])
  writeFileSync(join(dir, 'curve-' + index + '.bin'), dynamicPayload(index === 1), { flag: 'wx' })
console.log('TEST_RUNNER_XVP_HDR=' + dir)
