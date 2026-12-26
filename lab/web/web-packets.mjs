import assert from 'node:assert/strict'

// Installed in a fresh document before the SDK constructs its first worker.
// Delay only compressed local video requests. Observe message receipt before
// onmessage can satisfy a pending read and synchronously feed the decoder.
export function delayLocalPackets() {
  const readers = new WeakSet()
  const pending = new WeakMap()
  const stats = (window.packetDelay = {
    requests: 0,
    received: 0,
    consumed: 0,
    unexpected: 0,
    bytes: 0,
    largest: 0,
    peak: 0,
    peakBytes: 0,
    holds: [],
  })
  window.Worker = new Proxy(Worker, {
    construct(Target, args) {
      const worker = new Target(...args)
      worker.addEventListener('message', ({ data }) => {
        if (!readers.has(worker) || !(data.value instanceof EncodedVideoChunk)) return
        const packet = data.value
        stats.bytes += packet.byteLength
        stats.largest = Math.max(stats.largest, packet.byteLength)
        pending.set(packet, ++stats.received)
        stats.peak = Math.max(stats.peak, stats.received - stats.consumed)
        stats.peakBytes = Math.max(stats.peakBytes, stats.bytes)
      })
      return worker
    },
  })
  const post = Worker.prototype.postMessage
  Worker.prototype.postMessage = function (job, ...args) {
    if (job?.track === 'video' && !job.software && job.file instanceof Blob) readers.add(this)
    if (job !== null || !readers.has(this)) return post.call(this, job, ...args)
    const n = ++stats.requests
    const hold = n % 90 === 0
    const start = performance.now()
    setTimeout(
      () => {
        if (hold) stats.holds.push([n, performance.now() - start])
        post.call(this, job, ...args)
      },
      hold ? 135 : 4,
    )
  }
  const decode = VideoDecoder.prototype.decode
  VideoDecoder.prototype.decode = function (packet) {
    if (pending.get(packet) !== ++stats.consumed) stats.unexpected++
    stats.bytes -= packet.byteLength
    return decode.call(this, packet)
  }
}

export function checkPacketDelay(stats, decoded) {
  assert.equal(stats.unexpected, 0)
  assert.ok(decoded >= 800 && stats.consumed >= decoded)
  assert.ok(stats.consumed <= stats.received && stats.received <= stats.requests + 1)
  assert.ok(stats.peak >= 1 && stats.peak <= 8)
  assert.ok(stats.bytes >= 0 && stats.bytes <= stats.peakBytes)
  assert.ok(stats.largest > 0 && stats.peakBytes < 1024 * 1024 + stats.largest)
  assert.equal(stats.holds.length, 9)
  stats.holds.forEach(([request, delay], i) => {
    assert.equal(request, 90 * (i + 1))
    assert.ok(delay >= 134, 'Missing delayed request')
  })
}
