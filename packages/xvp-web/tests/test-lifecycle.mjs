import assert from 'node:assert/strict'
import { setTimeout as sleep } from 'node:timers/promises'

// Track resources the SDK must release explicitly, even without garbage collection.
function instrument() {
  const sources = new Set()
  const contexts = new Set()
  const create = URL.createObjectURL
  const revoke = URL.revokeObjectURL
  URL.createObjectURL = (object) => {
    const url = create(object)
    if (object instanceof MediaSource) sources.add(url)
    return url
  }
  URL.revokeObjectURL = (url) => {
    sources.delete(url)
    revoke(url)
  }
  window.AudioContext = class extends AudioContext {
    constructor(...args) {
      super(...args)
      contexts.add(this)
      this.addEventListener('statechange', () => {
        if (this.state === 'closed') contexts.delete(this)
      })
    }
  }
  window.released = () => !sources.size && !contexts.size && !document.querySelector('#stage > *')
}

export async function checkLifecycle(browser, appURL, mediaURL, cycles) {
  const page = await browser.newPage()
  const errors = []
  page.on('pageerror', (error) => errors.push(error.message))
  await page.addInitScript(instrument)
  await page.goto(appURL)
  await page.waitForFunction(() => window.player || window.failure)
  assert.equal(await page.evaluate(() => window.failure), undefined)
  const session =
    browser.browserType().name() === 'chromium' ? await page.context().newCDPSession(page) : null
  if (!session) console.log('Skipped Chromium-only heap and DOM diagnostics')
  const samples = []
  for (let cycle = 0; cycle < cycles; cycle++) {
    // Either operation may reject first. Observe both immediately and retain
    // the same 15 s deadline across the entire setup and request sequence.
    const requests = []
    const track = (request) => {
      if (request.url().startsWith(mediaURL + '/')) {
        if (requests.length === 8) requests.shift()
        requests.push(new URL(request.url()).pathname)
      }
    }
    page.on('request', track)
    try {
      await Promise.all([
        page.waitForRequest(mediaURL + '/hang', { timeout: 15000 }),
        page.evaluate(async (url) => {
          const player =
            window.player ?? (await window.createPlayer(document.querySelector('#stage')))
          window.player = player
          await player.open(url + '/wmv-wmv2-wmav2.wmv')
          player.seek(2)
          await player.open(url + '/vod.mpd')
          player.seek(3)
          await player.open(url + '/live.m3u8')
          window.interrupted = player
            .open(url + '/hang', { protocol: 'hls' })
            .catch((error) => error.name)
        }, mediaURL),
      ])
    } catch (error) {
      console.error('Lifecycle setup failed', { cycle: cycle + 1, requests, errors })
      throw error
    } finally {
      page.off('request', track)
    }
    const reason = await page.evaluate(() => {
      window.player.destroy()
      window.player = undefined
      return window.interrupted
    })
    assert.equal(reason, 'AbortError')
    await page.waitForFunction(() => window.released(), null, { timeout: 4000 })
    for (let i = 0; i < 40 && page.workers().length; i++) await sleep(50)
    assert.equal(page.workers().length, 0, 'Codec worker remained alive after destruction')
    assert.deepEqual(errors, [])
    // Memory is diagnostic. Browser caches and allocator behavior vary by build.
    if (!session) continue
    await session.send('HeapProfiler.collectGarbage')
    const { usedSize, backingStorageSize } = await session.send('Runtime.getHeapUsage')
    const { nodes, jsEventListeners } = await session.send('Memory.getDOMCounters')
    samples.push({
      cycle: cycle + 1,
      heapKiB: Math.round(usedSize / 1024),
      buffersKiB: Math.round(backingStorageSize / 1024),
      nodes,
      jsEventListeners,
    })
  }
  if (samples.length) console.table(samples)
  console.log('Passed', cycles, 'player lifetimes including cancellation during a blocked manifest')
  await page.close()
}
