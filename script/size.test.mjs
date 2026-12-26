import assert from 'node:assert/strict'
import test from 'node:test'
import { counted } from './size.mjs'

const diff = (...fields) => fields.map((field) => field + '\0').join('')

test('added lines count, the largest file first', () => {
  const numstat = diff('3\t90\tcrates/xvp-core/src/lib.rs', '20\t0\tdocs/testing.md')
  assert.deepEqual(counted(numstat), [
    { path: 'docs/testing.md', added: 20 },
    { path: 'crates/xvp-core/src/lib.rs', added: 3 },
  ])
  assert.deepEqual(counted(''), [])
})

test('a moved file counts with its new lines only', () => {
  const numstat = diff('2\t1\t', 'apps/web/old.ts', 'apps/web/new.ts', '5\t0\tapps/web/main.ts')
  assert.deepEqual(counted(numstat), [
    { path: 'apps/web/main.ts', added: 5 },
    { path: 'apps/web/new.ts', added: 2 },
  ])
})

test('what tools write does not count', () => {
  const paths = [
    'Cargo.lock',
    'apps/site/package-lock.json',
    'apps/site/reference/web/0.1.0.json',
    'packages/xvp-android/core/api/core.api',
    'packages/xvp-apple/public-api-macos.txt',
    'testdata/stream/master.m3u8',
  ]
  assert.deepEqual(counted(diff(...paths.map((path) => `900\t0\t${path}`))), [])
  assert.deepEqual(counted(diff('-\t-\tbrand/png/icon.png')), [])
})
