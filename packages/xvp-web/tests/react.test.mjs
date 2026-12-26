import { test } from 'node:test'
import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'

test('React knows the tag, its properties and its events', () => {
  const root = fileURLToPath(new URL('../../..', import.meta.url))
  const project = 'packages/xvp-web/tests/react'
  const { status, stdout } = spawnSync('node_modules/.bin/tsc', ['--project', project], {
    cwd: root,
  })
  assert.equal(status, 0, String(stdout))
})
