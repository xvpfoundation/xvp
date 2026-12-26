import type { MediaAuthorization, RequestOptions } from './sdk'
import { abortable, anySignal } from './signals'

/** Plain data so workers enforce the same policy for each independent range. */
export type RequestPolicy = {
  origin: string
  headers: [string, string][]
  allowed?: string[]
  timeoutMs: number
  broadcastReadTimeoutMs?: number
  authorized: boolean
  credentials: RequestCredentials
  proxy?: string
  mirror?: string
}

/** Where the bytes of a request are, and how long the whole resource is. */
export type Found = { blob: Blob; total: number }

/** Finds bytes on the disk. */
export type Disk = (address: string, first: number, last?: number) => Promise<Found | undefined>

const disks = new WeakMap<RequestPolicy, Disk>()
export const diskOf = (policy?: RequestPolicy) => policy && disks.get(policy)

/** What a download needs to play: a disk in the place of every server. */
export function diskPolicy(url: URL, disk: Disk) {
  const policy = requestPolicy(url, {})!
  disks.set(policy, disk)
  return policy
}

/** Answer like a server. */
async function readDisk(disk: Disk, address: string, range?: string) {
  const [, first, last] = /^bytes=(\d+)-(\d*)$/.exec(range ?? '') ?? []
  const found = await disk(address, Number(first ?? 0), last ? Number(last) : undefined)
  if (!found) return new Response(null, { status: 404 })
  const { blob, total } = found
  if (!first) return new Response(blob, { headers: { 'Content-Length': String(total) } })
  if (!blob.size) return new Response(null, { status: 416 })
  return new Response(blob, {
    status: 206,
    headers: {
      'Content-Length': String(blob.size),
      'Content-Range': `bytes ${first}-${Number(first) + blob.size - 1}/${total}`,
    },
  })
}

/** The application does not allow a request. Asking again changes nothing. */
export class Refusal extends Error {}

/** Whether only XVP can make these requests. A browser element cannot. */
export function customized(policy: RequestPolicy) {
  const { headers, authorized, credentials, allowed, proxy, mirror } = policy
  const direct = credentials === 'omit' && !allowed && !proxy && !mirror
  return !direct || authorized || headers.length > 0 || disks.has(policy)
}

/** Whether nobody on the way can read or change what comes from here: HTTPS, or this computer. */
export const isSecure = ({ protocol, hostname }: URL) =>
  protocol === 'https:' ||
  (protocol === 'http:' && ['127.0.0.1', '[::1]', 'localhost'].includes(hostname))

function httpOrigin(origin: string) {
  const value = new URL(origin)
  if (
    !['https:', 'http:'].includes(value.protocol) ||
    value.username ||
    value.password ||
    value.pathname !== '/' ||
    value.href !== value.origin + '/'
  )
    throw new TypeError('Expected an HTTP or HTTPS origin.')
  return value.origin
}

export function requestPolicy(url: URL, options?: RequestOptions): RequestPolicy | undefined {
  if (!options) return
  const headers = new Headers(options.headers)
  if (headers.has('range') || headers.has('if-range'))
    throw new TypeError('XVP controls byte ranges.')
  const timeoutMs = options.timeoutMs ?? 15000
  if (!Number.isSafeInteger(timeoutMs) || timeoutMs < 1 || timeoutMs > 60000)
    throw new RangeError('Request timeout must be 1–60000 ms.')
  const { broadcastReadTimeoutMs } = options
  if (
    broadcastReadTimeoutMs !== undefined &&
    (!Number.isSafeInteger(broadcastReadTimeoutMs) ||
      broadcastReadTimeoutMs < 1 ||
      broadcastReadTimeoutMs > 60000)
  )
    throw new RangeError('Broadcast read timeout must be 1–60000 ms.')
  const credentials = options.credentials ?? 'omit'
  if (!['omit', 'same-origin', 'include'].includes(credentials))
    throw new TypeError('Unknown media credential policy.')
  let allowed = options.allowedOrigins?.map(httpOrigin)
  const proxy = options.proxyOrigin === undefined ? undefined : httpOrigin(options.proxyOrigin)
  const mirror =
    options.adaptiveMirrorOrigin === undefined
      ? undefined
      : httpOrigin(options.adaptiveMirrorOrigin)
  if (mirror && allowed && !allowed.includes(mirror))
    throw new TypeError('Mirror excluded by allowedOrigins.')
  if (mirror && (proxy || mirror === url.origin))
    throw new TypeError('Use a distinct mirror without a proxy.')
  if (proxy || mirror) {
    if (!isSecure(new URL((proxy ?? mirror)!)))
      throw new TypeError('Use an HTTPS or loopback origin.')
    if (credentials !== 'omit' || options.authorize || !headers.keys().next().done)
      throw new TypeError('Use a direct URL for authenticated media.')
    // A manifest cannot add another origin for direct access unless its
    // caller explicitly permits that origin for direct access.
    allowed ??= []
  }
  const { authorize } = options
  if (authorize !== undefined && typeof authorize !== 'function')
    throw new TypeError('Expected a media authorization callback.')
  const policy = {
    origin: url.origin,
    headers: [...headers],
    allowed,
    timeoutMs,
    broadcastReadTimeoutMs,
    authorized: !!authorize,
    credentials,
    proxy,
    mirror,
  }
  if (authorize) providers.set(policy, authorize)
  return policy
}

/** Never forward source headers to a CDN or follow a redirect with credentials.
 * A policy explicitly listing additional origins also disables redirects. */
function requestInit(address: string, policy?: RequestPolicy, range?: string): RequestInit {
  if (!policy) return range ? { headers: { Range: range } } : {}
  const origin = new URL(address).origin
  const same = origin === policy.origin
  if (!same && policy.allowed && !policy.allowed.includes(origin))
    throw new Refusal('Media origin not allowed.')
  const headers = new Headers(same ? policy.headers : undefined)
  if (range) headers.set('Range', range)
  return {
    headers,
    redirect:
      policy.authorized || policy.allowed || policy.headers.length || policy.credentials !== 'omit'
        ? 'error'
        : 'follow',
    credentials: same ? policy.credentials : 'omit',
  }
}

type Authorize = NonNullable<RequestOptions['authorize']>
type Challenge = Omit<Parameters<Authorize>[0], 'signal'>
const providers = new WeakMap<RequestPolicy, Authorize>()
const denied = () => new Refusal('Media authorization failed.')

// File tracks and broadcast handshakes run off the main thread. Give each
// reader a private channel. Only the host holds the application callback.
export function serveAuthorization(policy: RequestPolicy) {
  const authorize = providers.get(policy)!
  const { port1, port2 } = new MessageChannel()
  let current: AbortController | undefined
  port1.onmessage = async ({ data }: MessageEvent<Challenge | null>) => {
    current?.abort()
    if (!data) return
    current = new AbortController()
    const { signal } = current
    try {
      if (new URL(data.url).origin !== policy.origin) throw denied()
      const answer = await authorize({ ...data, signal })
      if (!signal.aborted)
        port1.postMessage({ answer: answer && { url: answer.url, headers: answer.headers } })
    } catch {
      if (!signal.aborted) port1.postMessage({ failed: true })
    } finally {
      if (current?.signal === signal) current = undefined
    }
  }
  return {
    port: port2,
    close() {
      port1.close()
      current?.abort()
    },
  }
}

export function receiveAuthorization(policy: RequestPolicy, port: MessagePort) {
  // A file worker owns a sequential cursor with a single outstanding read.
  providers.set(
    policy,
    ({ signal, ...request }) =>
      new Promise((resolve, reject) => {
        const abort = () => {
          port.onmessage = null
          port.postMessage(null)
          reject(signal.reason)
        }
        signal.addEventListener('abort', abort, { once: true })
        port.onmessage = ({ data }) => {
          signal.removeEventListener('abort', abort)
          port.onmessage = null
          if (data.failed) reject(denied())
          else resolve(data.answer)
        }
        port.postMessage(request)
      }),
  )
}

async function permission(authorize: Authorize, request: Challenge, signal: AbortSignal) {
  // A provider can ignore cancellation. Stop waiting at the original deadline
  // and never use a late result or expose a provider exception in diagnostics.
  signal.throwIfAborted()
  try {
    return await abortable(authorize({ ...request, signal }), signal)
  } catch {
    signal.throwIfAborted()
    throw denied()
  }
}

function authorizedFetch(address: string, init: RequestInit, answer?: MediaAuthorization) {
  let target = address
  const headers = new Headers(init.headers)
  try {
    if (answer?.url !== undefined) {
      const replacement = new URL(answer.url)
      const original = new URL(address)
      if (
        replacement.origin !== original.origin ||
        replacement.pathname !== original.pathname ||
        replacement.username ||
        replacement.password ||
        replacement.hash
      )
        throw denied()
      target = replacement.href
    }
    for (const [name, value] of new Headers(answer?.headers)) {
      if (name === 'range' || name === 'if-range') throw denied()
      headers.set(name, value)
    }
  } catch {
    throw denied()
  }
  return fetch(target, { ...init, headers })
}

// One closure per resource, including any transient network retries.
export function mediaRequest(
  address: string,
  policy: RequestPolicy | undefined,
  options: {
    signal: AbortSignal
    method?: 'GET' | 'HEAD'
    cache?: RequestCache
    credentials?: RequestCredentials
    radio?: boolean
    headers?: Record<string, string>
    priority?: RequestPriority
  },
  range?: string,
) {
  const disk = diskOf(policy)
  if (disk) return () => readDisk(disk, address, range)
  const { radio, headers: extra, ...requestOptions } = options
  const init: RequestInit = {
    ...requestOptions,
    referrerPolicy: 'no-referrer',
    ...requestInit(address, policy, range),
  }
  if (radio || extra) {
    const headers = new Headers(init.headers)
    if (radio) headers.set('Icy-MetaData', '1')
    for (const [name, value] of Object.entries(extra ?? {})) headers.set(name, value)
    init.headers = headers
  }
  if (policy?.proxy) {
    const url = new URL(address)
    // Never resolve an arbitrary path as a network-path reference.
    const target = url.origin === policy.origin ? policy.proxy + url.pathname + url.search : address
    return () => fetch(target, init)
  }
  if (!policy?.authorized || new URL(address).origin !== policy.origin)
    return () => fetch(address, init)
  const authorize = providers.get(policy)
  if (!authorize) throw denied()
  const request: Challenge = { url: address, method: options.method ?? 'GET' }
  const { signal } = options
  let challenged = false
  return async () => {
    const first = await permission(authorize, request, signal)
    signal.throwIfAborted()
    const response = await authorizedFetch(address, init, first)
    const { status } = response
    if (challenged || (status !== 401 && status !== 403) || response.headers.has('Retry-After'))
      return response
    challenged = true
    let answer
    try {
      answer = await permission(authorize, { ...request, status }, signal)
    } catch (error) {
      await response.body?.cancel().catch(() => {})
      throw error
    }
    if (!answer) return response
    await response.body?.cancel().catch(() => {})
    signal.throwIfAborted()
    return authorizedFetch(address, init, answer)
  }
}

// Keep connection cancellation active after the handshake. A request
// timeout must cover authorization and headers without ending a healthy
// continuous body at the same deadline.
export async function continuousResponse(
  address: string,
  policy: RequestPolicy | undefined,
  source: { kind: 'icy'; signal: AbortSignal } | { kind: 'ts' },
) {
  const deadline = new AbortController()
  const timer = setTimeout(
    () => deadline.abort(new DOMException('Broadcast handshake timed out.', 'TimeoutError')),
    policy?.timeoutMs ?? 15000,
  )
  try {
    return await mediaRequest(address, policy, {
      signal: source.kind === 'icy' ? anySignal([source.signal, deadline.signal]) : deadline.signal,
      credentials: 'omit',
      cache: 'no-store',
      radio: source.kind === 'icy',
    })()
  } finally {
    clearTimeout(timer)
  }
}

// Only arm a deadline when the decoder asks for more network data. Pausing
// playback or filling the queue does not mean the server stopped sending.
export async function broadcastRead(
  reader: ReadableStreamDefaultReader<Uint8Array<ArrayBuffer>>,
  policy?: RequestPolicy,
) {
  const timeout = policy?.broadcastReadTimeoutMs
  if (timeout === undefined) return reader.read()
  let expired = false
  const timer = setTimeout(() => {
    expired = true
    void reader.cancel().catch(() => {})
  }, timeout)
  try {
    const data = await reader.read()
    if (expired) throw new DOMException('Broadcast read timed out.', 'TimeoutError')
    return data
  } finally {
    clearTimeout(timer)
  }
}
