import { queue_destination } from '../generated/xvp.js'
import { mediaURL, playbackSource } from './source'
import type { Ready } from './ahead'
import { castFile } from './cast'
import { StoredDownload } from './downloads'
import { protocolFor } from './playlist'
import { isSecure, requestPolicy, type RequestPolicy } from './requests'
import type {
  AdaptiveOptions,
  FileOptions,
  OpenOptions,
  PlaybackSource,
  QueueItem,
  RandomAccessSource,
  PlaybackQueue,
  RepeatMode,
  Protocol,
} from './sdk'

export type Item = {
  source: Blob | RandomAccessSource | URL
  protocol: Exclude<Protocol, 'auto' | 'playlist'>
  /** Knows where the media is when the item has its turn. */
  stored?: StoredDownload
  label: string
  policy?: RequestPolicy
  endpoints?: readonly Endpoint[]
  browserFile?: boolean
  software?: boolean
  toneMapping?: boolean
  adaptive?: AdaptiveOptions
  response?: OpenOptions['response']
  ready?: Ready
}

export type Endpoint = { address: string; policy: RequestPolicy }

export function streamEndpoints(
  url: URL | undefined,
  protocol: Protocol | undefined,
  options?: FileOptions,
  protectedMedia = false,
): Endpoint[] | undefined {
  const others = options?.alternateURLs
  if (others === undefined) return
  if (!url || (protocol !== 'hls' && protocol !== 'dash') || protectedMedia || options?.requests)
    throw new TypeError('Alternate URLs require public adaptive playback.')
  if (!Array.isArray(others) || others.length < 1 || others.length > 2)
    throw new RangeError('Provide one or two stream alternatives.')
  const seen = new Set<string>()
  return [url, ...others].map((item) => {
    const source = mediaURL(String(item))
    if (source.search || seen.has(source.href) || !isSecure(source))
      throw new TypeError('Use distinct public HTTPS endpoints without query strings.')
    seen.add(source.href)
    return { address: source.href, policy: requestPolicy(source, { allowedOrigins: [] })! }
  })
}

export function adaptivePolicy(options?: AdaptiveOptions): AdaptiveOptions | undefined {
  if (!options) return
  const { maxVideoBitrate, audioLanguage, audioDescription, liveTargetSeconds, historySeconds } =
    options
  const { limitToPlayerSize, analytics } = options
  if (limitToPlayerSize !== undefined && typeof limitToPlayerSize !== 'boolean')
    throw new TypeError('Expected a boolean player size limit.')
  for (const id of [analytics?.contentId, analytics?.sessionId])
    // Neither the CMCD format nor an HTTP header allows other characters.
    if (id !== undefined && (typeof id !== 'string' || !/^[ -~]{1,64}$/.test(id)))
      throw new TypeError('Expected an analytics identifier of 1 to 64 ASCII characters.')
  if (
    historySeconds !== undefined &&
    (!Number.isInteger(historySeconds) || historySeconds < 5 || historySeconds > 120)
  )
    throw new RangeError('Choose 5 to 120 whole seconds of live replay.')
  if (
    liveTargetSeconds !== undefined &&
    (!Number.isFinite(liveTargetSeconds) || liveTargetSeconds < 1.5 || liveTargetSeconds > 60)
  )
    throw new RangeError('Choose a live target between 1.5 and 60 seconds.')
  if (
    maxVideoBitrate !== undefined &&
    (!Number.isSafeInteger(maxVideoBitrate) || maxVideoBitrate <= 0)
  )
    throw new RangeError('Expected a positive video bitrate in bits per second.')
  if (audioDescription !== undefined && typeof audioDescription !== 'boolean')
    throw new TypeError('Expected a boolean audio description preference.')
  if (
    audioLanguage !== undefined &&
    (typeof audioLanguage !== 'string' ||
      audioLanguage.length > 128 ||
      !/^[a-z]{1,8}(-[a-z0-9]{1,8})*$/i.test(audioLanguage))
  )
    throw new TypeError('Expected an audio language tag such as en or pt-BR.')
  if (
    maxVideoBitrate === undefined &&
    audioLanguage === undefined &&
    audioDescription === undefined &&
    liveTargetSeconds === undefined &&
    historySeconds === undefined &&
    !limitToPlayerSize &&
    !analytics
  )
    return
  return {
    maxVideoBitrate,
    audioLanguage,
    audioDescription,
    liveTargetSeconds,
    historySeconds,
    limitToPlayerSize,
    analytics: analytics && { ...analytics },
  }
}

/** Validate before replacing the current source, including queue entries. */
export function browserFile(source: Item['source'], options?: FileOptions) {
  if (options?.toneMapping !== undefined && options.toneMapping !== 'sdr')
    throw new TypeError('Unknown tone mapping mode.')
  const output = options?.output
  if (output === undefined || output === 'managed') return false
  if (output !== 'browser') throw new TypeError('Unknown output.')
  if (source instanceof URL) castFile(source)
  else if (
    !(source instanceof Blob) ||
    !['video/mp4', 'audio/mp4'].includes(source.type) ||
    source.size < 16
  )
    throw new TypeError('Browser output takes a public MP4 URL, or a video/mp4 or audio/mp4 Blob.')
  if (options?.toneMapping || options?.software || options?.requests || options?.adaptive)
    throw new TypeError('Browser output conflicts with software or stream settings.')
  return true
}

function prepare(item: QueueItem): Item {
  const { label, options } = item
  const stored = item.source instanceof StoredDownload ? item.source : undefined
  const place = stored?.place(options)
  const source = place?.url ?? playbackSource(item.source as PlaybackSource)
  const local = browserFile(source, options)
  const url = source instanceof URL ? source : undefined
  const wanted = place?.protocol ?? item.protocol
  const protocol = (!wanted || wanted === 'auto' ? url && protocolFor(url) : wanted) ?? 'file'
  const endpoints = streamEndpoints(url, protocol, options)
  if (!url) {
    if (protocol !== 'file') throw new TypeError('Stream protocols require a URL.')
    return {
      source,
      protocol: 'file',
      browserFile: local,
      label: label || (source instanceof File ? source.name : 'Media'),
      software: options?.software,
      toneMapping: !!options?.toneMapping,
    }
  }
  if (options?.toneMapping && protocol !== 'file')
    throw new TypeError('Tone mapping requires a managed file.')
  if (protocol === 'playlist') throw new TypeError('Open channel lists directly.')
  return {
    source: url,
    stored,
    browserFile: local,
    endpoints,
    protocol,
    label: label || url.host,
    policy: place ? place.policy : requestPolicy(url, options?.requests),
    adaptive: adaptivePolicy(options?.adaptive),
    toneMapping: !!options?.toneMapping,
    software: options?.software,
  }
}

/** The item as it opens now. Its download can be complete, gone or somewhere else by then. */
export function placed(item: Item): Item {
  if (!item.stored) return item
  const { url, policy, protocol = item.protocol } = item.stored.place()
  return { ...item, source: url, policy, protocol }
}

/** Retain local sources and resolved URL policies in the host. Only counts
 * and indexes cross the WASM boundary when choosing the next item. */
export class Queue implements PlaybackQueue {
  private entries: Item[] = []
  private selection = -1
  private mode: RepeatMode = 'off'
  private disposed = false
  constructor(
    private readonly load: (item: Item, play: boolean) => Promise<void>,
    private readonly playing: () => boolean,
  ) {}
  get index() {
    return this.selection
  }
  get size() {
    return this.entries.length
  }
  get labels() {
    return this.entries.map((item) => item.label)
  }
  get repeat() {
    return this.mode
  }
  set repeat(value: RepeatMode) {
    this.check()
    if (!['one', 'all', 'off'].includes(value)) throw new RangeError('Unknown repeat mode.')
    this.mode = value
  }
  private check(index?: number) {
    if (this.disposed) throw new Error('This queue is closed.')
    if (index !== undefined && (!Number.isInteger(index) || !this.entries[index]))
      throw new RangeError('Unknown queue entry.')
  }
  clear() {
    this.entries = []
    this.selection = -1
    this.mode = 'off'
  }
  dispose() {
    this.clear()
    this.disposed = true
  }
  channels(items: Item[]) {
    this.entries = items
    this.selection = 0
  }
  async replace(items: readonly QueueItem[], index = 0) {
    this.check()
    if (!items.length || items.length > 2000 || !Number.isInteger(index) || !items[index])
      throw new RangeError('Choose an entry in a queue of up to 2,000 items.')
    this.entries = Array.from(items, prepare)
    await this.goTo(index, false)
  }
  append(item: QueueItem) {
    this.check()
    if (this.entries.length >= 2000) throw new RangeError('Queue limit reached.')
    this.entries.push(prepare(item))
  }
  remove(index: number) {
    this.check(index)
    this.entries.splice(index, 1)
    if (index === this.selection) this.selection = -1
    else if (index < this.selection) this.selection--
  }
  move(from: number, to: number) {
    this.check(from)
    this.check(to)
    const active = this.entries[this.selection]
    this.entries.splice(to, 0, this.entries.splice(from, 1)[0]!)
    if (active) this.selection = this.entries.indexOf(active)
  }
  shuffle() {
    this.check()
    // Keep the playing item and history. Randomize only upcoming items.
    const start = this.selection + 1
    for (let i = this.entries.length - 1; i > start; i--) {
      const j = start + Math.floor(Math.random() * (i - start + 1))
      const item = this.entries[i]!
      this.entries[i] = this.entries[j]!
      this.entries[j] = item
    }
  }
  async goTo(index: number, play = this.playing()) {
    this.check(index)
    this.selection = index
    await this.load(this.entries[index]!, play)
  }
  private target(direction: -1 | 0 | 1) {
    this.check()
    if (this.selection < 0) return direction === 1 && this.entries.length ? 0 : undefined
    return queue_destination(this.entries.length, this.selection, direction, this.mode)
  }
  async next() {
    const target = this.target(1)
    if (target === undefined) return false
    await this.goTo(target)
    return true
  }
  async previous() {
    const target = this.target(-1)
    if (target === undefined) return false
    await this.goTo(target)
    return true
  }
  advance() {
    const target = this.target(0)
    if (target === undefined) return
    return this.goTo(target, true)
  }
  /** What plays by itself after this title. */
  get upcoming() {
    const target = this.target(0)
    return target === undefined ? undefined : this.entries[target]
  }
}
