import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, readdirSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { affected, areas, needsRust } from './affected.mjs'

test('a change affects its own area and what builds on it', () => {
  assert.deepEqual(affected(['crates/xvp-core/src/lib.rs']), areas)
  assert.deepEqual(affected(['testdata/Clip.mp4']), areas)
  assert.deepEqual(affected(['packages/xvp-web/src/sdk.ts']), ['web', 'lab', 'site'])
  assert.deepEqual(affected(['packages/xvp-apple/Sources/XVP/Media.swift']), ['apple'])
  assert.deepEqual(affected(['lab/apple/ios-keys.mjs']), ['apple', 'lab'])
  assert.deepEqual(affected(['apps/site/build.mjs', 'apps/android/build.gradle.kts']), [
    'android',
    'site',
  ])
  assert.deepEqual(affected(['docs/development.md', 'lab/README.md']), [])
  assert.deepEqual(affected(['something/new.txt']), areas)
  assert.deepEqual(affected(['.github/workflows/check.yml']), areas)
  assert.deepEqual(affected(['.github/workflows/release.yml']), [])
})

test('a file that another area reads affects that area too', () => {
  const expected = {
    'apps/site/content/news/one-engine-for-web-streams.md': ['site'],
    'apps/site/src/fonts/mona-sans.woff2': ['web', 'lab', 'site'],
    'lab/compare/METHOD.md': ['site'],
    'lab/compare/report.mjs': ['lab', 'site'],
    'lab/web/browsers.mjs': ['web', 'lab'],
    'lab/shared/server.mjs': ['web', 'lab'],
    'samples/night-signal.mp4': ['web', 'apple', 'android', 'lab', 'site'],
    'apps/ios/Brand.xcassets/Contents.json': ['apple', 'site'],
    'apps/macos/XVP.icns': ['apple', 'site'],
    'apps/android/src/main/res/values/brand.xml': ['android', 'site'],
    'crates/xvp-android-library/Cargo.toml': ['android'],
    'LICENSES/BSD-2-Clause-dav1d.txt': ['android'],
    'apps/site/reference/apple/0.1.0.json': ['apple', 'site'],
    'Package.swift': ['apple'],
    'script/check-apple-package.py': ['apple'],
    'script/reference/web.mjs': ['web', 'site'],
    'script/reference/reference.mjs': ['web', 'apple', 'android', 'site'],
    'apps/web/main.ts': ['web', 'lab'],
    'apps/xvp-app/main.ts': ['web'],
  }
  for (const [path, found] of Object.entries(expected))
    assert.deepEqual(affected([path]), found, path)
})

test('only Rust changes need the workspace tests', () => {
  assert.ok(needsRust(['crates/xvp-apple/src/lib.rs']))
  assert.ok(needsRust(['Cargo.lock']))
  assert.ok(needsRust(['codecs/configure.sh']))
  assert.ok(needsRust(['script/build-codecs.sh']))
  assert.ok(needsRust(['.github/workflows/check.yml']))
  assert.ok(
    !needsRust(['apps/site/build.mjs', 'packages/xvp-web/src/sdk.ts', 'crates/a/README.md']),
  )
})

test('every app and package belongs to an area', () => {
  for (const root of ['apps', 'packages'])
    for (const entry of readdirSync(root, { withFileTypes: true }))
      if (entry.isDirectory() && !entry.name.startsWith('.'))
        assert.notDeepEqual(affected([`${root}/${entry.name}/file`]), areas, entry.name)
})

/** What the workflow gets for a change since this commit. */
function outputs(base) {
  const folder = mkdtempSync(join(tmpdir(), 'xvp-affected-'))
  const env = { ...process.env, GITHUB_OUTPUT: join(folder, 'output') }
  execFileSync('node', ['script/affected.mjs', '--ci', base], { env })
  const given = readFileSync(env.GITHUB_OUTPUT, 'utf8').matchAll(/^(\w+)=(true|false)$/gm)
  rmSync(folder, { recursive: true })
  return Object.fromEntries(Array.from(given, ([, name, value]) => [name, value]))
}

test('a start by hand checks everything', () => {
  assert.deepEqual(outputs(''), { rust: 'true', node: 'true' })
})

test('the workflow gets every answer that it asks for', () => {
  const names = Object.keys(outputs('HEAD'))
  // It leaves out a step without a word if the answer is missing.
  const workflow = readFileSync('.github/workflows/check.yml', 'utf8')
  const asked = workflow.matchAll(/steps\.affected\.outputs\.(\w+)/g)
  const steps = new Set(Array.from(asked, ([, name]) => name))
  assert.deepEqual([...steps].toSorted(), names.toSorted())
})
