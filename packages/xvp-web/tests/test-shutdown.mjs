import assert from 'node:assert/strict'
import { setTimeout as sleep } from 'node:timers/promises'

async function waitForExit(page) {
  // Browser protocol notifications can trail the page's acknowledgment.
  for (let i = 0; i < 40 && page.workers().length; i++) await sleep(50)
  assert.equal(page.workers().length, 0)
}

export async function checkShutdown(page, url) {
  await page.evaluate(async (source) => {
    const p = window.player
    p.volume = 0
    await p.open(source + '/movie.mp4', { protocol: 'file', software: true })
    p.play()
  }, url)
  try {
    await page.waitForFunction(() => window.player.playback.currentTime > 0.1, null, {
      timeout: 5000,
    })
  } catch (error) {
    const startup = await page
      .evaluate(() => {
        const { state, decoder, currentTime, presented, dropped, retries } = window.player.playback
        const surface = document.querySelector('#stage canvas')
        return {
          state,
          decoder,
          currentTime,
          presented,
          dropped,
          retries,
          size: surface && [surface.width, surface.height],
          visible: document.visibilityState,
          buffered: window.player.buffered.slice(-2),
        }
      })
      .catch(() => undefined)
    console.error('Before shutdown', page.workers().length, JSON.stringify(startup))
    throw error
  }
  assert.ok(page.workers().length > 0)
  const playing = await page.evaluate(async () => {
    const p = window.player
    window.player = undefined
    return p.shutdown()
  })
  assert.ok(playing.acknowledgedWorkers > 0)
  assert.equal(playing.forcedWorkers, 0)
  await waitForExit(page)

  // Start real codec workers and block in the application's byte supplier.
  // Distinguish cancellation of host reads from worker acknowledgments.
  for (const mode of ['graceful', 'unresponsive', 'immediate']) {
    const result = await page.evaluate(async (scenario) => {
      const stage = document.getElementById('stage')
      const p = window.player ?? (await window.createPlayer(stage))
      window.player = undefined
      let entered = 0,
        cancelled = 0,
        stopMessages = 0
      const post = Worker.prototype.postMessage
      Worker.prototype.postMessage = function (message, ...rest) {
        if (message === 'shutdown') {
          stopMessages++
          if (scenario === 'unresponsive' && stopMessages === 1) return
        }
        return post.call(this, message, ...rest)
      }
      // The first read holds no movie header, so a codec worker takes over.
      // Its reads never finish.
      const scanned = new WeakSet()
      const unknown = () => ({
        size: 5 * 1024 * 1024,
        read(_offset, count, signal) {
          if (!scanned.has(this)) {
            scanned.add(this)
            return new Uint8Array(count).fill(1)
          }
          entered++
          return new Promise((_, reject) => {
            signal.addEventListener(
              'abort',
              () => {
                cancelled++
                reject(signal.reason)
              },
              { once: true },
            )
          })
        },
      })
      const probes = []
      const startProbe = (signal) =>
        p.probe(unknown(), signal).then(
          () => 'accepted',
          (e) => e.name,
        )
      const first = new AbortController()
      try {
        for (let i = 0; i < 4; i++) probes.push(startProbe(i === 0 ? first.signal : undefined))
        if ((await startProbe()) !== 'RangeError') throw Error('Missing probe limit')
        const waitForReads = async (count) => {
          const end = performance.now() + 8000
          while (entered < count) {
            if (performance.now() > end) throw Error('Expected ' + count + ' active probe reads')
            await new Promise((resolve) => setTimeout(resolve, 10))
          }
        }
        await waitForReads(4)
        first.abort()
        if ((await probes[0]) !== 'AbortError')
          throw Error('Cancelled probe did not release its slot')
        probes.push(startProbe())
        await waitForReads(5)
        const start = performance.now()
        if (scenario === 'immediate') p.destroy()
        const shutdown = p.shutdown()
        if (shutdown !== p.shutdown() || stage.childElementCount || cancelled !== 5)
          throw Error('Teardown must detach and cancel synchronously')
        p.destroy()
        const counts = await shutdown
        const elapsed = performance.now() - start
        if ((await Promise.all(probes)).some((v) => v !== 'AbortError'))
          throw Error('Probe outlived teardown')
        if ((await startProbe()) !== 'Error') throw Error('Disposed player accepted a new probe')
        return { counts, stopMessages, elapsed }
      } finally {
        p.destroy()
        Worker.prototype.postMessage = post
      }
    }, mode)
    const forced = mode === 'immediate' ? 4 : mode === 'unresponsive' ? 1 : 0
    assert.deepEqual(result.counts, { acknowledgedWorkers: 4 - forced, forcedWorkers: forced })
    assert.equal(result.stopMessages, mode === 'immediate' ? 0 : 4)
    if (mode === 'unresponsive') assert.ok(result.elapsed >= 1450)
    assert.ok(result.elapsed < 3000)
    await waitForExit(page)
  }
  console.log(
    'Passed acknowledged shutdown, forced stop, probe cap, cancellation and repeated destroy',
  )
}
