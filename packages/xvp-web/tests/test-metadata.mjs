import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'

export function event(scheme, pts, payload) {
  const name = Buffer.from(scheme + '\0live\0')
  const header = Buffer.alloc(32)
  header.writeUInt32BE(header.length + name.length + payload.length)
  header.write('emsg', 4)
  header[8] = 1
  header.writeUInt32BE(1000, 12)
  header.writeBigUInt64BE(BigInt(pts), 16)
  header.writeUInt32BE(500, 24)
  header.writeUInt32BE(7, 28)
  return Buffer.concat([header, name, payload])
}
export function eventSuite(media, dir) {
  const read = (name) => readFileSync(join(dir, name))
  const send = (path, body) => media.routes.set('/' + path, (_, res) => res.end(body))
  const label = Buffer.from('صوت')
  const tag = Buffer.concat([Buffer.from('ID3\x04\0\0\0\0\0\0TIT2\0\0\0\0\0\0\x03'), label])
  tag[9] = tag.length - 10
  tag[17] = label.length + 1
  const title = event('https://aomedia.org/emsg/ID3', 250, tag)
  const cue = event('urn:example:cue', 750, Buffer.from([1, 0, 2]))
  const invalid = event('urn:example:bad', 500, Buffer.alloc(0))
  invalid.writeUInt32BE(0, 12)
  const oversized = event('urn:example:large', 125, Buffer.alloc(8192))
  const segment = Buffer.concat([
    invalid,
    oversized,
    cue,
    title,
    title,
    read('chunk-stream0-00001.m4s'),
  ])
  send(
    'events.m3u8',
    `#EXTM3U
#EXT-X-VERSION:7
#EXT-X-TARGETDURATION:2
#EXT-X-MAP:URI="init-stream0.m4s"
#EXTINF:2,
events-1.m4s
#EXT-X-DISCONTINUITY
#EXT-X-MAP:URI="init-stream0.m4s"
#EXTINF:2,
events-2.m4s
#EXT-X-ENDLIST
`,
  )
  send('events-1.m4s', segment)
  send('events-2.m4s', segment)
  send(
    'events.mpd',
    read('vod.mpd').toString().replaceAll('media="chunk-stream', 'media="events-stream'),
  )
  for (let track = 0; track < 2; track++) {
    for (let i = 1; i <= (track ? 4 : 3); i++) {
      const part = 'stream' + track + '-0000' + i + '.m4s'
      const bytes = read('chunk-' + part)
      send('events-' + part, i === 1 ? Buffer.concat([title, cue, bytes]) : bytes)
    }
  }
  return async (page) => {
    for (const [path, count] of [
      ['events.m3u8', 4],
      ['events.mpd', 2],
    ]) {
      await page.evaluate(
        async (url) => {
          const p = window.player
          p.volume = 0
          await p.open(new URL(url))
        },
        media.url + '/' + path,
      )
      await page.waitForFunction((n) => window.player.metadataBetween(0, 6).length >= n, count, {
        timeout: 4000,
      })
      const events = await page.evaluate(() => {
        const p = window.player
        for (const [a, b] of [
          [-1, 2],
          [0, NaN],
          [3, 3],
          [2, 1],
          [0, Infinity],
        ]) {
          try {
            p.metadataBetween(a, b)
            throw Error('Invalid range accepted')
          } catch (e) {
            if (!(e instanceof RangeError)) throw e
          }
        }
        const one = p.metadataBetween(0.25, 0.75)
        if (one.length !== 1 || one[0].title !== 'صوت') throw Error('Bad title interval')
        one[0].data.fill(0)
        return p
          .metadataBetween(0, 6)
          .map((e) => [
            e.start,
            e.duration,
            e.scheme,
            e.value,
            e.id,
            e.title ?? null,
            Array.from(e.data),
          ])
      })
      const expected = [0, 2].flatMap((t) => [
        [t + 0.25, 0.5, 'https://aomedia.org/emsg/ID3', 'live', 7, 'صوت', [...tag]],
        [t + 0.75, 0.5, 'urn:example:cue', 'live', 7, null, [1, 0, 2]],
      ])
      assert.deepEqual(events, expected.slice(0, count))
      for (const seconds of count === 4 ? [2.375, 0.375] : [0.375]) {
        await page.evaluate((t) => window.player.seek(t), seconds)
        await page.waitForFunction(
          (t) => {
            const p = window.player
            const v = document.querySelector('video')
            if (
              v.seeking ||
              !v.paused ||
              Math.abs(v.currentTime - t) > 0.05 ||
              p.playback.state !== 'paused'
            )
              return false
            const ctx = new OffscreenCanvas(100, 50).getContext('2d')
            ctx.drawImage(v, 0, 0, 100, 50)
            const rgb = ctx.getImageData(0, 0, 100, 50).data
            let code = 0
            for (let bit = 0; bit < 5; bit++) if (rgb[4 * (202 + 5 * bit)] > 128) code |= 1 << bit
            return code === 1 && p.metadataBetween(t - 0.2, t)[0]?.title === 'صوت'
          },
          seconds,
          { timeout: 4000 },
        )
      }
      await page.click('#play')
      await page.waitForFunction(() => window.player.playback.currentTime > 0.85, null, {
        timeout: 3000,
      })
      await page.evaluate(() => window.player.pause())
    }
    await page.evaluate(async (url) => {
      const p = window.player
      await p.open(new URL(url))
      if (p.metadataBetween(0, 6).length || p.playback.retries)
        throw Error('Unexpected stale event or retry')
    }, media.url + '/vod.mpd')
    console.log(
      'Passed ID3 title, emsg bytes, repeated timestamps, stamped seeks, DASH duplicates and replacement',
    )
  }
}
