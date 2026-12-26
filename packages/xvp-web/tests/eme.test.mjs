import { after, test } from 'node:test'
import assert from 'node:assert/strict'
import { createServer } from 'vite'

const server = await createServer({
  configFile: false,
  server: { middlewareMode: true, watch: null, hmr: false, ws: false },
  optimizeDeps: { noDiscovery: true },
})
after(() => server.close())
const { attachKeys } = await server.ssrLoadModule('/packages/xvp-web/src/eme.ts')
const settle = () => new Promise((resolve) => setImmediate(resolve))

// Contract tests for events the temporary Clear Key fixture cannot
// generate on demand. No provider, certificate, or key bytes.
async function setup(t, license, options = {}) {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  globalThis.window = { setTimeout }
  const controller = new AbortController()
  const { signal } = controller
  const updates = []
  const session = Object.assign(new EventTarget(), {
    keyStatuses: new Map(),
    async close() {},
    async generateRequest() {},
    async update(value) {
      updates.push(value[0])
    },
  })
  const keys = {
    async getStatusForPolicy(policy) {
      assert.deepEqual(policy, { minHdcpVersion: '2.2' })
      return 'usable'
    },
    async setServerCertificate() {
      return false
    },
    createSession: () => session,
  }
  const video = Object.assign(new EventTarget(), { async setMediaKeys() {} })
  const access = async () => ({ createMediaKeys: async () => keys })
  Object.defineProperty(navigator, 'requestMediaKeySystemAccess', {
    configurable: true,
    value: access,
  })
  t.after(() => {
    controller.abort()
    delete navigator.requestMediaKeySystemAccess
    delete globalThis.window
  })
  let failures = 0
  const trial = {}
  await attachKeys(
    video,
    {
      keySystem: 'test',
      initData: { type: 'test', data: Uint8Array.of(1) },
      license,
      minHdcpVersion: '2.2',
      licenseTimeoutMs: 500,
      ...options,
    },
    signal,
    (reason) => {
      failures++
      trial.reason = reason
      controller.abort()
    },
  )
  return Object.assign(trial, {
    message(type) {
      session.dispatchEvent(
        Object.assign(new Event('message'), {
          messageType: type,
          message: Uint8Array.of(1).buffer,
        }),
      )
    },
    status(value) {
      session.keyStatuses.set(1, value)
      session.dispatchEvent(new Event('keystatuseschange'))
    },
    signal,
    session,
    updates,
    failures: () => failures,
  })
}
test('renewal waits for the initial update and receives a fresh deadline', async (t) => {
  const calls = []
  let answer
  const trial = await setup(t, (_, signal, type) => {
    assert.equal(signal, trial.signal)
    calls.push(type)
    return new Promise((resolve) => {
      answer = resolve
    })
  })
  trial.message('license-request')
  trial.message('license-renewal')
  await settle()
  t.mock.timers.tick(490)
  assert.deepEqual(calls, ['license-request'])
  answer(Uint8Array.of(1))
  await settle()
  t.mock.timers.tick(490)
  assert.deepEqual(trial.updates, [1])
  assert.deepEqual(calls, ['license-request', 'license-renewal'])
  answer(Uint8Array.of(2))
  await settle()
  t.mock.timers.tick(501)
  assert.deepEqual(trial.updates, [1, 2])
  assert.equal(trial.failures(), 0)
  trial.status('usable')
  assert.equal(trial.signal.aborted, false)
  trial.status('output-downscaled')
  assert.equal(trial.failures(), 1)
  assert.equal(trial.reason.message, 'The screen does not have the required output protection.')
})
test('overdue renewal retires the connection before a late provider response', async (t) => {
  let answer
  const trial = await setup(
    t,
    () =>
      new Promise((resolve) => {
        answer = resolve
      }),
  )
  trial.message('license-renewal')
  await settle()
  t.mock.timers.tick(500)
  assert.equal(trial.signal.aborted, true)
  answer(Uint8Array.of(2))
  await settle()
  assert.deepEqual(trial.updates, [])
  assert.equal(trial.failures(), 1)
  assert.equal(trial.reason.message, 'The license request took too long.')
})
test('a burst of challenges is bounded even when the provider stalls', async (t) => {
  const trial = await setup(t, () => new Promise(() => {}))
  for (let i = 0; i < 32; i++) trial.message('license-renewal')
  assert.equal(trial.failures(), 0)
  trial.message('license-renewal')
  await settle()
  assert.equal(trial.failures(), 1)
  assert.deepEqual(trial.updates, [])
})

test('every reason of a failure is kept, and the words of others stay out of the message', async (t) => {
  await t.test('the application refuses', async (part) => {
    const unpaid = Object.assign(new Error('private'), { status: 402 })
    const trial = await setup(part, async () => {
      throw unpaid
    })
    trial.message('license-request')
    await settle()
    const { code, message, status, cause } = trial.reason
    assert.deepEqual([code, message], ['drm', 'The license request failed.'])
    assert.equal(status, 402)
    assert.equal(cause, unpaid)
  })
  await t.test('the key system refuses the license', async (part) => {
    const trial = await setup(part, async () => Uint8Array.of(1))
    trial.session.update = async () => {
      throw new TypeError('private')
    }
    trial.message('license-request')
    await settle()
    assert.equal(trial.reason.message, 'The key system refused the license.')
    assert.equal(trial.reason.cause.message, 'private')
  })
  await t.test('the key system breaks', async (part) => {
    const trial = await setup(part, async () => {})
    trial.status('internal-error')
    assert.equal(trial.reason.message, 'The key system failed.')
  })
  await t.test('the certificate is wrong', (part) =>
    assert.rejects(
      setup(part, async () => {}, { serverCertificate: Uint8Array.of(1) }),
      { code: 'drm', message: 'The key system refused the server certificate.' },
    ),
  )
})

test('the first key system that the browser has gets its own license service', async (t) => {
  const asked = []
  const requests = []
  const updates = []
  const certificates = []
  let session
  const keys = {
    async setServerCertificate(data) {
      certificates.push([...new Uint8Array(data)])
      return true
    },
    createSession: () =>
      (session = Object.assign(new EventTarget(), {
        keyStatuses: new Map(),
        async close() {},
        async generateRequest() {},
        async update(data) {
          updates.push([...data])
        },
      })),
  }
  const access = async (name, [{ initDataTypes }]) => {
    asked.push([name, initDataTypes])
    if (name !== 'com.apple.fps') throw new DOMException('None.', 'NotSupportedError')
    return { createMediaKeys: async () => keys }
  }
  Object.defineProperty(navigator, 'requestMediaKeySystemAccess', {
    configurable: true,
    value: access,
  })
  globalThis.window = { setTimeout }
  t.mock.method(
    globalThis,
    'fetch',
    async (url, { method = 'GET', headers, body, credentials }) => {
      const type = headers && Object.fromEntries(headers)
      requests.push([method, String(url), type, body && [...new Uint8Array(body)], credentials])
      return url === '/broken'
        ? new Response('', { status: 500 })
        : new Response(Uint8Array.of(7, 8))
    },
  )
  const controller = new AbortController()
  t.after(() => {
    controller.abort()
    delete navigator.requestMediaKeySystemAccess
    delete globalThis.window
  })
  const video = Object.assign(new EventTarget(), { async setMediaKeys() {} })
  const initData = { type: 'sinf', data: Uint8Array.of(1) }
  const systems = {
    'com.widevine.alpha': { license: '/widevine' },
    'com.apple.fps': {
      license: { url: '/fairplay', headers: { authorization: 'me' } },
      serverCertificate: '/fps.cer',
    },
  }
  const attach = (drm, failed = assert.fail) =>
    attachKeys(video, { initData, ...drm }, controller.signal, failed)
  const challenge = () =>
    session.dispatchEvent(
      Object.assign(new Event('message'), {
        messageType: 'license-request',
        message: Uint8Array.of(4, 5).buffer,
      }),
    )
  await attach({ systems })
  challenge()
  await settle()
  assert.deepEqual(asked.splice(0), [
    ['com.widevine.alpha', ['cenc', 'keyids']],
    ['com.apple.fps', ['sinf', 'skd']],
  ])
  assert.deepEqual(certificates, [[7, 8]])
  const headers = { authorization: 'me', 'content-type': 'application/octet-stream' }
  assert.deepEqual(requests, [
    ['GET', '/fps.cer', undefined, undefined, 'omit'],
    ['POST', '/fairplay', headers, [4, 5], 'omit'],
  ])
  assert.deepEqual(updates.splice(0), [[7, 8]])

  await attach({
    keySystem: 'com.apple.fps',
    license: async () => new DataView(Uint8Array.of(1, 2, 3, 4).buffer, 1, 2),
  })
  challenge()
  await settle()
  assert.deepEqual(updates, [[2, 3]])

  const reasons = []
  await attach({ keySystem: 'com.apple.fps', license: '/broken' }, (reason) => reasons.push(reason))
  challenge()
  await settle()
  assert.deepEqual([reasons[0].message, reasons[0].status], ['The license request failed.', 500])

  await assert.rejects(attach({ systems: { 'com.widevine.alpha': { license: '/widevine' } } }), {
    code: 'drm',
    message: 'This browser has no key system for this title.',
  })
  await assert.rejects(
    attach({
      keySystem: 'com.apple.fps',
      license: '/fairplay',
      serverCertificate: '/broken',
    }),
    { message: 'The server certificate is not available.', status: 500 },
  )
})

const { changeLicense } = await server.ssrLoadModule('/packages/xvp-web/src/eme.ts')

function offline(t) {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  globalThis.window = { setTimeout }
  const log = []
  const controller = new AbortController()
  const session = Object.assign(new EventTarget(), {
    sessionId: 'opaque',
    keyStatuses: new Map(),
    async close() {
      log.push('close')
    },
    async update() {
      log.push('update')
    },
    async load(id) {
      log.push('load')
      return id === this.sessionId
    },
    async generateRequest() {
      log.push('generate')
      this.send('license-request')
    },
    async remove() {
      log.push('remove')
      this.send('license-release')
    },
    send(messageType) {
      this.dispatchEvent(
        Object.assign(new Event('message'), {
          messageType,
          message: Uint8Array.of(1).buffer,
        }),
      )
    },
  })
  const access = async (_, configs) => {
    assert.equal(configs[0].persistentState, 'required')
    assert.deepEqual(configs[0].sessionTypes, ['persistent-license'])
    return {
      async createMediaKeys() {
        return {
          createSession(type) {
            assert.equal(type, 'persistent-license')
            return Object.assign(new EventTarget(), Object.fromEntries(Object.entries(session)))
          },
        }
      },
    }
  }
  Object.defineProperty(navigator, 'requestMediaKeySystemAccess', {
    configurable: true,
    value: access,
  })
  t.after(() => {
    controller.abort()
    delete navigator.requestMediaKeySystemAccess
    delete globalThis.window
  })
  const drm = {
    keySystem: 'test',
    initData: { type: 'test', data: Uint8Array.of(1) },
    async license(_, signal, type) {
      signal.throwIfAborted()
      log.push(type)
      return Uint8Array.of(2)
    },
  }
  const acquire = {
    action: 'acquire',
    async saveId(id, signal) {
      assert.equal(id, 'opaque')
      assert.ok(!signal.aborted)
      log.push('save')
    },
  }
  const release = { action: 'release', sessionId: 'opaque' }
  const video = Object.assign(new EventTarget(), { async setMediaKeys() {} })
  return { log, session, controller, drm, acquire, release, video }
}

test('provision only after recording the session, release with acknowledgement, tolerate absence', async (t) => {
  const { log, drm, acquire, release } = offline(t)
  await changeLicense(drm, acquire)
  assert.deepEqual(log.splice(0), ['generate', 'save', 'license-request', 'update', 'close'])
  await changeLicense(drm, release)
  assert.deepEqual(log.splice(0), ['load', 'remove', 'license-release', 'update', 'close'])
  await changeLicense(drm, { ...release, sessionId: 'gone' })
  assert.deepEqual(log, ['load', 'close'])
})

test('interrupted release processes the pending acknowledgement without another removal', async (t) => {
  const { session, log, drm, release } = offline(t)
  session.keyStatuses.set(1, 'released')
  session.load = async function () {
    log.push('load')
    this.send('license-release')
    return true
  }
  await changeLicense(drm, release)
  assert.deepEqual(log, ['load', 'license-release', 'update', 'close'])
})

test('a failed ID write cannot install a license or disclose a host error', async (t) => {
  const { log, drm, acquire } = offline(t)
  acquire.saveId = async () => {
    throw Error('private')
  }
  await assert.rejects(changeLicense(drm, acquire), {
    message: 'Offline license operation failed.',
  })
  assert.deepEqual(log, ['generate', 'close'])
})

test('cancellation and timeout close the persistent session and suppress late updates', async (t) => {
  const { log, drm, acquire, controller } = offline(t)
  let answer
  drm.license = () =>
    new Promise((resolve) => {
      answer = resolve
    })
  for (const cancel of [true, false]) {
    const pending = changeLicense(drm, acquire, cancel ? controller.signal : undefined)
    await settle()
    if (cancel) controller.abort()
    else t.mock.timers.tick(15000)
    await assert.rejects(pending, { name: cancel ? 'AbortError' : 'TimeoutError' })
    answer(Uint8Array.of(3))
    await settle()
    assert.deepEqual(log.splice(0), ['generate', 'save', 'close'])
  }
})

/** A player whose playlist and whose media can name a license. */
async function early(t, license = '/license') {
  globalThis.window = { setTimeout }
  const scope = new AbortController()
  t.after(() => {
    scope.abort()
    delete navigator.requestMediaKeySystemAccess
    delete globalThis.window
  })
  const trial = { asked: [], reasons: [], closed: 0, take: async () => {} }
  const keys = {
    createSession: () =>
      Object.assign(new EventTarget(), {
        keyStatuses: new Map(),
        async close() {
          trial.closed++
        },
        async update() {},
        async generateRequest(type, data) {
          trial.asked.push([type, data.length])
          await trial.take()
          const message = Uint8Array.of(1).buffer
          const event = Object.assign(new Event('message'), {
            messageType: 'license-request',
            message,
          })
          if (typeof license === 'function') setImmediate(() => this.dispatchEvent(event))
        },
      }),
  }
  Object.defineProperty(navigator, 'requestMediaKeySystemAccess', {
    configurable: true,
    value: async () => ({ createMediaKeys: async () => keys }),
  })
  const video = Object.assign(new EventTarget(), { async setMediaKeys() {} })
  const drm = { keySystem: 'com.widevine.alpha', license }
  const playlist = await attachKeys(video, drm, scope.signal, (reason) =>
    trial.reasons.push(reason),
  )
  return Object.assign(trial, {
    async playlist(data) {
      playlist(data)
      await pause()
    },
    async media(...boxes) {
      const initData = Uint8Array.from(Buffer.concat(boxes)).buffer
      video.dispatchEvent(Object.assign(new Event('encrypted'), { initDataType: 'cenc', initData }))
      await pause()
    },
  })
}
// The digest takes more than one turn.
const pause = () => new Promise((resolve) => setTimeout(resolve, 20))

function box(system, name) {
  const bytes = Buffer.alloc(32 + name.length)
  bytes.writeUInt32BE(bytes.length)
  bytes.write('pssh', 4)
  bytes.write(system, 12, 'hex')
  bytes.writeUInt32BE(name.length, 28)
  bytes.write(name, 32)
  return Uint8Array.from(bytes)
}
const widevine = 'edef8ba979d64acea3c827dcd51d21ed'
const own = box(widevine, 'one')
const other = box('9a04f07998404286ab92e65be0885f95', 'other')

test('a playlist and its media ask for one license, whichever comes first', async (t) => {
  const first = await early(t)
  // The box of another system is of no use here.
  await first.playlist(other)
  await first.playlist(own)
  assert.deepEqual(first.asked, [['cenc', own.length]])
  await first.media(other, own)
  assert.equal(first.asked.length, 1)
  await first.media(other, box(widevine, 'two'))
  assert.equal(first.asked.length, 2)

  const second = await early(t)
  await second.media(own, other)
  await second.playlist(own)
  assert.equal(second.asked.length, 1)
  assert.deepEqual([...first.reasons, ...second.reasons], [])
})

test('what the key system does not take from the playlist, the media asks for again', async (t) => {
  const refuse = async () => {
    throw new TypeError('Not this one.')
  }
  const trial = await early(t)
  trial.take = refuse
  await trial.playlist(own)
  trial.take = async () => {}
  await trial.media(own)
  assert.equal(trial.asked.length, 2)

  // The media can ask before the answer is there, once for the picture and once for the sound.
  const busy = await early(t)
  let answer
  busy.take = () => new Promise((_, reject) => (answer = reject))
  await busy.playlist(own)
  await busy.media(own)
  await busy.media(own)
  assert.equal(busy.asked.length, 1)
  busy.take = async () => {}
  answer(new TypeError('Not this one.'))
  await pause()
  assert.equal(busy.asked.length, 2)
  assert.deepEqual([...trial.reasons, ...busy.reasons], [])

  const broken = await early(t)
  broken.take = refuse
  await broken.playlist(own)
  await broken.media(own)
  assert.deepEqual(
    broken.reasons.map(({ message }) => message),
    ['The key system failed.'],
  )
})

test('a refused license that only the playlist names is no failure', async (t) => {
  const refused = Object.assign(new Error('Not for you.'), { status: 403 })
  const trial = await early(t, async () => {
    throw refused
  })
  await trial.playlist(own)
  assert.deepEqual([trial.asked.length, trial.closed, trial.reasons.length], [1, 1, 0])
  await trial.media(own)
  assert.equal(trial.asked.length, 2)
  assert.deepEqual(
    trial.reasons.map(({ status }) => status),
    [403],
  )

  // The media can ask while the answer is on its way.
  let answer
  const slow = await early(t, () => new Promise((_, reject) => (answer = reject)))
  await slow.playlist(own)
  await slow.media(own)
  answer(refused)
  await pause()
  assert.deepEqual([slow.asked.length, slow.reasons.length], [1, 1])
})

test('stored playback loads only requested sessions, including after encrypted events', async (t) => {
  const { controller, drm, log, video } = offline(t)
  const open = (ids) =>
    attachKeys(
      video,
      { ...drm, initData: undefined, storedSessionIds: ids },
      controller.signal,
      () => assert.fail(),
    )
  for (const ids of [
    [],
    [''],
    ['a', 'a'],
    ['a'.repeat(513)],
    Array.from({ length: 33 }, (_, i) => String(i)),
  ])
    await assert.rejects(open(ids), /Invalid stored/)
  assert.deepEqual(log, [])
  await open(['opaque'])
  video.dispatchEvent(new Event('encrypted'))
  await settle()
  controller.abort()
  assert.deepEqual(log, ['load', 'close'])
})

test('a missing offline license cannot initiate another acquisition', async (t) => {
  const { controller, drm, log, video } = offline(t)
  await assert.rejects(
    attachKeys(
      video,
      { ...drm, initData: undefined, storedSessionIds: ['gone'] },
      controller.signal,
      () => assert.fail(),
    ),
    { code: 'drm', message: 'A stored license is not available.' },
  )
  controller.abort()
  // A session that found no license was never opened, and closing it fails.
  assert.deepEqual(log, ['load'])
})

test('offline operations limit concurrent pending writes and retain their original action', async (t) => {
  const { acquire, drm, controller, log } = offline(t)
  acquire.saveId = () => new Promise(() => {})
  const pending = Array.from({ length: 4 }, () => changeLicense(drm, acquire, controller.signal))
  const outcome = Promise.allSettled(pending)
  await assert.rejects(changeLicense(drm, acquire), /Too many offline/)
  acquire.action = 'release'
  await settle()
  controller.abort()
  const results = await outcome
  assert.ok(results.every((r) => r.status === 'rejected' && r.reason.name === 'AbortError'))
  assert.equal(log.filter((v) => v === 'generate').length, 4)
  assert.ok(!log.includes('remove'))
})
