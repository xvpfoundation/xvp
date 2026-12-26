import test from 'node:test'
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import init, { ResponseBody } from '../generated/xvp.js'
import { readBlocks, concatenate } from '../src/response.ts'

await init({ module_or_path: await readFile('packages/xvp-web/generated/xvp_bg.wasm') })

test('tiny chunks sharing a large backing store are coalesced in order', async () => {
  const bytes = new Uint8Array(1024 * 1024)
  const size = 65539
  let offset = 0
  const stream = new ReadableStream({
    pull(controller) {
      if (offset === size) return controller.close()
      bytes[offset] = offset % 251
      controller.enqueue(bytes.subarray(offset, ++offset))
    },
  })
  const blocks = await readBlocks(new Response(stream), () => ResponseBody.resource(size, 0))
  assert.equal(blocks.length, 2)
  assert.ok(blocks.every((b) => b.buffer !== bytes.buffer))
  assert.deepEqual(concatenate(blocks), bytes.subarray(0, size))
})

test('compressed length hints cannot truncate content or force a large reservation', async () => {
  for (const length of ['1', '67108864']) {
    const response = new Response('123456', { headers: { 'Content-Length': length } })
    const parts = await readBlocks(response, (n) => new ResponseBody(false, n))
    assert.ok(parts[0].buffer.byteLength <= 1024 * 1024)
    assert.equal(new TextDecoder().decode(concatenate(parts)), '123456')
  }
})

test('a range overflow stops the network stream and an early EOF fails', async () => {
  let cancelled = false
  const stream = new ReadableStream({
    pull(controller) {
      controller.enqueue(new Uint8Array(5))
    },
    cancel() {
      cancelled = true
    },
  })
  const budget = () => ResponseBody.resource(4, 7, 'bytes 7-10/20')
  await assert.rejects(readBlocks(new Response(stream), budget), /range/i)
  assert.ok(cancelled)
  await assert.rejects(readBlocks(new Response('123'), budget), /size/i)
})

test('a stream file over its limit is refused with or without a declared length', () => {
  const create = (length) => ResponseBody.resource(5, undefined, undefined, length)
  assert.throws(() => create('6'), /Adaptive media/)
  const body = create()
  try {
    assert.equal(body.accept(5), 0)
    assert.throws(() => body.accept(1), /Adaptive media/)
  } finally {
    body.free()
  }
})
