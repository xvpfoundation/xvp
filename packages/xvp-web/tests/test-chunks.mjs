import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'

// The origin only finishes the two responses after the viewer has seen
// playback. A full-response reader or serial track scheduler will time out.
export function chunkFixture(routes, dir, { published = 1, held = new Map(), base = '' } = {}) {
  assert.ok(published === 1 || published === 2)
  const tracks = ['video', 'audio'].map((type, id) => {
    const fragment = (n) => readFileSync(join(dir, 'chunk-stream' + id + '-0000' + n + '.m4s'))
    const first = published === 1 ? fragment(1) : Buffer.concat([fragment(1), fragment(2)])
    const last = fragment(published + 1)
    const prefix = '/progressive-' + type + '-'
    routes.set(base + prefix + '1.m4s', (_, res) => {
      res.writeHead(200, { 'Content-Type': type + '/mp4' })
      held.set(res, last.subarray(5))
      res.once('close', () => held.delete(res))
      res.write(first)
      res.write(last.subarray(0, 5))
    })
    return `<AdaptationSet contentType="${type}">
      <Representation id="${id}" bandwidth="${id ? 128985 : 544709}" codecs="${id ? 'mp4a.40.2' : 'avc1.640015'}" mimeType="${type}/mp4">
        <SegmentTemplate timescale="1" initialization="init-stream${id}.m4s" media="${prefix.slice(1)}$Number$.m4s"
          availabilityTimeComplete="false" availabilityTimeOffset="1.5">
          <SegmentTimeline><S t="0" d="${2 * (published + 1)}"/></SegmentTimeline>
        </SegmentTemplate>
      </Representation>
    </AdaptationSet>`
  })
  routes.set(base + '/chunks.mpd', (_, res) =>
    res.end(
      `<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="dynamic" minimumUpdatePeriod="PT1S" suggestedPresentationDelay="PT2S">
      <Period start="PT0S">${tracks.join('')}</Period></MPD>`,
    ),
  )
  return held
}

export function chunkSuite(media, dir) {
  const held = chunkFixture(media.routes, dir)
  async function closed() {
    for (let i = 0; i < 100 && held.size; i++) await delay(20)
    assert.equal(held.size, 0)
  }
  return async function checkChunks(page) {
    // There the player schedules the sound itself, one whole segment at a time.
    if (page.context().browser().browserType().name() === 'webkit')
      return console.log('Skipped DASH playback before EOF: WebKit waits for all of the sound')
    const open = async () => {
      await page.evaluate(async (url) => {
        const p = window.player
        p.volume = 0
        await Promise.race([
          p.open(url + '/chunks.mpd', { protocol: 'dash' }),
          new Promise((_, reject) => setTimeout(() => reject(Error('Waiting for EOF')), 5000)),
        ])
        if (!p.playback.live || p.playback.state !== 'paused') throw Error('Expected live')
      }, media.url)
      assert.equal(held.size, 2)
    }
    const picture = () =>
      page.evaluate(() => {
        const canvas = document.createElement('canvas')
        const video = document.querySelector('video')
        canvas.getContext('2d').drawImage(video, 0, 0, 32, 18)
        return canvas.toDataURL()
      })
    const advance = (time) =>
      page.waitForFunction((t) => window.player.playback.currentTime > t, time, { timeout: 4000 })
    try {
      await open()
      const start = await picture()
      await page.click('#play')
      await advance(0.55)
      assert.notEqual(await picture(), start)
      assert.equal(held.size, 2)
      for (const [res, tail] of held) res.end(tail)
      await advance(2.35)
      await closed()
      assert.equal(await page.evaluate(() => window.player.playback.retries), 0)
      await open()
      await page.evaluate(
        (url) => window.player.open(url + '/vod.mpd', { protocol: 'dash' }),
        media.url,
      )
      await closed()
      assert.equal(await page.evaluate(() => window.player.playback.live), false)
      // A response that stops in the middle of a piece ends like any other. Only
      // that one is asked for again, and the picture stays.
      await open()
      const [broken, whole] = held.keys()
      broken.end()
      for (let i = 0; i < 100 && (held.size < 2 || held.has(broken)); i++) await delay(20)
      assert.ok(held.size === 2 && held.has(whole) && !held.has(broken))
      assert.deepEqual(
        await page.evaluate(() => {
          const { state, retries } = window.player.playback
          return [state, retries, document.querySelectorAll('video').length]
        }),
        ['paused', 0, 1],
      )
      await page.click('#play')
      await advance(0.4)
      assert.equal(await page.evaluate(() => window.player.playback.retries), 0)
      await page.evaluate(
        (url) => window.player.open(url + '/vod.mpd', { protocol: 'dash' }),
        media.url,
      )
      await closed()
      console.log('Passed DASH playback before EOF, replacement and truncation')
    } finally {
      for (const res of held.keys()) res.destroy()
    }
  }
}
