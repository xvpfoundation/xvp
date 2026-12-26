import { XvpError } from './errors'
import type { DrmOptions, DrmSystem, OfflineLicenseRequest } from './sdk'
import { awaitRelease } from './shutdown'
import { abortable } from './signals'

/** Say what failed in words of our own. What the browser, the server or the application said
 * can be private, and is only in the cause. */
function refusal(message: string, cause?: unknown) {
  if (cause instanceof XvpError) return cause
  const { status } = (cause ?? {}) as { status?: unknown }
  return new XvpError('drm', message, {
    cause,
    status: typeof status === 'number' ? status : undefined,
  })
}

const outputDenied = () => refusal('The screen does not have the required output protection.')

function bytes(data: ArrayBuffer | ArrayBufferView) {
  return ArrayBuffer.isView(data)
    ? new Uint8Array(data.buffer, data.byteOffset, data.byteLength).slice()
    : new Uint8Array(data)
}

/** How a `pssh` box names the key systems. */
const NUMBERS = {
  'com.widevine.alpha': 'edef8ba979d64acea3c827dcd51d21ed',
  'com.microsoft.playready': '9a04f07998404286ab92e65be0885f95',
  'org.w3.clearkey': '1077efecc0b24d02ace33c1e52e2fb4b',
}

/** What of the data is for this key system. Media has a box for each, and a playlist only one.
 * Without a box for it, that is nothing. */
export function ownBoxes(data: Uint8Array, system: string) {
  const [, number] = Object.entries(NUMBERS).find(([name]) => system.startsWith(name)) ?? []
  const view = new DataView(data.buffer, data.byteOffset, data.byteLength)
  const own: number[] = []
  for (let at = 0; at + 32 <= data.length;) {
    const size = view.getUint32(at)
    if (size < 32 || at + size > data.length) break
    const box = data.subarray(at, at + size)
    const name = Array.from(box.subarray(12, 28), (byte) => byte.toString(16).padStart(2, '0'))
    if (name.join('') === number) own.push(...box)
    at += size
  }
  return new Uint8Array(own)
}

/** Ask for the first key system that the browser has. */
async function findSystem(drm: DrmOptions, persistent: boolean) {
  const systems: [string, DrmSystem][] = drm.systems
    ? Object.entries(drm.systems)
    : [[drm.keySystem, drm]]
  let missing: unknown
  for (const [name, system] of systems) {
    const configurations = system.configurations ?? [
      {
        initDataTypes: name.startsWith('com.apple.fps') ? ['sinf', 'skd'] : ['cenc', 'keyids'],
        videoCapabilities: [{ contentType: 'video/mp4; codecs="avc1.42E01E"' }],
        audioCapabilities: [{ contentType: 'audio/mp4; codecs="mp4a.40.2"' }],
      },
    ]
    try {
      const access = await navigator.requestMediaKeySystemAccess(
        name,
        configurations.map((config) => ({
          ...config,
          persistentState: persistent ? 'required' : 'not-allowed',
          sessionTypes: [persistent ? 'persistent-license' : 'temporary'],
        })),
      )
      return { name, system, access }
    } catch (error) {
      missing = error
    }
  }
  throw refusal('This browser has no key system for this title.', missing)
}

async function certify(
  keys: MediaKeys,
  certificate: NonNullable<DrmSystem['serverCertificate']>,
  signal: AbortSignal,
) {
  let data: BufferSource
  if (typeof certificate === 'string' || certificate instanceof URL) {
    const response = await fetch(certificate, { signal, credentials: 'omit' })
    if (!response.ok) throw refusal('The server certificate is not available.', response)
    data = await response.arrayBuffer()
  } else data = bytes(certificate)
  signal.throwIfAborted()
  if (!(await keys.setServerCertificate(data)))
    throw refusal('The key system refused the server certificate.')
}

// Only the host application chooses the license service. Neither MPD data
// nor EXT-X-KEY URIs can cause a CDM challenge to be sent to a new origin.
async function createKeys(drm: DrmOptions, persistent: boolean, signal: AbortSignal) {
  signal.throwIfAborted()
  const { minHdcpVersion, licenseTimeoutMs = 15000 } = drm
  if (!Number.isInteger(licenseTimeoutMs) || licenseTimeoutMs < 1 || licenseTimeoutMs > 120000)
    throw new RangeError('Invalid license timeout.')
  if (
    minHdcpVersion !== undefined &&
    (typeof minHdcpVersion !== 'string' || !/^(?:1\.[0-4]|2\.[0-3])$/.test(minHdcpVersion))
  )
    throw new TypeError('Invalid HDCP version.')
  const { name, system, access } = await findSystem(drm, persistent)
  signal.throwIfAborted()
  const keys = await access.createMediaKeys()
  signal.throwIfAborted()
  if (system.serverCertificate)
    await certify(keys, system.serverCertificate, signal).catch((error) => {
      throw refusal('The server certificate did not work.', error)
    })
  signal.throwIfAborted()
  if (minHdcpVersion !== undefined) {
    if (
      !keys.getStatusForPolicy ||
      (await keys.getStatusForPolicy({ minHdcpVersion })) !== 'usable'
    )
      throw outputDenied()
    signal.throwIfAborted()
  }
  return { keys, license: system.license, name }
}

function validId(id: string) {
  return typeof id === 'string' && id.length > 0 && id.length <= 512
}

function checkSize(data: ArrayBuffer | ArrayBufferView) {
  if (!data?.byteLength || data.byteLength > 1024 * 1024) throw new Error('Invalid media key data.')
}

/** PlayReady wraps its challenge in a document that also names the headers of the request. */
function unwrap(message: ArrayBuffer): [BodyInit, [string, string][]] {
  // The document is in UTF-16.
  const text = message.byteLength % 2 ? '' : new TextDecoder('utf-16le').decode(message)
  if (!text.includes('PlayReadyKeyMessage'))
    return [message, [['content-type', 'application/octet-stream']]]
  const parts = new DOMParser().parseFromString(text, 'application/xml')
  const say = (of: Document | Element, tag: string) =>
    of.getElementsByTagName(tag)[0]?.textContent ?? ''
  const headers = Array.from(parts.getElementsByTagName('HttpHeader'))
  // fetch would send a string in UTF-8, which changes the bytes.
  const challenge = Uint8Array.from(atob(say(parts, 'Challenge')), (byte) => byte.charCodeAt(0))
  return [challenge, headers.map((header) => [say(header, 'name'), say(header, 'value')])]
}

async function askServer(
  server: Exclude<DrmSystem['license'], (...args: never[]) => unknown>,
  message: ArrayBuffer,
  signal: AbortSignal,
) {
  const { url, headers } =
    typeof server === 'string' || server instanceof URL
      ? { url: server, headers: undefined }
      : server
  const [body, wanted] = unwrap(message)
  const all = new Headers(wanted)
  new Headers(headers).forEach((value, name) => all.set(name, value))
  const options: RequestInit = { method: 'POST', body, headers: all, signal, credentials: 'omit' }
  const response = await fetch(url, options)
  if (!response.ok) throw refusal('The license request failed.', response)
  return response.arrayBuffer()
}

async function exchange(
  license: DrmSystem['license'],
  session: MediaKeySession,
  event: MediaKeyMessageEvent,
  signal: AbortSignal,
) {
  signal.throwIfAborted()
  let response: ArrayBuffer | ArrayBufferView
  try {
    response = await (typeof license === 'function'
      ? license(new Uint8Array(event.message), signal, event.messageType)
      : askServer(license, event.message, signal))
    signal.throwIfAborted()
    checkSize(response)
  } catch (error) {
    throw refusal('The license request failed.', error)
  }
  await session.update(bytes(response)).catch((error) => {
    throw refusal('The key system refused the license.', error)
  })
}

/** A session for one licence. */
interface Held {
  session: MediaKeySession
  /** Whether the media has asked for the licence. Nobody misses one that only a playlist names. */
  wanted: boolean
  /** Whether the key system takes the request. */
  taken: Promise<boolean>
}

/** Give the element its keys. The answer asks for a licence before the media does, with the
 * `pssh` box of a playlist. */
export async function attachKeys(
  video: HTMLVideoElement,
  drm: DrmOptions,
  signal: AbortSignal,
  refused: (reason: XvpError) => void,
) {
  const failed = (cause?: unknown) => refused(refusal('The key system failed.', cause))
  const { minHdcpVersion, licenseTimeoutMs = 15000, storedSessionIds } = drm
  if (
    storedSessionIds !== undefined &&
    (!Array.isArray(storedSessionIds) ||
      !storedSessionIds.length ||
      storedSessionIds.length > 32 ||
      new Set(storedSessionIds).size !== storedSessionIds.length ||
      ![...storedSessionIds].every(validId) ||
      drm.initData)
  )
    throw new TypeError('Invalid stored license selection.')
  const ids = storedSessionIds?.slice()
  const { keys, license, name } = await createKeys(drm, !!ids, signal)
  signal.throwIfAborted()
  await video.setMediaKeys(keys)
  if (signal.aborted) {
    await video.setMediaKeys(null)
    return
  }

  let initializing = 0
  let outstanding = 0
  const sessions = new Map<string, Held>()
  // Only an initialized session can be closed.
  const open = new Set<MediaKeySession>()
  const initialized = (session: MediaKeySession) => {
    if (signal.aborted) awaitRelease(signal.reason, session.close())
    else open.add(session)
  }
  const forget = (id: string, { session }: Held) => {
    if (sessions.get(id)?.session === session) sessions.delete(id)
    if (open.delete(session)) void session.close().catch(() => {})
  }
  signal.addEventListener(
    'abort',
    () => {
      for (const session of open) awaitRelease(signal.reason, session.close())
      open.clear()
      sessions.clear()
      awaitRelease(signal.reason, video.setMediaKeys(null))
    },
    { once: true },
  )

  function connect(id: string, wanted: boolean) {
    if (sessions.size >= 32) throw new Error('Too many media key sessions.')
    const session = keys.createSession(ids ? 'persistent-license' : 'temporary')
    const held: Held = { session, wanted, taken: Promise.resolve(true) }
    sessions.set(id, held)
    // The media asks again for what it needs, and hears then why it cannot have it.
    const refuse = (reason: XvpError) => (held.wanted ? refused(reason) : forget(id, held))
    const fail = (cause?: unknown) => refuse(refusal('The key system failed.', cause))
    let pending = Promise.resolve()
    session.addEventListener(
      'message',
      (event) => {
        // A CDM can send a renewal while an earlier challenge is still
        // outstanding. Bound retained messages and serialize per session.
        if (
          !event.message.byteLength ||
          event.message.byteLength > 1024 * 1024 ||
          (ids &&
            (event.messageType === 'license-request' || event.messageType === 'license-release')) ||
          outstanding >= 32
        )
          return fail()
        outstanding++
        pending = pending
          .then(async () => {
            signal.throwIfAborted()
            const late = () => refuse(refusal('The license request took too long.'))
            const timer = window.setTimeout(late, licenseTimeoutMs)
            const clear = () => clearTimeout(timer)
            signal.addEventListener('abort', clear, { once: true })
            try {
              await exchange(license, session, event, signal)
            } finally {
              clear()
              signal.removeEventListener('abort', clear)
            }
          })
          .catch((error) => {
            if (!signal.aborted) fail(error)
          })
          .finally(() => {
            outstanding--
          })
      },
      { signal },
    )
    session.addEventListener(
      'keystatuseschange',
      () => {
        session.keyStatuses.forEach((status) => {
          if (signal.aborted) return
          if (status === 'internal-error') fail()
          else if (
            status === 'output-restricted' ||
            (minHdcpVersion !== undefined && status === 'output-downscaled')
          )
            refuse(outputDenied())
        })
      },
      { signal },
    )
    return held
  }

  if (ids) {
    for (const id of ids) {
      signal.throwIfAborted()
      const { session } = connect(id, true)
      if (!(await session.load(id))) throw refusal('A stored license is not available.')
      initialized(session)
    }
    return
  }

  async function start(type: string, data: Uint8Array<ArrayBuffer>, wanted = true) {
    checkSize(data)
    if (initializing >= 32) throw new Error('Too many initialization records.')
    initializing++
    try {
      // The playlist and the media can name the same licence, but only the media has the boxes
      // of all key systems.
      const own = type === 'cenc' ? ownBoxes(data, name) : data
      const digest = await crypto.subtle.digest('SHA-256', own.length ? own : data)
      signal.throwIfAborted()
      const id = type + ':' + new Uint8Array(digest).join('.')
      for (let known; (known = sessions.get(id));) {
        known.wanted ||= wanted
        // The key system can refuse the box of the playlist, and take those of the media.
        if (!wanted || (await known.taken)) return
        signal.throwIfAborted()
      }
      const held = connect(id, wanted)
      const request = held.session.generateRequest(type, data).catch((error) => {
        forget(id, held)
        throw error
      })
      held.taken = request.then(
        () => true,
        () => false,
      )
      await request
      initialized(held.session)
    } finally {
      initializing--
    }
  }
  video.addEventListener(
    'encrypted',
    (event) => {
      if (event.initData)
        void start(event.initDataType, new Uint8Array(event.initData)).catch(failed)
      else if (!drm.initData) failed()
    },
    { signal },
  )
  if (drm.initData) await start(drm.initData.type, new Uint8Array(drm.initData.data))
  return (box: Uint8Array<ArrayBuffer>) => {
    if (!drm.initData && ownBoxes(box, name).length) void start('cenc', box, false).catch(() => {})
  }
}

// A library or reconnect must never purchase another license implicitly.
// Provisioning and destruction are explicit, bounded host operations.
let activeChanges = 0

export async function changeLicense(
  drm: DrmOptions,
  request: OfflineLicenseRequest,
  parent?: AbortSignal,
) {
  // Keep the requested action fixed across permission prompts and host calls.
  request = { ...request }
  const ms = drm.licenseTimeoutMs ?? 15000
  if (
    !Number.isInteger(ms) ||
    ms < 1 ||
    ms > 120000 ||
    drm.storedSessionIds !== undefined ||
    (request.action === 'acquire'
      ? !drm.initData || typeof request.saveId !== 'function'
      : request.action !== 'release' || !validId(request.sessionId))
  )
    throw new TypeError('Invalid offline license request.')
  if (request.action === 'acquire') {
    const { type, data } = drm.initData!
    checkSize(data)
    drm = { ...drm, initData: { type, data: new Uint8Array(data) } }
  }
  if (activeChanges >= 4) throw new Error('Too many offline license operations.')
  if (parent?.aborted) throw new DOMException('License operation cancelled.', 'AbortError')
  activeChanges++
  const scope = new AbortController()
  const { signal } = scope
  const stop = () => scope.abort()
  parent?.addEventListener('abort', stop, { once: true })
  const timer = window.setTimeout(stop, ms)
  let session: MediaKeySession | undefined
  async function run() {
    // Deletion must remain possible when an output is unavailable.
    const options = request.action === 'release' ? { ...drm, minHdcpVersion: undefined } : drm
    const { keys, license } = await createKeys(options, true, signal)
    signal.throwIfAborted()
    const current = keys.createSession('persistent-license')
    session = current
    let absent!: () => void
    const response = new Promise<void>((resolve, reject) => {
      absent = resolve
      let handling = false
      current.addEventListener(
        'message',
        (event) => {
          if (handling) return reject()
          handling = true
          void (async () => {
            checkSize(event.message)
            if (request.action === 'acquire') {
              if (event.messageType !== 'license-request' || !validId(current.sessionId))
                throw new Error('Unexpected license request.')
              // Journal the ID first. Even cancellation during update leaves a
              // reference the host can use to reconcile state on the next launch.
              await request.saveId(current.sessionId, signal)
            } else if (event.messageType !== 'license-release') {
              throw new Error('Unexpected license response.')
            }
            await exchange(license, current, event, signal)
          })().then(resolve, reject)
        },
        { signal },
      )
    })
    async function start() {
      if (request.action === 'acquire') {
        const { type, data } = drm.initData!
        await current.generateRequest(type, new Uint8Array(data))
      } else {
        const loaded = await current.load(request.sessionId)
        if (!loaded) return absent()
        signal.throwIfAborted()
        // A previous release may have reached remove() but lost its
        // acknowledgement. The CDM reissues that message on load.
        let released = false
        current.keyStatuses.forEach((value) => {
          if (value === 'released') released = true
        })
        if (!released) await current.remove()
      }
    }
    await Promise.all([start(), response])
    await current.close()
    session = undefined
  }
  try {
    await abortable(run(), signal)
  } catch {
    if (parent?.aborted) throw new DOMException('License operation cancelled.', 'AbortError')
    if (signal.aborted) throw new DOMException('License operation timed out.', 'TimeoutError')
    throw new Error('Offline license operation failed.')
  } finally {
    clearTimeout(timer)
    parent?.removeEventListener('abort', stop)
    stop()
    void session?.close().catch(() => {})
    activeChanges--
  }
}
