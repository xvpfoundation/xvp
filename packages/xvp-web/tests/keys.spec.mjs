import { ask, expect, test } from './browser.mjs'
import { encryptedMedia } from './test-keys.mjs'
import { origin } from './origin.mjs'

let host
let key
test.beforeEach(async ({ page, browserName }) => {
  // The Clear Key module of the others does not take what their Media Source finds in the media.
  test.skip(browserName !== 'chromium', 'Needs the Clear Key module of Chrome.')
  host = await origin()
  key = encryptedMedia(host)
  await page.goto('/')
  await expect(page.locator('#state')).toHaveText('paused')
})
test.afterEach(() => {
  host?.close()
  host = undefined
})

/** Answer the requests for licenses, and keep them. */
async function service(
  page,
  answer = { body: JSON.stringify({ keys: [key], type: 'temporary' }) },
) {
  const requests = []
  await page.route('/license', (route) => {
    const request = route.request()
    requests.push([request.headers(), request.postData()])
    return route.fulfill(answer)
  })
  return requests
}

const open = (page, path, drm) =>
  ask(
    page,
    async ({ player }, [url, settings]) => {
      player.muted = true
      try {
        await player.open(url, { drm: settings })
        await player.play()
        return player.playback.state
      } catch ({ code, message, status }) {
        return { code, message, status }
      }
    },
    [host.url + path, drm],
  )

for (const path of ['/encrypted.mpd', '/encrypted.m3u8'])
  test('the first key system of the browser plays ' + path, async ({ page }) => {
    const requests = await service(page)
    const systems = {
      'com.example.unknown': { license: '/never' },
      'org.w3.clearkey': { license: { url: '/license', headers: { authorization: 'me' } } },
    }
    expect(await open(page, path, { systems })).toBe('playing')
    await expect
      .poll(() => ask(page, ({ player }) => player.playback.currentTime))
      .toBeGreaterThan(0.5)
    expect(requests).toHaveLength(1)
    const [headers, challenge] = requests[0]
    expect(headers.authorization).toBe('me')
    expect(JSON.parse(challenge).kids).toEqual([key.kid])
  })

test('the manifest and the media load while the browser prepares the keys', async ({ page }) => {
  await service(page)
  await page.evaluate(() => {
    const request = navigator.requestMediaKeySystemAccess
    navigator.requestMediaKeySystemAccess = async function (...wish) {
      await new Promise((done) => (window.grant = done))
      return request.apply(this, wish)
    }
  })
  const systems = { 'org.w3.clearkey': { license: '/license' } }
  const opened = open(page, '/encrypted.mpd', { systems })
  const loaded = () => host.requests.filter(({ path }) => path.startsWith('/encrypted'))
  await expect.poll(() => loaded().map(({ path }) => path)).toContain('/encrypted-init.mp4')
  await page.evaluate(() => window.grant())
  expect(await opened).toBe('playing')
})

/** A master playlist that names a key. */
function master(kid, list) {
  const box = Buffer.from(
    '0000003470737368010000001077efecc0b24d02ace33c1e52e2fb4b00000001' +
      Buffer.from(kid, 'base64url').toString('hex') +
      '00000000',
    'hex',
  )
  const text = `#EXTM3U
#EXT-X-SESSION-KEY:METHOD=SAMPLE-AES-CTR,KEYFORMAT="org.w3.clearkey",URI="data:text/plain;base64,${box.toString('base64')}"
#EXT-X-STREAM-INF:BANDWIDTH=200000,CODECS="avc1.42E01E"
${list}`
  host.routes.set('/master.m3u8', (_, res) => res.end(text))
}

test('a key in the master playlist brings the license before the media asks', async ({ page }) => {
  const requests = await service(page)
  master(key.kid, 'held.m3u8')
  let answer
  host.routes.set('/held.m3u8', (...request) => (answer = () => list(...request)))
  const list = host.routes.get('/encrypted.m3u8')
  const systems = { 'org.w3.clearkey': { license: '/license' } }
  const opened = open(page, '/master.m3u8', { systems })
  await expect.poll(() => requests.length).toBe(1)
  await expect.poll(() => answer).toBeTruthy()
  expect(host.requests.some(({ path }) => path === '/encrypted-init.mp4')).toBe(false)
  answer()
  expect(await opened).toBe('playing')
  // The media names the same key, which is here.
  expect(requests).toHaveLength(1)
  expect(JSON.parse(requests[0][1]).kids).toEqual([key.kid])
})

test('a refused license for a key that only the master names does no harm', async ({ page }) => {
  const old = Buffer.alloc(16, 7).toString('base64url')
  const asked = []
  await page.route('/license', (route) => {
    const [kid] = JSON.parse(route.request().postData()).kids
    asked.push(kid)
    const body = JSON.stringify({ keys: [key], type: 'temporary' })
    return route.fulfill(kid === old ? { status: 403 } : { body })
  })
  master(old, 'held.m3u8')
  // The media waits until the refusal is there.
  let answer
  host.routes.set('/held.m3u8', (...request) => (answer = () => list(...request)))
  const list = host.routes.get('/encrypted.m3u8')
  const refused = page.waitForResponse('/license')
  const systems = { 'org.w3.clearkey': { license: '/license' } }
  const opened = open(page, '/master.m3u8', { systems })
  expect((await refused).status()).toBe(403)
  await expect.poll(() => answer).toBeTruthy()
  answer()
  expect(await opened).toBe('playing')
  expect(asked).toEqual([old, key.kid])
})

test('the challenge of PlayReady comes out of its document', async ({ page }) => {
  const requests = await service(page)
  // Only Windows has PlayReady. This wraps the challenge of Clear Key as it does.
  await page.evaluate(() => {
    const { prototype } = MediaKeyMessageEvent
    const { get } = Object.getOwnPropertyDescriptor(prototype, 'message')
    Object.defineProperty(prototype, 'message', {
      get() {
        const plain = new TextDecoder().decode(get.call(this)).replace('{', '{"title":"Amélie",')
        const challenge = btoa(String.fromCharCode(...new TextEncoder().encode(plain)))
        const text =
          '<PlayReadyKeyMessage type="LicenseAcquisition"><LicenseAcquisition Version="1">' +
          `<Challenge encoding="base64encoded">${challenge}</Challenge><HttpHeaders><HttpHeader>` +
          '<name>Content-Type</name><value>text/xml; charset=utf-8</value></HttpHeader>' +
          '<HttpHeader><name>SOAPAction</name><value>"Acquire"</value></HttpHeader>' +
          '</HttpHeaders></LicenseAcquisition></PlayReadyKeyMessage>'
        return Uint16Array.from(text, (letter) => letter.charCodeAt(0)).buffer
      },
    })
  })
  const systems = { 'org.w3.clearkey': { license: '/license' } }
  expect(await open(page, '/encrypted.mpd', { systems })).toBe('playing')
  const [headers, challenge] = requests[0]
  expect(headers['content-type']).toBe('text/xml; charset=utf-8')
  expect(headers.soapaction).toBe('"Acquire"')
  expect(JSON.parse(challenge)).toMatchObject({ title: 'Amélie', kids: [key.kid] })
})

test('a refused license says so with the status of the server', async ({ page }) => {
  const requests = await service(page, { status: 402, body: 'private' })
  const refused = { code: 'drm', message: 'The license request failed.', status: 402 }
  const systems = { 'org.w3.clearkey': { license: '/license' } }
  expect(await open(page, '/encrypted.mpd', { systems })).toEqual(refused)
  expect(requests).toHaveLength(1)
  const missing = await open(page, '/encrypted.mpd', {
    systems: { 'com.example.unknown': { license: '/license' } },
  })
  expect(missing).toMatchObject({
    code: 'drm',
    message: 'This browser has no key system for this title.',
  })
})

test('the ad breaks of an encrypted stream play', async ({ page }) => {
  await service(page)
  const list = host.routes.get('/encrypted.m3u8')
  const added = [
    '#EXT-X-PROGRAM-DATE-TIME:2026-01-01T00:00:00Z',
    '#EXT-X-DATERANGE:ID="ad",CLASS="com.apple.hls.interstitial",' +
      `START-DATE="2026-01-01T00:00:01Z",X-RESUME-OFFSET=0,X-ASSET-URI="${host.url}/ad.mp4"`,
    '#EXTINF',
  ]
  host.routes.set('/breaks.m3u8', (request, res) =>
    list(request, { end: (text) => res.end(text.replace('#EXTINF', added.join('\n'))) }),
  )
  await page.locator('xvp-player').evaluate(({ player }) => {
    window.seen = []
    window.breaks = player.playInterstitials((current) => {
      if (!current?.playing) return
      if (!window.seen.includes(current.id)) window.seen.push(current.id)
      window.breaks.skip()
    })
  })
  const systems = { 'org.w3.clearkey': { license: '/license' } }
  expect(await open(page, '/breaks.m3u8', { systems })).toBe('playing')
  await expect.poll(() => ask(page, ({ player }) => player.playback.currentTime)).toBeGreaterThan(2)
  expect(await page.evaluate(() => window.seen)).toEqual(['ad'])
})
