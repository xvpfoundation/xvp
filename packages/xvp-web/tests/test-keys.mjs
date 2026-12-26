// Encrypt synthetic video with a test-only key. Exercise the browser's real
// Clear Key CDM and the installed SDK without contacting a license service.
import { execFileSync } from 'node:child_process'
import assert from 'node:assert/strict'

export function encryptedMedia(media) {
  const key = Buffer.from('202122232425262728292a2b2c2d2e2f', 'hex')
  const kid = Buffer.from('000102030405060708090a0b0c0d0e0f', 'hex')
  const bytes = execFileSync('ffmpeg', [
    '-v',
    'error',
    '-f',
    'lavfi',
    '-i',
    'testsrc2=size=160x90:rate=24',
    '-t',
    '4',
    '-an',
    '-c:v',
    'libx264',
    '-bf',
    '0',
    '-g',
    '24',
    '-movflags',
    '+empty_moov+default_base_moof+frag_keyframe',
    '-encryption_scheme',
    'cenc-aes-ctr',
    '-encryption_key',
    key.toString('hex'),
    '-encryption_kid',
    kid.toString('hex'),
    '-f',
    'mp4',
    'pipe:1',
  ])
  // Insert a version 1 common-system PSSH in the movie box. Fragment offsets
  // are relative to moof, so the added metadata does not change sample offsets.
  const pssh = Buffer.concat([
    Buffer.from('0000003470737368010000001077efecc0b24d02ace33c1e52e2fb4b00000001', 'hex'),
    kid,
    Buffer.alloc(4),
  ])
  const start = bytes.indexOf('moov') - 4
  const size = bytes.readUInt32BE(start)
  const end = start + size
  bytes.writeUInt32BE(size + pssh.length, start)
  const init = Buffer.concat([bytes.subarray(0, end), pssh])
  const codec = bytes.subarray(bytes.indexOf('avcC') + 5, bytes.indexOf('avcC') + 8).toString('hex')
  media.routes.set('/encrypted-init.mp4', (_, res) => res.end(init))
  media.routes.set('/encrypted.m4s', (_, res) => res.end(bytes.subarray(end)))
  media.routes.set('/encrypted.mpd', (_, res) =>
    res.end(
      `<MPD mediaPresentationDuration="PT4S"><Period><AdaptationSet mimeType="video/mp4" codecs="avc1.${codec}"><ContentProtection schemeIdUri="urn:mpeg:dash:mp4protection:2011" value="cenc"/><Representation id="1" bandwidth="200000"><SegmentTemplate duration="4" initialization="encrypted-init.mp4" media="encrypted.m4s"/></Representation></AdaptationSet></Period></MPD>`,
    ),
  )
  media.routes.set('/encrypted.m3u8', (_, res) =>
    res.end(`#EXTM3U
#EXT-X-TARGETDURATION:4
#EXT-X-KEY:METHOD=SAMPLE-AES-CTR,KEYFORMAT="org.w3.clearkey",URI="/never-fetch"
#EXT-X-MAP:URI="encrypted-init.mp4"
#EXTINF:4,
encrypted.m4s
#EXT-X-ENDLIST`),
  )
  return { kid: kid.toString('base64url'), k: key.toString('base64url'), kty: 'oct' }
}

export async function testKeys(page, media, jwk) {
  for (const name of ['encrypted.mpd', 'encrypted.m3u8']) {
    await page.evaluate(
      async ({ url, key }) => {
        window.challenges = 0
        await window.player.open(url, {
          drm: {
            keySystem: 'org.w3.clearkey',
            async license(challenge, signal, type) {
              window.challenges++
              window.keySignal = signal
              const request = JSON.parse(new TextDecoder().decode(challenge))
              if (request.kids[0] !== key.kid || type !== 'license-request')
                throw Error('Unexpected challenge')
              return new TextEncoder().encode(JSON.stringify({ keys: [key], type: 'temporary' }))
            },
          },
        })
      },
      { url: media.url + '/' + name, key: jwk },
    )
    await page.click('#play')
    await page.waitForFunction(
      () => window.player.playback.currentTime > 0.5 && window.player.playback.presented > 0,
      null,
      { timeout: 5000 },
    )
    assert.equal(await page.evaluate(() => window.challenges), 1)
    await page.evaluate((url) => window.player.open(url), media.url + '/movie.mp4')
    assert.ok(await page.evaluate(() => window.keySignal.aborted))
    console.log('Passed Clear Key', name)
  }
  assert.ok(!media.requests.some((req) => req.path === '/never-fetch'))
  await testPolicy(page, media, jwk)
}

// Exercise only the local test CDM. A usable response describes policy
// negotiation, never the physical protection of the attached display.
export async function testPolicy(page, media, jwk) {
  const before = media.requests.length
  const allowed = await page.evaluate(
    async ({ url, key }) => {
      const p = window.player
      const keySystem = 'org.w3.clearkey'
      const config = {
        initDataTypes: ['cenc', 'keyids'],
        videoCapabilities: [{ contentType: 'video/mp4; codecs="avc1.42E01E"' }],
        audioCapabilities: [{ contentType: 'audio/mp4; codecs="mp4a.40.2"' }],
        persistentState: 'not-allowed',
        sessionTypes: ['temporary'],
      }
      const access = await navigator.requestMediaKeySystemAccess(keySystem, [config])
      const keys = await access.createMediaKeys()
      let status
      try {
        status = await keys.getStatusForPolicy({ minHdcpVersion: '2.3' })
      } catch {
        status = 'unavailable'
      }
      let challenges = 0
      const options = {
        keySystem,
        async license() {
          challenges++
          return new TextEncoder().encode(JSON.stringify({ keys: [key], type: 'temporary' }))
        },
      }
      const refuse = async (extra, reason) => {
        let message
        try {
          await p.open(url, { protocol: 'dash', drm: { ...options, ...extra } })
        } catch (error) {
          message = error.message
        }
        if (message !== reason || challenges || p.playback.retries)
          throw Error('Protected open did not fail closed: ' + message)
      }
      await refuse({ minHdcpVersion: '99.0' }, 'Invalid HDCP version.')
      await refuse({ licenseTimeoutMs: 0 }, 'Invalid license timeout.')
      if (status !== 'usable') {
        await refuse(
          { minHdcpVersion: '2.3' },
          'The screen does not have the required output protection.',
        )
        return false
      }
      await p.open(url, { protocol: 'dash', drm: { ...options, minHdcpVersion: '2.3' } })
      return true
    },
    { url: media.url + '/encrypted.mpd', key: jwk },
  )
  if (allowed) {
    await page.click('#play')
    await page.waitForFunction(
      () => window.player.playback.currentTime > 0.5 && window.player.playback.presented > 0,
      null,
      { timeout: 5000 },
    )
  } else {
    assert.ok(!media.requests.slice(before).some((r) => r.path.startsWith('/encrypted')))
  }
  console.log(
    allowed
      ? 'Passed Clear Key policy negotiation and picture'
      : 'Passed protected output refusal before fetch',
  )
  await page.evaluate(async (url) => {
    const p = window.player
    window.exchangeCount = 0
    window.exchangeError = undefined
    void p
      .open(url, {
        protocol: 'dash',
        drm: {
          keySystem: 'org.w3.clearkey',
          licenseTimeoutMs: 200,
          license(_, signal) {
            window.exchangeCount++
            window.exchangeSignal = signal
            return new Promise((resolve) => {
              window.lateLicense = resolve
            })
          },
        },
      })
      .catch((e) => {
        window.exchangeError = e.message
      })
  }, media.url + '/encrypted.mpd')
  await page.waitForFunction(
    () => window.exchangeSignal?.aborted && window.player.playback.state === 'error',
    null,
    { timeout: 4000 },
  )
  await page.evaluate(async (url) => {
    const p = window.player
    const message = window.exchangeError ?? p.playback.message
    if (
      window.exchangeCount !== 1 ||
      p.playback.retries ||
      message !== 'The license request took too long.'
    )
      throw Error('Incorrect license timeout ' + message)
    await p.open(url, { protocol: 'file' })
    window.lateLicense(new Uint8Array([0]))
  }, media.url + '/movie.mp4')
  await page.click('#play')
  await page.waitForFunction(
    () => window.player.playback.currentTime > 0.5 && window.player.playback.presented > 0,
    null,
    { timeout: 5000 },
  )
  console.log('Passed held license deadline, stale response and clear replacement')
}

// Always use a new disposable browser context and synthetic Clear Key.
// Keep the session reference in the page. A failed support probe must
// never count as a successful stored playback observation.
export async function testStored(page, media, jwk) {
  const before = media.requests.length
  const supported = await page.evaluate(
    async ({ url, key }) => {
      const configurations = [
        {
          initDataTypes: ['keyids'],
          videoCapabilities: [{ contentType: 'video/mp4; codecs="avc1.42E01E"' }],
          persistentState: 'required',
          sessionTypes: ['persistent-license'],
        },
      ]
      const keySystem = 'org.w3.clearkey'
      const encode = (v) => new TextEncoder().encode(JSON.stringify(v))
      let id
      let requests = 0
      let releases = 0
      const drm = {
        keySystem,
        configurations,
        async license(message, _, type) {
          const { kids } = JSON.parse(new TextDecoder().decode(message))
          if (kids.length !== 1 || kids[0] !== key.kid || !id) throw Error('Unexpected challenge')
          if (type === 'license-request') {
            requests++
            return encode({ keys: [key], type: 'persistent-license' })
          }
          if (type !== 'license-release') throw Error('Unexpected license type')
          releases++
          return encode({ kids })
        },
      }
      const p = window.player
      const load = () =>
        p.open(url, { protocol: 'dash', drm: { ...drm, storedSessionIds: [id || 'missing'] } })
      try {
        if (!navigator.requestMediaKeySystemAccess) return false
        await navigator.requestMediaKeySystemAccess(keySystem, configurations)
      } catch (e) {
        if (e.name !== 'NotSupportedError') throw e
        await load().then(
          () => {
            throw Error('Missing license accepted')
          },
          (error) => {
            if (
              !/no key system for this title|license is not available/.test(error.message) ||
              requests ||
              releases ||
              p.playback.retries
            )
              throw error
          },
        )
        return false
      }
      await window.manageOfflineLicense(
        {
          ...drm,
          initData: {
            type: 'keyids',
            data: encode({ kids: [key.kid], type: 'persistent-license' }),
          },
        },
        {
          action: 'acquire',
          async saveId(value) {
            id = value
          },
        },
      )
      if (!id || requests !== 1) throw Error('License not journaled')
      await load()
      window.finishStored = async () => {
        await p.shutdown()
        if (requests !== 1 || releases) throw Error('Unexpected license exchange on load')
        await window.manageOfflineLicense(drm, { action: 'release', sessionId: id })
        if (releases !== 1) throw Error('No release acknowledgement')
        const next = await window.createPlayer(document.querySelector('#stage'))
        try {
          await next.open(url, { protocol: 'dash', drm: { ...drm, storedSessionIds: [id] } }).then(
            () => {
              throw Error('Released license accepted')
            },
            (error) => {
              if (
                error.message !== 'A stored license is not available.' ||
                requests !== 1 ||
                releases !== 1 ||
                next.playback.retries
              )
                throw error
            },
          )
        } finally {
          await next.shutdown()
        }
      }
      return true
    },
    { url: media.url + '/encrypted.mpd', key: jwk },
  )
  if (!supported) {
    assert.ok(!media.requests.slice(before).some((r) => r.path.startsWith('/encrypted')))
    return console.log('Skipped stored playback, persistent Clear Key unavailable')
  }
  await page.click('#play')
  await page.waitForFunction(
    () => window.player.playback.currentTime > 0.5 && window.player.playback.presented > 0,
    null,
    { timeout: 5000 },
  )
  const loaded = media.requests.length
  await page.evaluate(() => window.finishStored())
  assert.ok(!media.requests.slice(loaded).some((r) => r.path.startsWith('/encrypted')))
  console.log('Passed persistent Clear Key acquisition, reload, motion, release and refusal')
}
