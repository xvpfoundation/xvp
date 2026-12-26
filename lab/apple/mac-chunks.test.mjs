import assert from 'node:assert/strict'
import { EventEmitter } from 'node:events'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { chunkFixture } from '../../packages/xvp-web/tests/test-chunks.mjs'

test('DASH replacement receives the extra fragment without completing either track', (t) => {
  const dir = mkdtempSync(join(tmpdir(), 'xvp-chunks-'))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  const fragment = (id, n) =>
    Buffer.from(Array.from({ length: 12 }, (_, i) => 100 * id + 20 * n + i))
  for (const id of [0, 1]) {
    for (const n of [1, 2, 3])
      writeFileSync(join(dir, 'chunk-stream' + id + '-0000' + n + '.m4s'), fragment(id, n))
  }
  const routes = new Map()
  const held = chunkFixture(routes, dir)
  chunkFixture(routes, dir, { published: 2, base: '/two', held })
  for (const [prefix, count] of [
    ['', 1],
    ['/two', 2],
  ]) {
    let manifest
    routes.get(prefix + '/chunks.mpd')(null, {
      end(value) {
        manifest = value
      },
    })
    assert.ok(manifest.includes('<S t="0" d="' + 2 * (count + 1) + '"/>'))
    const responses = []
    for (const [id, type] of ['video', 'audio'].entries()) {
      const response = new EventEmitter()
      responses.push(response)
      const chunks = []
      response.writeHead = (status) => assert.equal(status, 200)
      response.write = (data) => chunks.push(data)
      routes.get(prefix + '/progressive-' + type + '-1.m4s')(null, response)
      const full = Buffer.concat(Array.from({ length: count + 1 }, (_, i) => fragment(id, i + 1)))
      assert.deepEqual(Buffer.concat(chunks), full.subarray(0, count * 12 + 5))
      assert.deepEqual(held.get(response), full.subarray(count * 12 + 5))
    }
    assert.equal(held.size, 2)
    for (const response of responses) response.emit('close')
    assert.equal(held.size, 0)
  }
})
