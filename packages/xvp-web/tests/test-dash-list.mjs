import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'

// A one-fragment DVR window advances after playback starts. The full
// SegmentURL history stays in the manifest, with an open timeline repeat.
// Bound each snapshot by its explicit Period duration to avoid wall clock
// assumptions on slow hosts.
export function liveListFixture(routes, dir) {
  const chunks = ['init-stream0.m4s', ...[1, 2, 3].map((n) => `chunk-stream0-0000${n}.m4s`)].map(
    (name) => readFileSync(join(dir, name)),
  )
  let start = 0
  const ranges = chunks.map((chunk) => {
    const first = start
    start += chunk.length
    return `${first}-${start - 1}`
  })
  const total = start
  const requests = []
  let advanced = false
  routes.set('/rolling-list.mpd', (_, res) => {
    const count = advanced ? 3 : 2
    res.writeHead(200, { 'Content-Type': 'application/dash+xml', 'Cache-Control': 'no-store' })
    res.end(`<MPD type="dynamic" minimumUpdatePeriod="PT0.5S" timeShiftBufferDepth="PT2S" suggestedPresentationDelay="PT2S">
      <Period start="PT0S" duration="PT${count * 2}S">
        <AdaptationSet mimeType="video/mp4" codecs="avc1.640015">
          <SegmentList timescale="16000">
            <Initialization range="${ranges[0]}"/>
            <SegmentTimeline><S t="0" d="32000" r="-1"/></SegmentTimeline>
            ${ranges
              .slice(1, count + 1)
              .map((range) => `<SegmentURL mediaRange="${range}"/>`)
              .join('')}
          </SegmentList>
          <Representation bandwidth="544709" height="270">
            <BaseURL>rolling-list.mp4?token=fixture</BaseURL>
            <SegmentList startNumber="11"/>
          </Representation>
        </AdaptationSet>
      </Period>
    </MPD>`)
  })
  routes.set('/rolling-list.mp4', (req, res) => {
    const range = req.headers.range
    requests.push(range)
    const index = ranges.findIndex((value) => range === 'bytes=' + value)
    if (
      new URL(req.url, 'http://localhost').search !== '?token=fixture' ||
      index < 0 ||
      index === 1 ||
      (index === 3 && !advanced)
    )
      return res.writeHead(416).end()
    res.writeHead(206, {
      'Content-Type': 'video/mp4',
      'Content-Range': `bytes ${ranges[index]}/${total}`,
      'Access-Control-Expose-Headers': 'Content-Range',
      'Cache-Control': 'no-store',
    })
    res.end(chunks[index])
  })
  function verify(indices) {
    assert.deepEqual(
      requests,
      indices.map((i) => 'bytes=' + ranges[i]),
    )
  }
  return {
    advance() {
      verify([0, 2])
      advanced = true
    },
    validate() {
      verify([0, 2, 3])
    },
  }
}

export function liveListSuite(media, dir) {
  return async function checkLiveList(page) {
    const fixture = liveListFixture(media.routes, dir)
    await page.evaluate(async (url) => {
      const p = window.player
      await p.open(url + '/rolling-list.mpd', { protocol: 'dash' })
      if (!p.playback.live || p.playback.state !== 'paused') throw Error('Expected live list')
      p.play()
    }, media.url)
    const advance = (time) =>
      page.waitForFunction((t) => window.player.playback.currentTime > t, time, { timeout: 6000 })
    const picture = () =>
      page.evaluate(() => {
        const video = document.querySelector('video')
        const canvas = document.createElement('canvas')
        canvas.width = 32
        canvas.height = 18
        canvas.getContext('2d').drawImage(video, 0, 0, 32, 18)
        return canvas.toDataURL()
      })
    await advance(0.35)
    const initial = await picture()
    fixture.advance()
    await advance(2.4)
    assert.notEqual(await picture(), initial)
    assert.equal(await page.evaluate(() => window.player.playback.retries), 0)
    fixture.validate()
    console.log('Passed inherited DASH list, live expiry and byte-range refresh')
  }
}
