import { readBlocks } from './response'
import type { OpenOptions, PlaybackSource, RandomAccessSource } from './sdk'
import { diskOf, mediaRequest, type RequestPolicy } from './requests'
import { FileAccess, ResponseBody, check_address, strong_etag } from '../generated/xvp.js'
import { RemoteBytes } from './remote'
import { START_OF_FILE } from './start'
import { abortable } from './signals'
import { XvpError } from './errors'

type Remote = { address: string; size: number; etag?: string; policy?: RequestPolicy }
/** A remote file and the window every reader of it shares on this thread. */
export type SharedRemote = Remote & { cache: RemoteBytes }
export type Source = Blob | RandomAccessSource | Remote | SharedRemote
export type WorkerSource = Blob | Remote | { size: number; port: MessagePort }

/** Normalize local input once so seeks and queue repeats share the same bytes. */
export function playbackSource(input: PlaybackSource): Blob | RandomAccessSource | URL {
  if (typeof input === 'string' || input instanceof URL)
    return mediaURL(new URL(input, document.baseURI).href)
  if (input instanceof Blob) return input
  if (input instanceof ArrayBuffer) return new Blob([input])
  if (input instanceof Uint8Array)
    return new Blob([
      input.buffer instanceof ArrayBuffer
        ? new Uint8Array(input.buffer, input.byteOffset, input.byteLength)
        : new Uint8Array(input),
    ])
  if (!input || typeof input.read !== 'function')
    throw new TypeError('Expected a URL, media bytes or a random-access reader.')
  const size = input.size
  if (!Number.isSafeInteger(size) || size <= 0) throw new RangeError('Invalid media size.')
  return { size, read: input.read.bind(input) }
}

export function mediaURL(value: string) {
  const url = new URL(value.trim())
  check_address(url.protocol, Boolean(url.username || url.password), location.protocol === 'https:')
  url.hash = ''
  return url
}

// Ask for the start of the file. The answer tells whether the server gives parts and how large
// the file is, and its body holds the first picture, which so takes a single request.
async function remoteFile(
  address: string,
  signal: AbortSignal,
  policy?: RequestPolicy,
  given?: OpenOptions['response'],
): Promise<Source> {
  // The readers go on with the answer after the file is open, so the signal and the deadline of
  // the opening must not end it then.
  const stop = new AbortController()
  const abort = () => stop.abort(signal.reason)
  let deadline: ReturnType<typeof setTimeout> | undefined
  const send = (method: 'GET' | 'HEAD' = 'GET', range?: string) => {
    clearTimeout(deadline)
    const late = () => stop.abort(new DOMException('The request timed out.', 'TimeoutError'))
    if (policy) deadline = setTimeout(late, policy.timeoutMs)
    return mediaRequest(address, policy, { method, signal: stop.signal }, range)()
  }
  signal.throwIfAborted()
  signal.addEventListener('abort', abort, { once: true })
  let access: FileAccess | undefined
  let response: Response | undefined
  try {
    response = (await startOf(given, signal)) ?? (await send('GET', START_OF_FILE))
    const header = (name: string) => response!.headers.get(name)
    const { ok, status } = response
    try {
      access = new FileAccess(status, header('Content-Range'), header('Content-Length'))
    } catch (error) {
      if (ok || !(error instanceof Error)) throw error
      throw new XvpError('http', error.message, { status, cause: error })
    }
    if (status === 200) return await boundedFile(response)
    if (access.needs_length()) {
      const head = await send('HEAD')
      access.head(head.status, head.headers.get('Content-Length'))
    }
    const size = access.size()
    if (size === undefined) {
      await response.body?.cancel()
      return await boundedFile(await send())
    }
    const etag = strong_etag(header('ETag') ?? '')
    const cache = new RemoteBytes(address, size, etag, policy)
    signal.throwIfAborted()
    if (response.body) void cache.follow(response.body, Number(header('Content-Length')) || size)
    return { address, size, policy, etag, cache }
  } catch (error) {
    stop.abort()
    if (response?.body && !response.body.locked) await response.body.cancel().catch(() => {})
    throw error
  } finally {
    clearTimeout(deadline)
    signal.removeEventListener('abort', abort)
    access?.free()
  }
}

/** The answer to a request that the page made itself. If that failed, a request of our own
 * tells what is wrong. */
export async function startOf(given: OpenOptions['response'], signal: AbortSignal) {
  if (!given) return undefined
  try {
    const response = await abortable(given, signal)
    const { ok, body } = response
    if (body?.locked) return undefined
    if (ok) return response
    await body?.cancel()
  } catch {
    signal.throwIfAborted()
  }
  return undefined
}

async function boundedFile(response: Response) {
  return new File(await readBody(response, 'file'), 'download')
}

export async function readBody(response: Response, kind: 'playlist' | 'file') {
  if (response.status !== 200 || !response.body) {
    await response.body?.cancel()
    const { status } = response
    throw new XvpError('http', `Cannot open this source (HTTP ${status}).`, { status })
  }
  return readBlocks(response, (length) => new ResponseBody(kind === 'playlist', length))
}

export async function resolveFile(
  file: Blob | RandomAccessSource | string,
  signal: AbortSignal,
  policy?: RequestPolicy,
  given?: OpenOptions['response'],
): Promise<Source> {
  if (typeof file !== 'string') return file
  const disk = diskOf(policy)
  if (!disk) return remoteFile(file, signal, policy, given)
  const found = await abortable(disk(file, 0), signal)
  if (!found) throw new XvpError('media', 'The files of this download are gone.')
  return found.blob
}
