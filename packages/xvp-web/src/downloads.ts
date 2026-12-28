import type { Entry, News, Protocol, Reply, Request } from './download-worker'
import { XvpError } from './errors'
import { mediaSource } from './media-source'
import {
  diskPolicy,
  requestPolicy,
  serveAuthorization,
  type Found,
  type RequestPolicy,
} from './requests'
import type {
  Download,
  DownloadOptions,
  Downloads,
  DownloadState,
  ListenerOptions,
  OpenOptions,
  RequestOptions,
} from './sdk'
import { abortable, anySignal } from './signals'
import { mediaURL } from './source'
import type { Progress } from './transfer'
import { Worker } from './worker'

/** How many requests run at the same time. */
const FETCHES = 4

/** Where the media of a download is, and how to read it there. */
export type Place = { url: URL; policy?: RequestPolicy; protocol?: Protocol }

/** A film or a stream on the disk, or on its way there. */
export class StoredDownload implements Download {
  state: DownloadState
  error?: XvpError
  /** What a player opens it as, once everything is here. */
  protocol?: Protocol
  private progressed: Progress
  /** Where the requests of the worker ask the application for its permission. */
  private channels: { close(): void }[] = []
  /** Whether the worker loads it, or will when it has its turn. */
  private going = false
  /** The last request to the worker that changed what it does. */
  private turn = 0

  constructor(
    private readonly library: Library,
    /** What is on the disk for it, as far as this page knows. */
    public entry: Entry,
    protocol?: Protocol,
  ) {
    this.progressed = entry.progress
    this.protocol = protocol
    this.state = protocol ? 'complete' : entry.paused ? 'paused' : 'waiting'
  }

  get id() {
    return this.entry.id
  }
  get source() {
    return this.entry.source
  }
  get bytes() {
    return this.progressed.bytes
  }
  get totalBytes() {
    return this.progressed.total
  }
  get progress() {
    return this.progressed.fraction
  }

  /** Where a player finds the media: on the disk, or on the server while something is missing. */
  place({ requests, alternateURLs, output, response, drm }: OpenOptions = {}): Place {
    if (requests || alternateURLs || output === 'browser' || response || drm)
      throw new TypeError('A download takes no settings for requests.')
    const { protocol, source, entry, library } = this
    const url = new URL(protocol ? source : entry.address)
    const policy = protocol
      ? diskPolicy(url, (...what) => library.find(this.id, ...what))
      : requestPolicy(url, library.requests)
    return { url, policy, protocol }
  }

  /** The worker reports something. What it did before the last request does not count. */
  hear(news: News) {
    if (news.turn !== this.turn) return
    if (news.entry) this.entry = news.entry
    else this.take(news)
  }

  take(news: Partial<News>) {
    const { state = this.state, progress = this.progressed, protocol, error } = news
    this.progressed = progress
    this.protocol = protocol
    this.error = error && new XvpError(error.code, error.message, error)
    this.state = state
    if (state !== 'waiting' && state !== 'running') this.rest()
    this.library.changed(this)
  }

  /** The worker makes no more requests. */
  private rest() {
    this.going = false
    for (const channel of this.channels) channel.close()
    this.channels = []
  }

  private get over() {
    return this.state === 'complete' || this.state === 'removed' || this.library.ended.aborted
  }

  pause() {
    if (this.over || this.state === 'paused') return
    this.turn = this.library.order(this, { do: 'pause', id: this.id })
    this.take({ state: 'paused' })
  }

  resume() {
    if (this.over || this.going) return
    const policy = requestPolicy(new URL(this.entry.address), this.library.requests)
    // A channel carries one question at a time, so each request that runs has its own.
    const channels = policy?.authorized
      ? Array.from({ length: FETCHES }, () => serveAuthorization(policy))
      : []
    const ports = channels.map(({ port }) => port)
    const policies = Array.from({ length: FETCHES }, () => policy && { ...policy })
    const unpause = this.state !== 'waiting'
    const request = { do: 'start', id: this.id, unpause, policies, ports } as const
    this.turn = this.library.order(this, request, ports)
    this.channels = channels
    this.going = true
    this.take({ state: 'waiting' })
  }

  /** Load from an address with another token. */
  move(address: string) {
    if (this.over || address === this.entry.address) return
    this.entry.address = address
    this.turn = this.library.order(this, { do: 'move', id: this.id, address })
    this.rest()
  }

  async remove() {
    if (this.state === 'removed') return
    const done = this.library.call({ do: 'remove', id: this.id })
    this.take({ state: 'removed' })
    await done
  }

  async finished({ signal }: { signal?: AbortSignal } = {}) {
    const { promise, resolve, reject } = Promise.withResolvers<void>()
    const look = () => {
      if (this.state === 'complete') resolve()
      else if (this.state === 'error') reject(this.error)
      else if (this.state === 'removed')
        reject(new DOMException('This download was removed.', 'AbortError'))
    }
    const stop = this.library.on('change', look)
    look()
    const { ended } = this.library
    try {
      await abortable(promise, signal ? anySignal([signal, ended]) : ended)
    } finally {
      stop()
    }
  }
}

/** The page's side of the worker that loads and stores. */
export class Library implements Downloads {
  private readonly worker = new Worker(new URL('./download-worker.ts', import.meta.url), {
    type: 'module',
  })
  private readonly events = new EventTarget()
  private readonly items = new Map<string, StoredDownload>()
  private readonly calls = new Map<number, PromiseWithResolvers<unknown>>()
  private count = 0
  private asked = false
  private readonly lifetime = new AbortController()
  /** Aborts when the page closes this. */
  readonly ended = this.lifetime.signal

  private constructor(readonly requests?: RequestOptions) {
    this.worker.onmessage = ({ data }: MessageEvent<Reply>) => this.hear(data)
    this.worker.onerror = (event) => {
      event.preventDefault()
      const stopped = new XvpError('media', 'The worker for downloads stopped.')
      for (const call of this.calls.values()) call.reject(stopped)
      this.calls.clear()
    }
    // Firefox can leave the worker online when the page loses its network.
    const network = () => this.call({ do: 'network', online: navigator.onLine }).catch(() => {})
    addEventListener('offline', network, { signal: this.ended })
    addEventListener('online', network, { signal: this.ended })
    void network()
  }

  static async open(name: string, requests?: RequestOptions) {
    // Settings that are wrong for every address are refused before anything begins.
    requestPolicy(new URL('about:blank'), requests)
    const library = new Library(requests)
    const module = new URL('../generated/downloads_bg.wasm', import.meta.url).href
    try {
      const found = await library.call({ do: 'open', module, name })
      for (const { entry, protocol } of found as { entry: Entry; protocol?: Protocol }[])
        library.items.set(entry.id, new StoredDownload(library, entry, protocol))
      for (const item of library.items.values()) if (item.state === 'waiting') item.resume()
      return library
    } catch (error) {
      library.close()
      throw error
    }
  }

  get list() {
    return Array.from(this.items.values())
  }

  get(id: string) {
    return this.items.get(id)
  }

  add(source: string | URL, options: DownloadOptions = {}) {
    this.ended.throwIfAborted()
    const address = mediaURL(new URL(source, document.baseURI).href).href
    const { id = address, maxHeight, highDynamicRange = false } = options
    if (typeof id !== 'string' || !id) throw new TypeError('Expected an identifier.')
    if (maxHeight !== undefined && !(Number.isInteger(maxHeight) && maxHeight > 0))
      throw new RangeError('Expected a height in pixels.')
    // The other settings can be wrong for this address.
    requestPolicy(new URL(address), this.requests)
    this.persist()
    let item = this.items.get(id)
    if (item) item.move(address)
    else {
      const entry: Entry = {
        id,
        source: address,
        address,
        wishes: {
          maxHeight,
          audio: [...(options.audioLanguages ?? [])],
          subtitles: [...(options.subtitleLanguages ?? [])],
          highDynamicRange,
        },
        added: Date.now(),
        paused: false,
        progress: { bytes: 0, fraction: 0 },
      }
      item = new StoredDownload(this, entry)
      this.items.set(id, item)
      this.order(item, { do: 'add', entry })
    }
    item.resume()
    return item
  }

  /** Ask the browser not to delete the files when it needs room. */
  private persist() {
    if (this.asked) return
    this.asked = true
    navigator.storage.persist().catch(() => {})
  }

  on(
    type: 'change',
    listener: (event: { readonly download: Download }) => void,
    { signal, once }: ListenerOptions = {},
  ) {
    const call = (event: Event) => listener((event as CustomEvent).detail)
    this.events.addEventListener(type, call, { signal, once })
    return () => this.events.removeEventListener(type, call)
  }

  changed(download: StoredDownload) {
    if (download.state === 'removed') this.items.delete(download.id)
    this.events.dispatchEvent(new CustomEvent('change', { detail: { download } }))
  }

  find(id: string, address: string, first: number, last?: number) {
    return this.call({ do: 'find', id, address, first, last }) as Promise<Found | undefined>
  }

  call(request: Request, transfer: Transferable[] = []) {
    if (this.ended.aborted) return Promise.reject(this.ended.reason)
    const call = Promise.withResolvers<unknown>()
    this.calls.set(++this.count, call)
    this.worker.postMessage({ call: this.count, request }, transfer)
    return call.promise
  }

  /** Ask for something whose failure is one of the download. Returns the number of the request. */
  order(download: StoredDownload, request: Request, transfer?: Transferable[]) {
    const isHere = () => !this.ended.aborted && this.items.get(download.id) === download
    this.call(request, transfer).then(
      (entry) => {
        if (!isHere()) return
        if (entry) download.entry = entry as Entry
        else download.take({ state: 'removed' })
      },
      (error) => {
        if (isHere()) download.take({ state: 'error', error })
      },
    )
    return this.count
  }

  private hear(reply: Reply) {
    if ('question' in reply) {
      const { question, formats } = reply
      const plays = (format: string) => Number(mediaSource()?.isTypeSupported(format) ?? false)
      const answers = Uint8Array.from(formats, plays)
      this.call({ do: 'plays', question, answers }).catch(() => {})
    } else if ('news' in reply) this.items.get(reply.id)?.hear(reply.news)
    else {
      const { call, answer, error } = reply
      if (error) this.calls.get(call)?.reject(new XvpError(error.code, error.message, error))
      else this.calls.get(call)?.resolve(answer)
      this.calls.delete(call)
    }
  }

  close() {
    this.lifetime.abort(new DOMException('These downloads are closed.', 'AbortError'))
    this.worker.terminate()
    for (const call of this.calls.values()) call.reject(this.ended.reason)
    this.calls.clear()
  }
}
