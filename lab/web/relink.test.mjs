import assert from 'node:assert/strict'
import { execFileSync, spawnSync } from 'node:child_process'
import {
  appendFileSync,
  cpSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  utimesSync,
  writeFileSync,
} from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'

test('relinking bundle rebuilds byte for byte and a damaged worker invalidates the cache', (t) => {
  const cwd = mkdtempSync(join(tmpdir(), 'xvp-relink-'))
  t.after(() => rmSync(cwd, { force: true, recursive: true }))
  const folder = 'packages/xvp-web/public/codecs'
  const out = join(cwd, folder)
  cpSync(folder, out, { recursive: true })
  const archive = join(out, 'source.tar.gz')
  const sources = [
    'LICENSE',
    'codecs/README.md',
    'codecs/av2.c',
    'codecs/avm.sh',
    'codecs/bundle.py',
    'codecs/configure.sh',
    'codecs/dovi.c',
    'codecs/ivf.c',
    'codecs/libraries.sh',
    'codecs/link.sh',
    'codecs/midi.c',
    'codecs/single-thread.sh',
    'codecs/wasm.ini',
    'codecs/worker.c',
    'script/build-codecs.sh',
  ]
  assert.deepEqual(
    execFileSync('tar', ['-tzf', archive], { encoding: 'utf8' }).trim().split('\n'),
    sources,
  )
  execFileSync('tar', ['-xzf', archive], { cwd })
  for (const name of sources) {
    const restored = join(cwd, name)
    assert.deepEqual(readFileSync(restored), readFileSync(name))
    utimesSync(restored, 123456789, 123456789)
  }
  execFileSync('python3', ['codecs/bundle.py', 'second.tar.gz', ...sources.reverse()], { cwd })
  assert.deepEqual(readFileSync(join(cwd, 'second.tar.gz')), readFileSync(archive))
  // Supply an invalid upstream archive so a cache miss always stops locally
  // at the pinned checksum, before fetching or executing any build tools.
  mkdirSync(join(cwd, '.tools'))
  writeFileSync(join(cwd, '.tools', 'ffmpeg-9.0.3.tar.xz'), 'invalid')
  const script = ['script/build-codecs.sh']
  execFileSync('bash', script, { cwd })
  appendFileSync(join(out, 'reader.wasm'), 'changed')
  const invalid = spawnSync('bash', script, { cwd, encoding: 'utf8' })
  assert.equal(invalid.status, 1)
  assert.match(invalid.stdout, /ffmpeg-9\.0\.3\.tar\.xz: FAILED/)
})

test('the shipped Rust engine does not expose the workspace or Cargo home', () => {
  const wasm = readdirSync('dist/assets').filter((file) => /^xvp_bg-.*\.wasm$/.test(file))
  assert.equal(wasm.length, 1)
  const bytes = readFileSync(join('dist/assets', wasm[0]))
  for (const dir of [process.cwd(), process.env.CARGO_HOME, process.env.HOME]) {
    if (dir && dir.length > 3) assert.equal(bytes.includes(dir), false, 'Found a local build path')
  }
})
