// Supplement the timeline audit. Preserve all diagnostics on stderr and
// compare every decoded component in a separate clean package consumer.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'

const pins = JSON.parse(readFileSync(new URL('../shared/conformance.json', import.meta.url)))
const digest = (bytes) => createHash('sha256').update(bytes).digest('hex')
const files = [
  ['atrac3p-wave.wav', 0, 0, 44100, 0, 277, 567296],
  ['cook.rm', 0, 0, 44100, 0, 718, 735232],
  ['rv30.rm', 168, 116, 8000, 61, 286, 73216],
  ['msmpeg4v1.avi', 352, 240, 0, 50, 0, 0],
].map(([name, width, height, rate, frames, blocks, samples]) => {
  const path = resolve('.lab/conformance/clips', name)
  const pin = pins.find(
    (p) => p.codec + (p.variant ? '-' + p.variant : '') + '.' + p.container === name,
  )
  const sha256 = digest(readFileSync(path))
  assert.equal(sha256, pin.sha256)
  return { name, path, sha256, width, height, rate, frames, blocks, samples }
})

function reference(file, video) {
  const block = file.name === 'atrac3p-wave.wav' ? ['-max_size', '280'] : []
  const output = video
    ? ['-map', '0:v:0', '-fps_mode', 'passthrough', '-pix_fmt', 'nv12', '-f', 'rawvideo']
    : ['-map', '0:a:0', '-ac', '2', '-f', 's16le']
  return execFileSync(
    'ffmpeg',
    [
      '-nostdin',
      '-v',
      'error',
      '-threads',
      '1',
      '-protocol_whitelist',
      'file',
      ...block,
      '-i',
      file.path,
      ...output,
      'pipe:1',
    ],
    { timeout: 30000, maxBuffer: 8 * 1024 * 1024, stdio: ['ignore', 'pipe', 'inherit'] },
  )
}

assert.equal(process.argv.length, 3, 'Expected extracted SDK path')
console.log(
  execFileSync('ffmpeg', ['-version'], { encoding: 'utf8' }).split('\n').slice(0, 3).join('\n'),
)
const folder = mkdtempSync(join(tmpdir(), 'xvp-content-'))
try {
  const sdk = join(folder, 'reader')
  const inputs = join(folder, 'inputs.json')
  writeFileSync(inputs, JSON.stringify(files))
  for (const part of [
    'Package.swift',
    'Sources',
    'Tests/XVPTests/Fixtures',
    'XVPBridge.xcframework',
  ]) {
    execFileSync('ditto', [resolve(process.argv[2], part), join(sdk, part)])
  }
  execFileSync('ditto', [
    'lab/apple/ios-client/ContentTests.swift',
    join(sdk, 'Tests/XVPTests/ContentTests.swift'),
  ])
  execFileSync(
    'xcrun',
    [
      'swift',
      'test',
      '--package-path',
      sdk,
      '--jobs',
      '3',
      '--no-parallel',
      '-Xswiftc',
      '-warnings-as-errors',
      '--filter',
      'ContentTests.packedOutput',
    ],
    { env: { ...process.env, XVP_CONTENTS: inputs }, stdio: 'inherit', timeout: 180000 },
  )
  let differences = 0
  for (const [index, file] of files.entries()) {
    for (const [format, size] of [
      ['nv12', (file.width * file.height * file.frames * 3) / 2],
      ['pcm', file.samples * 4],
    ]) {
      const actual = readFileSync(join(folder, index + '.' + format))
      assert.equal(actual.length, size)
      if (!size) continue
      const expected = reference(file, format === 'nv12')
      assert.equal(expected.length, size)
      let changed = 0,
        largest = 0
      const pcm = format === 'pcm'
      for (let i = 0; i < size; i += pcm ? 2 : 1) {
        const change = Math.abs(
          pcm ? expected.readInt16LE(i) - actual.readInt16LE(i) : expected[i] - actual[i],
        )
        if (change) changed++
        largest = Math.max(largest, change)
      }
      console.log(
        'XVP CONTENT',
        file.name,
        format,
        'bytes',
        size,
        'changed',
        changed,
        'max',
        largest,
        'reference',
        digest(expected),
        'sdk',
        digest(actual),
      )
      differences += changed
    }
  }
  assert.equal(differences, 0, 'Differences from the standalone decode')
} finally {
  rmSync(folder, { recursive: true, force: true })
}
