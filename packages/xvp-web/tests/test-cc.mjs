import assert from 'node:assert/strict'
import { serveCaptions } from './cea-media.mjs'

export function captionSuite(media, dir) {
  serveCaptions(media.routes, dir, 1, true)
  return async (page) => {
    const cue = async (text) => {
      await page.waitForFunction(
        (line) => {
          const p = window.player.playback
          const drawn = [...document.querySelectorAll('[data-xvp-captions] span')]
            .filter((span) => span.getClientRects().length)
            .map((span) => span.innerText)
            .join('')
          return p.activeCues.map((c) => c.text).join('') === line && drawn === line
        },
        text,
        { timeout: 4000 },
      )
    }
    const seek = async (seconds) => {
      await page.evaluate((t) => window.player.seek(t), seconds)
      await page.waitForFunction(
        (t) => {
          const video = document.querySelector('video')
          return (
            video.paused &&
            !video.seeking &&
            Math.abs(video.currentTime - t) < 0.02 &&
            window.player.playback.state === 'paused'
          )
        },
        seconds,
        { timeout: 5000 },
      )
    }
    const select = (id) =>
      page.evaluate((service) => window.player.subtitles.selectService(service), id)
    for (const master of ['/cc.m3u8', '/cc-mp4.m3u8']) {
      const tracks = await page.evaluate(async (url) => {
        const p = window.player
        p.volume = 0
        await p.open(url, { protocol: 'hls' })
        if (p.subtitles.selected !== null) throw Error('A previous service survived replacement')
        return p.subtitles.list.map((t) => [t.instreamId, t.codec])
      }, media.url + master)
      assert.deepEqual(tracks, [
        ['CC1', 'cea608'],
        ['SERVICE1', 'cea708'],
        ['CC4', 'cea608'],
        ['SERVICE63', 'cea708'],
      ])
      await seek(0.8)
      await select('CC1')
      await cue('Hello')
      await seek(2.2)
      await cue('Hello')
      const requests = () => media.requests.filter((r) => /\.(ts|m4s|mp4)$/.test(r.path)).length
      const before = requests()
      await select('SERVICE1')
      await cue('Bonjour')
      await page.evaluate(() => {
        const p = window.player
        for (const invalid of [
          'CC3',
          'SERVICE0',
          'SERVICE01',
          'SERVICE64',
          'service1',
          undefined,
        ]) {
          let refused = false
          try {
            p.subtitles.selectService(invalid)
          } catch (e) {
            refused = e instanceof RangeError
          }
          if (!refused || p.subtitles.selected !== 1)
            throw Error('Invalid service changed selection')
        }
      })
      await cue('Bonjour')
      await select('CC4')
      await cue('World')
      await select('SERVICE63')
      await cue('Salut!')
      await select('CC1')
      await cue('Hello')
      assert.equal(requests(), before)
      await seek(3.8)
      await cue('Roll')
      await seek(4.5)
      await cue('')
      await seek(1)
      await cue('Hello')
      await select(null)
      await cue('')
      await select('SERVICE1')
      await page.click('#play')
      await page.waitForFunction(() => window.player.playback.currentTime > 1.3, null, {
        timeout: 4000,
      })
      await cue('Bonjour')
      await page.evaluate(() => window.player.pause())
      assert.deepEqual(
        await page.evaluate(() => {
          const p = window.player.playback
          return [p.retries, p.subtitleError]
        }),
        [0, ''],
      )
    }
    console.log(
      'Passed explicit HLS CC1, CC4, SERVICE1 and SERVICE63, paused switches, playback and discontinuity',
    )
  }
}
