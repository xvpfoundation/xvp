import { mediaRequest, type RequestPolicy } from './requests'
import { MediaError, Remuxer } from './codecs'
import type { AdaptiveOptions, OpenOptions, SessionData, TrackKind, Rendition } from './sdk'
import type { EnginePictures } from './engine-pictures'
import { Beginning, Fragment, type Watch } from './fragment'
import type { StreamSound } from './stream-sound'
import { TextMenu, type TextPlan } from './text-menu'
import { Choices } from './choices'
import { mediaURL, startOf } from './source'
import { ClientData, withoutData, type Note } from './cmcd'
import { readBlocks, concatenate, retryAfter } from './response'
import { type EventMessage, EventTimeline, request_delay, ResponseBody } from '../generated/xvp.js'
import { abortable, anySignal, following, Silence } from './signals'

/** Media Source, or the managed variant that is all an iPhone offers. There
 * the browser decides when to load and may drop media at any time. */
export const mediaSource = () =>
  globalThis.MediaSource ??
  (globalThis as { ManagedMediaSource?: typeof MediaSource }).ManagedMediaSource

type BufferedChange = Event & { readonly removedRanges?: TimeRanges }

/** Whether the boxes in front of a fragment's media are still arriving. */
function leading(bytes: Uint8Array) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength)
  for (let at = 0; at < 65536;) {
    if (at + 8 > bytes.length) return true
    const kind = view.getUint32(at + 4)
    // styp, sidx, prft and emsg are small. Anything else starts the media.
    if (![0x73747970, 0x73696478, 0x70726674, 0x656d7367].includes(kind)) return false
    const size = view.getUint32(at)
    if (size < 8) return false
    if (at + size > bytes.length) return true
    at += size
  }
  return false
}

export function readEvents(timeline: EventTimeline, start: number, end: number) {
  const events = timeline.between(start, end)
  try {
    return events.map((event) =>
      Object.freeze({
        start: event.start(),
        duration: event.duration(),
        id: event.id(),
        scheme: event.scheme(),
        value: event.value(),
        data: event.data(),
        title: event.title(),
      }),
    )
  } finally {
    for (const event of events) event.free()
  }
}

/** How to load something, beyond its address. */
type MediaRequest = {
  note?: Note
  /** The answer to a request that the page has made itself. */
  response?: OpenOptions['response']
  /** The same resource on another origin, for one more attempt. */
  mirror?: string
  /** Whether a change of network may start the request again. */
  handoff?: boolean
  /** Receives the bytes while they arrive. */
  sink?: Fragment
}

const STEERING_LIMIT = 64 * 1024

// Reconnecting to the same quality cannot help a browser that does not switch.
// Keep this apart from an append that was given up or a seek.
export class UnsupportedSwitch extends Error {
  constructor() {
    super('The browser cannot switch stream codecs.')
  }
}

/** Something to load, as the engine names it. */
export type Source = [address: string, first: number | undefined, limit: number]

/** The browser took media for broken. That closes the output. */
export class Rejection extends Error {
  /** What it refused. */
  source?: Source
}

/**
 * What a browser does for the streaming engine: requests, Media Source buffers
 * and what the application sees of a stream. Everything belongs to one
 * connection and ends with it.
 */
export class MediaOutput {
  readonly text: TextMenu
  readonly sessionData: SessionData[] = []
  /** How far from the end a viewer belongs who goes to the live edge, in seconds. */
  distance = 0
  /** The length of the stream. Media Source can make its own longer by the padding
   * of the last sound. */
  presentationDuration?: number
  /** Milliseconds since 1970 at media time zero. */
  wall?: number
  /** Pictures for the timeline, apart from playback. */
  pictures?: EnginePictures
  /** Takes over when the viewer is somewhere without media. */
  relocated = () => {}
  continues: (target: number) => boolean = () => false
  pendingTarget?: number
  checkPictures?: () => void
  /** What an output has of a fragment whose download broke off. */
  private readonly beginnings = new Map<number, Beginning>()
  /** Where the pictures on the screen ended when other ones came for them. */
  private torn?: number
  /** Takes over when the viewer chooses a quality or a language. */
  chosen: (track: number, index: number | null) => void = () => {}
  /** Takes over when the manifest names a licence that the media will need. */
  licence: (data: Uint8Array<ArrayBuffer>) => void = () => {}
  // The position to start from until the element accepts one.
  private start?: number
  private unbuffered = false
  private releaseClock?: () => void
  private bufferedClock?: () => void
  private readonly analytics?: ClientData
  /** Bits per second that the network carried lately, or 0. */
  speed = 0
  private starved = false
  private quality = { at: 0, height: 0, total: 0, dropped: 0 }
  private demanding = { height: 0, until: 0 }
  mirroredResources = 0
  /** A decoder rejected what a cache may have kept. */
  distrust = false
  /** The first segment that each output took. */
  readonly begun: (Source | undefined)[] = []
  replayRange?: { start: number; end: number }
  private readonly events = new EventTimeline()
  private readonly source = new (mediaSource()!)()
  private readonly buffers = new Map<number, { buffer: SourceBuffer; mime: string }>()
  private readonly url = URL.createObjectURL(this.source)
  private opening?: Promise<void>
  // End of the media appended since the last full clear.
  private filled = 0
  // Media from before the last seek is still loaded.
  private kept = false
  // The browser has no room for it any more.
  private crowded = false
  // Where the browser dropped media that has not played yet.
  private hole?: number
  private remuxer?: Remuxer
  private readonly catalog = new Map<number, Rendition[]>()
  private readonly preferred = new Map<number, number>()
  /** Changes with the tracks. */
  revision = 0
  /** Whether the element has keys, or gets them. */
  private keys = false
  /** What gives up on the media that waits to be appended, for each output. */
  private readonly transfers = [new AbortController(), new AbortController()]
  /** Requests that a change of network may start again. */
  private readonly restartable = new Set<AbortController>()
  private reserved?: {
    address: string
    response: Promise<Response>
    stop: AbortController
    started: number
    answered?: number
    timer: ReturnType<typeof setTimeout>
  }

  constructor(
    private readonly video: HTMLVideoElement,
    readonly signal: AbortSignal,
    readonly describe: (live: boolean) => void,
    private readonly wake: () => void,
    private readonly sound?: StreamSound,
    private readonly policy?: RequestPolicy,
    dash = false,
    private readonly options?: AdaptiveOptions,
    private readonly choices = new Choices(),
  ) {
    this.text = new TextMenu(signal)
    video.addEventListener('pause', () => this.discard(), { signal })
    if (options?.analytics) this.analytics = new ClientData(options.analytics, dash ? 'd' : 'h')
    // Setting the first position can itself fire seeking before there is any
    // media. The engine chose that position.
    let loaded = false
    video.addEventListener(
      'loadeddata',
      () => {
        loaded = true
      },
      { once: true, signal },
    )
    video.addEventListener(
      'seeking',
      () => {
        if (!loaded) return
        const buffered = video.buffered
        // Loading may go on behind another part. Start again from this one,
        // which costs no request for what is there.
        if (this.kept && buffered.length > 1) return this.relocated()
        if (this.covers(buffered, video.currentTime)) return
        if (!this.replayRange && !Number.isFinite(video.duration)) return
        this.relocated()
      },
      { signal },
    )
    video.addEventListener('loadeddata', () => (this.start = undefined), { signal })
    video.addEventListener(
      'seeked',
      () => {
        const { start } = this
        // The first picture can be a little later than the place to start.
        if (start !== undefined && Math.abs(video.currentTime - start) <= 0.5)
          this.start = undefined
      },
      { signal },
    )
    // Everything before the hole still plays. Load again once it is reached.
    video.addEventListener(
      'waiting',
      () => {
        this.starved = loaded && !video.seeking
        if (this.hole !== undefined && video.currentTime > this.hole - 0.5) this.refill()
      },
      { signal },
    )
    signal.addEventListener(
      'abort',
      () => {
        this.discard()
        URL.revokeObjectURL(this.url)
        this.events.free()
      },
      { once: true },
    )
  }

  metadataBetween(start: number, end: number) {
    return readEvents(this.events, start, end)
  }

  /** Give up on the media that waits to be appended, on one output or on all. */
  interrupt(only?: number) {
    if (!only) this.discard()
    this.transfers.forEach((transfer, track) => {
      if (only !== undefined && track !== only) return
      transfer.abort()
      this.transfers[track] = new AbortController()
      const begun = this.beginnings.get(track)
      if (begun) begun.void = true
    })
  }

  private refill() {
    this.hole = undefined
    this.relocated()
  }

  // Only a managed source reports this. A late report of our own removal
  // concerns media from before the clear, which `filled` no longer covers.
  private dropped(ranges?: TimeRanges) {
    const { currentTime, paused } = this.video
    for (let i = 0; i < (ranges?.length ?? 0); i++) {
      const start = Math.max(ranges!.start(i), currentTime)
      if (start >= Math.min(ranges!.end(i), this.filled)) continue
      this.hole = Math.min(start, this.hole ?? Infinity)
    }
    if (this.hole !== undefined && paused) this.refill()
  }

  /** Attach to the video element. The manifest loads in the meantime. Protected media waits
   * for the keys of the element. */
  connect(keys?: Promise<unknown>) {
    this.keys = !!keys
    this.opening = Promise.all([this.wait(this.source, 'sourceopen'), keys]).then(() => {})
    // The engine reports a failure once it waits for the source.
    this.opening.catch(() => {})
    // A managed source opens only without an AirPlay route.
    if ('streaming' in this.source) this.video.disableRemotePlayback = true
    this.video.src = this.url
  }

  /** Settles once the browser accepts media. */
  opened() {
    return this.opening
  }

  private wait(target: EventTarget, name: string, timeout?: number, signal = this.signal) {
    signal.throwIfAborted()
    return new Promise<void>((resolve, reject) => {
      const events = new AbortController()
      const options = { signal: events.signal }
      let timer: number | undefined
      const finish = (event?: Event) => {
        clearTimeout(timer)
        events.abort()
        if (signal.aborted) reject(signal.reason)
        else if (event?.type === 'error' || event?.type === 'abort')
          reject(new Rejection('Media Source rejected a fragment.'))
        else resolve()
      }
      signal.addEventListener('abort', finish, options)
      if (name === 'updateend') target.addEventListener('abort', finish, options)
      target.addEventListener(name, finish, options)
      target.addEventListener('error', finish, options)
      if (timeout !== undefined) timer = window.setTimeout(finish, timeout)
    })
  }

  position() {
    return this.start ?? this.video.currentTime
  }

  private covers(buffered: TimeRanges, seconds: number, through = seconds) {
    for (let i = 0; i < buffered.length; i++)
      if (buffered.start(i) <= seconds && through < buffered.end(i)) return true
    return false
  }

  /** Go to a position, for the viewer or for the engine. The last one counts.
   * WebKit forgets a position set before the first header, and returns to zero
   * from one without media. Keep it until there is a picture. */
  startAt(seconds: number) {
    this.pendingTarget = undefined
    this.releaseClock?.()
    const { video } = this
    this.unbuffered = !this.covers(video.buffered, seconds)
    if (
      !video.paused &&
      video.videoWidth &&
      Number.isFinite(this.presentationDuration) &&
      (navigator.vendor === 'Google Inc.' || navigator.vendor === 'Apple Computer, Inc.') &&
      !document.hidden &&
      !this.has_keys() &&
      video.playbackRate === 1 &&
      video.defaultPlaybackRate === 1 &&
      Math.abs(seconds - video.currentTime) > 0.001
    )
      this.holdClock(seconds)
    this.start = seconds
    // Seeking into an incomplete WebKit fragment can decode the old
    // pictures twice. Wait for the append only if Rust can keep it.
    if (
      this.releaseClock &&
      this.unbuffered &&
      !video.seeking &&
      navigator.vendor === 'Apple Computer, Inc.' &&
      this.continues(seconds)
    ) {
      this.pendingTarget = seconds
      return
    }
    video.currentTime = seconds
  }

  private land() {
    const target = this.pendingTarget
    this.pendingTarget = undefined
    if (target !== undefined && !this.signal.aborted) this.video.currentTime = target
  }

  // The clock can run before the compositor has the seek picture.
  // Leave the play intent alone. A hidden tab can lose the refresh altogether.
  private holdClock(target: number) {
    const { video, signal } = this
    let frame: number | undefined
    const release = () => {
      if (this.releaseClock !== release) return
      this.releaseClock = this.bufferedClock = undefined
      this.land()
      clearTimeout(limit)
      if (frame !== undefined) cancelAnimationFrame(frame)
      video.removeEventListener('seeked', ready)
      video.removeEventListener('timeupdate', ready)
      video.removeEventListener('error', release)
      video.removeEventListener('pause', release)
      signal.removeEventListener('abort', release)
      if (video.playbackRate === 0) video.playbackRate = video.defaultPlaybackRate
    }
    const ready = () => {
      if (video.seeking || frame !== undefined) return
      limit ??= setTimeout(release, 500)
      // WebKit can stop at the very next segment boundary without a
      // waiting event. Check the reserve again on append, not every frame.
      if (
        this.unbuffered &&
        navigator.vendor === 'Apple Computer, Inc.' &&
        target + 0.14 < this.presentationDuration! &&
        !this.covers(video.buffered, target, target + 0.14)
      ) {
        this.bufferedClock = ready
        return
      }
      this.bufferedClock = undefined
      frame = requestAnimationFrame(release)
    }
    try {
      video.playbackRate = 0
    } catch (error) {
      if (error instanceof DOMException && error.name === 'NotSupportedError') return
      throw error
    }
    this.releaseClock = release
    // A native seek can outlive the refresh deadline. A clock report
    // also covers a missing seeked event when the browser resumes.
    let limit: ReturnType<typeof setTimeout> | undefined = setTimeout(() => {
      this.land()
      if (!video.seeking) return release()
      limit = undefined
      video.addEventListener('timeupdate', ready)
    }, 500)
    video.addEventListener('seeked', ready)
    video.addEventListener('error', release)
    video.addEventListener('pause', release)
    signal.addEventListener('abort', release, { once: true })
  }

  get hdr() {
    return matchMedia('(video-dynamic-range: high), (dynamic-range: high)').matches
  }

  /** Ask a service which servers to prefer. */
  async servers(address: string, stop: AbortSignal) {
    const signal = anySignal([this.signal, stop, AbortSignal.timeout(10_000)])
    const request = { signal, credentials: 'omit', cache: 'no-store' } as const
    const response = await mediaRequest(address, this.policy, request)()
    if (!response.ok) throw new MediaError('Steering request failed.', response.status)
    return concatenate(
      await readBlocks(response, (length) =>
        ResponseBody.resource(STEERING_LIMIT, undefined, undefined, length),
      ),
    )
  }

  surface(axis: number) {
    if (!this.options?.limitToPlayerSize) return 0
    const { clientWidth, clientHeight } = this.video
    return (axis ? clientHeight : clientWidth) * devicePixelRatio
  }

  /** The height at which decoding falls behind, for five minutes after it did. */
  overload() {
    const { video, quality: last } = this
    const at = performance.now()
    const { totalVideoFrames: total, droppedVideoFrames: dropped } = video.getVideoPlaybackQuality()
    const height = video.videoHeight
    const steady = height === last.height && !video.paused && !document.hidden
    if (steady && at - last.at < 4000) return at < this.demanding.until ? this.demanding.height : 0
    // Skipping pictures is normal above normal speed.
    if (steady && video.playbackRate <= 1 && total - last.total > 60)
      if ((dropped - last.dropped) / (total - last.total) > 0.25)
        this.demanding = { height, until: at + 300_000 }
    this.quality = { at, height, total, dropped }
    return at < this.demanding.until ? this.demanding.height : 0
  }

  dateRange(
    start: number,
    duration: number | undefined,
    id: number,
    kind: string,
    attributes: string,
  ) {
    this.events.range(start, duration, id, kind, attributes)
    this.wake()
  }

  /** The manifest announces something. */
  announce(message: EventMessage) {
    this.events.message(message)
    this.wake()
  }

  /** The service says something about the whole stream. */
  about(id: string, language: string, value: string, url: string | undefined, raw: boolean) {
    this.sessionData.push(
      Object.freeze({
        id,
        ...(language && { language }),
        ...(url === undefined ? { value } : { url, format: raw ? 'raw' : 'json' }),
      }),
    )
    this.wake()
  }

  /** What a time server answers, in its body or in the header with the date. */
  async time(address: string, header: boolean, stop: AbortSignal) {
    const response = await mediaRequest(address, this.policy, {
      signal: anySignal([this.signal, stop]),
      method: header ? 'HEAD' : 'GET',
      credentials: 'omit',
      cache: 'no-store',
    })()
    if (!response.ok) throw new MediaError('Clock request failed.', response.status)
    return header ? (response.headers.get('Date') ?? '') : response.text()
  }

  /** Seconds of continuous media from the playhead. */
  private headroom() {
    const { buffered, currentTime } = this.video
    for (let i = 0; i < buffered.length; i++)
      if (buffered.start(i) <= currentTime + 0.1 && currentTime < buffered.end(i))
        return buffered.end(i) - currentTime
    return 0
  }

  private identify(address: string, note: Note): [string, Record<string, string>?] {
    this.speed = note.speed || this.speed
    if (!this.analytics) return [address]
    const { video, starved } = this
    this.starved = false
    return this.analytics.apply(address, note, {
      live: this.text.ready ? !Number.isFinite(this.presentationDuration) : undefined,
      rate: video.playbackRate || 1,
      ahead: this.text.ready ? this.headroom() * 1000 : undefined,
      starting: video.readyState < 3,
      starved,
      throughput: this.speed,
    })
  }

  get tracks() {
    return Array.from(this.catalog.values())
      .flat()
      .map((track) => ({
        ...track,
        pinned: this.preference(track.kind === 'video' ? 0 : 1) === track.index,
      }))
  }

  rendition(
    track: number,
    index: number,
    bandwidth: number,
    label: string,
    language: string,
    description: boolean,
    generated: boolean,
    translated: boolean,
    videoRange: Rendition['videoRange'] | '',
    variantCodecs: string,
    supplementalCodecs: string,
  ) {
    if (index === 0) this.catalog.set(track, [])
    this.catalog.get(track)!.push({
      kind: track === 0 ? 'video' : 'audio',
      index,
      bandwidth,
      label,
      language: language || undefined,
      ...(track === 1 && { description }),
      ...(generated && { machineGenerated: true }),
      ...(translated && { translation: true }),
      ...(videoRange && { videoRange }),
      ...(variantCodecs && { variantCodecs: Object.freeze(variantCodecs.split(',')) }),
      ...(supplementalCodecs && {
        supplementalCodecs: Object.freeze(supplementalCodecs.split(',')),
      }),
      selected: false,
    })
    this.offered()
  }

  private offered() {
    this.revision++
    this.wake()
  }

  subtitle(
    label: string,
    language: string,
    codec: string,
    forced: boolean,
    generated: boolean,
    translated: boolean,
    plan: TextPlan,
  ) {
    if (this.signal.aborted) {
      plan.free?.()
      return
    }
    const index = this.text.tracks.length
    this.text.tracks.push({
      index,
      label: label.trim() || language || 'Subtitle ' + (index + 1),
      language,
      codec,
      forced,
      ...(generated && { machineGenerated: true }),
      ...(translated && { translation: true }),
      ...(plan.instreamId !== undefined && { instreamId: plan.instreamId }),
    })
    this.text.plans.push(plan)
  }

  textChanged() {
    this.text.revision++
    this.wake()
  }

  preference(track: number) {
    return this.preferred.get(track) ?? -1
  }

  selected(track: number, index: number) {
    const choices = this.catalog.get(track)!
    this.catalog.set(
      track,
      choices.map((choice) => ({ ...choice, selected: choice.index === index })),
    )
    this.offered()
    // What the viewer chose before a reconnect still counts.
    if (this.preferred.has(track)) return
    const choice = this.choices.find(track ? 'audio' : 'video', choices)
    this.preferred.set(track, choice ?? -1)
    if (choice === undefined) return
    // The engine is still telling what there is.
    queueMicrotask(() => {
      if (!this.signal.aborted && this.preference(track) === choice) this.chosen(track, choice)
    })
  }

  selectTrack(kind: TrackKind, index: number | null) {
    const track = kind === 'video' ? 0 : kind === 'audio' ? 1 : -1
    const list = this.catalog.get(track)
    if (!list || (index !== null && (!Number.isInteger(index) || !list[index])))
      throw new RangeError('Unknown adaptive track.')
    this.choices.offer(this.tracks)
    this.choices.choose(kind, index)
    if (this.preference(track) === (index ?? -1)) return
    this.preferred.set(track, index ?? -1)
    this.offered()
    this.chosen(track, index)
  }

  has_keys() {
    return this.keys
  }

  supported(mime: string) {
    return mediaSource()!.isTypeSupported(mime)
  }

  /** Start what is on its way again after a change of network. What is loaded
   * stays, and so does the clock. */
  notifyNetworkChange() {
    this.discard()
    const { restartable } = this
    if (this.signal.aborted || !this.video.buffered.length || !restartable.size) return false
    const requests = Array.from(restartable)
    restartable.clear()
    for (const request of requests) request.abort()
    return true
  }

  /** Open just the next public request. Read and validate it only when requested. */
  reserve(address: string, parent?: AbortSignal) {
    const { connection } = navigator as Navigator & { connection?: { saveData?: boolean } }
    if (
      this.reserved ||
      parent?.aborted ||
      this.signal.aborted ||
      this.has_keys() ||
      this.policy ||
      this.analytics ||
      this.distrust ||
      connection?.saveData
    )
      return
    const stop = new AbortController()
    const started = performance.now()
    const signal = anySignal([stop.signal, parent])
    const send = mediaRequest(address, this.policy, {
      signal,
      credentials: 'omit',
    })
    const response = send()
    const timer = setTimeout(() => this.discard(), 500)
    this.reserved = { address, response, stop, started, timer }
    const pending = this.reserved
    signal.addEventListener(
      'abort',
      () => {
        if (this.reserved === pending) this.discard()
      },
      { once: true },
    )
    void response.then(
      () => {
        pending.answered = performance.now()
      },
      () => {},
    )
  }

  discard() {
    if (!this.reserved) return
    const { timer, stop } = this.reserved
    this.reserved = undefined
    clearTimeout(timer)
    stop.abort()
  }

  /** Load a segment, or something else that a mirror can have. */
  mediaResource(
    address: string,
    first: number | undefined,
    limit: number,
    watch: Watch,
    note?: Note,
    sink?: Fragment,
  ) {
    const policy = this.policy
    let mirror: string | undefined
    if (policy?.mirror) {
      const url = mediaURL(address)
      // Never send signed queries or third-party paths to the mirror.
      if (url.origin === policy.origin && !url.search) mirror = policy.mirror + url.pathname
    }
    // A request that carries credentials is never sent twice.
    const handoff =
      !this.has_keys() &&
      (!policy || (policy.credentials === 'omit' && !policy.authorized && !policy.headers.length))
    return this.request(address, first, limit, watch, { note, mirror, handoff, sink })
  }

  /** Start a media fragment whose bytes are appended as they arrive. */
  fragment(
    address: string,
    first: number | undefined,
    limit: number,
    watch: Watch,
    note: Note,
    growing: boolean,
  ) {
    const fragment = new Fragment(
      (track, mime, offset, from) => this.appendArriving(track, mime, offset, from),
      growing,
    )
    fragment.settle(this.mediaResource(address, first, limit, watch, note, fragment))
    return fragment
  }

  private async appendArriving(track: number, mime: string, offset: number, fragment: Fragment) {
    // Managed sound decodes a complete fragment before it is committed.
    if (mime.includes('mp4a') && this.sound) {
      const bytes = await fragment.whole()
      await this.append(track, mime, bytes, offset, false)
      return bytes
    }
    const buffer = this.ready(track, mime, offset)
    const transfer = this.transfers[track]!.signal
    let attempt = fragment.revision
    // The parser holds part of a fragment until its last byte arrives.
    let partial: Beginning | undefined
    let held: Uint8Array<ArrayBuffer> | undefined
    // What is on the screen by now has to stay, so the next attempt goes on from there.
    const pause = () => {
      held = undefined
      if (partial) this.beginnings.set(track, partial)
      partial = undefined
    }
    try {
      for (;;) {
        this.signal.throwIfAborted()
        transfer.throwIfAborted()
        if (attempt !== fragment.revision) {
          attempt = fragment.revision
          pause()
        }
        const blocks = fragment.take()
        if (blocks.length || (held && fragment.complete)) {
          if (held) blocks.unshift(held)
          let next = blocks.length === 1 ? blocks[0]! : concatenate(blocks)
          held = undefined
          const begun = this.beginnings.get(track)
          if (begun && !fragment.complete && next.length < begun.length) {
            held = next
            continue
          }
          if (begun) {
            const rest = this.rest(track, next)
            if (rest !== next) partial = begun
            next = rest
            if (!next.length) continue
          }
          if (!partial) {
            // Events come before the media. WebKit refuses a malformed one,
            // so they have to be complete before the parser sees them.
            if (!fragment.complete && leading(next)) {
              held = next
              continue
            }
            if (!this.has_keys()) EventTimeline.stage(next, offset)?.free()
          }
          partial ??= new Beginning(offset, this.edge(buffer))
          await this.write(buffer, next, transfer)
          partial.add(next)
          continue
        }
        if (fragment.error) throw fragment.error.error
        if (fragment.complete) break
        // A closed connection or a newer seek ends the request, which wakes this.
        await fragment.next()
      }
    } catch (error) {
      if (buffer.updating) await this.wait(buffer, 'updateend').catch(() => {})
      const broken = fragment.error && !transfer.aborted
      pause()
      try {
        // Anything else than a broken download has to start at a fragment boundary.
        if (!broken) this.restart(track)
      } catch {
        // The source closed with the connection.
      }
      throw error
    }
    const bytes = fragment.complete
    const staged = this.has_keys() ? undefined : EventTimeline.stage(bytes, offset)
    if (staged) {
      this.events.commit(staged)
      staged.free()
    }
    return bytes
  }

  /** Load one resource. The engine names it, judges the transfer and plans every
   * retry of its own. */
  async request(
    address: string,
    first: number | undefined,
    limit: number,
    watch: Watch,
    options: MediaRequest = {},
  ) {
    const silence = new Silence(this.policy?.timeoutMs)
    const heard = (block: Uint8Array<ArrayBuffer>) => {
      silence.heard()
      watch.arrived(block.length)
      options.sink?.accept(block)
    }
    try {
      return await following(this.signal, (connection) => {
        const signal = anySignal([connection, watch.signal, silence.signal])
        return this.load(address, first, limit, signal, watch, heard, options)
      })
    } finally {
      silence.rest()
    }
  }

  private async load(
    address: string,
    first: number | undefined,
    limit: number,
    signal: AbortSignal,
    { expect, fresh }: Watch,
    heard: (block: Uint8Array<ArrayBuffer>) => void,
    { note = { object: 'm' }, response: given, mirror, handoff, sink }: MediaRequest,
  ) {
    // A seek back can use what the browser kept. A playlist has to be current.
    const current = note.object === 'm' || note.object === 'k'
    const cache = current ? 'no-store' : fresh || this.distrust ? 'reload' : 'default'
    const [target, headers] = this.identify(address, note)
    const range = first === undefined ? undefined : `bytes=${first}-${first + (limit - 1)}`
    const direct = (stop: AbortSignal) =>
      mediaRequest(
        target,
        this.policy,
        { signal: stop, credentials: 'omit', cache, headers },
        range,
      )
    const copy = () =>
      fetch(mirror!, {
        signal,
        cache,
        credentials: 'omit',
        redirect: 'error',
        referrerPolicy: 'no-referrer',
        headers: range ? { Range: range } : undefined,
      })
    const route = handoff ? new AbortController() : undefined
    let send = direct(route ? anySignal([signal, route.signal]) : signal)
    if (route) this.restartable.add(route)
    if (
      note.object === 'v' &&
      this.reserved &&
      (this.reserved.address !== address ||
        range ||
        given ||
        fresh ||
        this.distrust ||
        this.has_keys())
    )
      this.discard()
    const early = note.object === 'v' ? this.reserved : undefined
    const cancel = () => early?.stop.abort()
    if (early) {
      clearTimeout(early.timer)
      this.reserved = undefined
      signal.addEventListener('abort', cancel, { once: true })
      route?.signal.addEventListener('abort', cancel, { once: true })
      send = () => early.response
    }
    for (let retries = 0; ; retries++) {
      const mirrored = send === copy
      let response: Response | undefined
      try {
        response = (await startOf(given, signal)) ?? (await send())
        const timing = retries ? undefined : early
        expect(response.headers.get('Content-Length'), timing?.started, timing?.answered)
        const pause = retryAfter(response)
        const complete = response.status === (range ? 206 : 200)
        if (route && (!complete || pause !== undefined)) this.restartable.delete(route)
        if (!complete) {
          await response.body?.cancel().catch(() => {})
          const reason = 'Media request failed (HTTP ' + response.status + ').'
          throw new MediaError(reason, response.status, pause)
        }
        const contentRange = response.headers.get('Content-Range')
        const parts = await readBlocks(
          response,
          (length) => ResponseBody.resource(limit, first, contentRange, length),
          heard,
        )
        signal.throwIfAborted()
        // A subtitle segment can consist of nothing but its setup.
        if (!parts.length && note.object !== 'c') throw new Error('Empty media response.')
        // An answer that the page has put together itself has no address.
        const { url } = response
        const from = mediaURL(mirrored || this.policy?.proxy || !url ? address : url).href
        if (mirrored) this.mirroredResources++
        return {
          bytes: parts.length === 1 ? parts[0]! : concatenate(parts),
          url: this.analytics ? withoutData(from) : from,
        }
      } catch (error) {
        sink?.restart()
        signal.throwIfAborted()
        if (response?.headers.has('Retry-After')) throw error
        const lost = error instanceof TypeError || error instanceof MediaError
        const stopped = lost || (error instanceof DOMException && error.name === 'AbortError')
        // A new network gets the same request once more. Then only a mirror can
        // help, and the engine hears about everything else.
        const changed = !retries && route?.signal.aborted && stopped
        if (!changed && (!lost || mirrored || !mirror)) throw error
        const delay = request_delay(error instanceof MediaError ? error.status : undefined, retries)
        if (delay === undefined) throw error
        send = changed ? direct(signal) : copy
        await abortable(new Promise((resolve) => setTimeout(resolve, delay)), signal)
      } finally {
        if (early) {
          signal.removeEventListener('abort', cancel)
          route?.signal.removeEventListener('abort', cancel)
        }
        if (route) this.restartable.delete(route)
      }
    }
  }

  async decrypt(
    bytes: Uint8Array<ArrayBuffer>,
    key: Uint8Array<ArrayBuffer>,
    iv: Uint8Array<ArrayBuffer>,
  ) {
    const secret = await crypto.subtle.importKey('raw', key, 'AES-CBC', false, ['decrypt'])
    return new Uint8Array(await crypto.subtle.decrypt({ name: 'AES-CBC', iv }, secret, bytes))
  }

  async remux(bytes: Uint8Array<ArrayBuffer>, stop: AbortSignal) {
    this.remuxer ??= new Remuxer(this.signal)
    const fragment = await this.remuxer.convert(
      new File([bytes], 'media'),
      anySignal([this.signal, stop]),
    )
    this.sound?.markSelfContained(fragment.bytes)
    return fragment
  }

  replay(start: number, end: number) {
    this.signal.throwIfAborted()
    if (end > start) {
      this.replayRange = { start, end }
      this.source.setLiveSeekableRange?.(start, end)
    } else {
      this.replayRange = undefined
      this.source.clearLiveSeekableRange?.()
    }
    this.wake()
  }

  duration(seconds: number) {
    if (this.replayRange && Number.isFinite(seconds)) {
      this.source.clearLiveSeekableRange?.()
      this.replayRange = undefined
    }
    this.signal.throwIfAborted()
    // Sound can end a little later than its playlist says, and a browser refuses a length
    // below what it has.
    const ends = Array.from(this.buffers.values(), ({ buffer: { buffered } }) =>
      buffered.length ? buffered.end(buffered.length - 1) : 0,
    )
    this.source.duration = Math.max(seconds, ...ends)
    this.presentationDuration = seconds
    this.text.ready = true
    this.describe(!Number.isFinite(seconds))
  }

  prepare(track: number, mime: string) {
    this.signal.throwIfAborted()
    let entry = this.buffers.get(track)
    if (!entry) {
      entry = { buffer: this.source.addSourceBuffer(mime), mime }
      // Appends and eviction can finish while the display loop is paused.
      entry.buffer.addEventListener('updateend', this.wake, { signal: this.signal })
      entry.buffer.addEventListener(
        'bufferedchange',
        (event) => this.dropped((event as BufferedChange).removedRanges),
        { signal: this.signal },
      )
      this.buffers.set(track, entry)
    }
    const { buffer } = entry
    if (mime !== entry.mime) {
      if (typeof buffer.changeType !== 'function' || !this.supported(mime))
        throw new UnsupportedSwitch()
      try {
        buffer.changeType(mime)
      } catch (error) {
        if (error instanceof DOMException && error.name === 'NotSupportedError')
          throw new UnsupportedSwitch()
        throw error
      }
      entry.mime = mime
    }
  }

  discontinuity(track: number) {
    this.signal.throwIfAborted()
    // Reset the parser between appends, retaining buffered media. Otherwise a
    // realigned keyframe can be discarded along with every frame that depends on it.
    this.restart(track, true)
    const { buffer } = this.buffers.get(track)!
    const ranges = buffer.buffered
    return ranges.length ? ranges.end(ranges.length - 1) : undefined
  }

  /** An output that can take media on this clock. */
  private ready(track: number, mime: string, offset: number) {
    const begun = this.beginnings.get(track)
    const other = begun && (begun.offset !== offset || mime !== this.buffers.get(track)!.mime)
    if (begun && (begun.void || other)) this.restart(track)
    this.prepare(track, mime)
    const { buffer } = this.buffers.get(track)!
    if (buffer.timestampOffset !== offset) buffer.timestampOffset = offset
    return buffer
  }

  /** Forget the part of a fragment that the parser of an output holds. */
  private restart(track: number, always = false) {
    const begun = this.beginnings.delete(track)
    if ((begun || always) && this.source.readyState === 'open')
      this.buffers.get(track)!.buffer.abort()
  }

  /** What an output lacks of a fragment. It can have the beginning from a download that
   * broke off. A browser that gets the same pictures twice drops those that it has not
   * shown, up to the next one that needs no other. */
  private rest(track: number, bytes: Uint8Array<ArrayBuffer>) {
    const begun = this.beginnings.get(track)
    if (!begun) return bytes
    if (begun.fits(bytes)) {
      this.beginnings.delete(track)
      return bytes.subarray(begun.length)
    }
    // This is another copy.
    this.restart(track)
    if (!track && this.position() >= begun.from) this.torn = this.edge(this.buffers.get(0)!.buffer)
    return bytes
  }

  /** Whether another copy came for the pictures on the screen since the last call. The
   * browser then has to decode them anew. */
  mended(track: number) {
    if (track || this.torn === undefined) return false
    const { torn } = this
    this.torn = undefined
    return this.edge(this.buffers.get(0)!.buffer) > torn + 0.01
  }

  /** Where the media ends that plays now. */
  private edge({ buffered }: SourceBuffer) {
    const position = this.position()
    for (let i = 0; i < buffered.length; i++)
      if (buffered.start(i) <= position + 0.1 && position <= buffered.end(i) + 0.1)
        return buffered.end(i)
    return -Infinity
  }

  /** Append once the browser has room. A high bitrate can fill its buffer
   * before the usual amount is loaded. */
  private async write(buffer: SourceBuffer, bytes: Uint8Array<ArrayBuffer>, transfer: AbortSignal) {
    for (;;) {
      try {
        buffer.appendBuffer(bytes)
        await this.wait(buffer, 'updateend')
        const { buffered } = buffer
        if (buffered.length) this.filled = Math.max(this.filled, buffered.end(buffered.length - 1))
        this.settle()
        return
      } catch (error) {
        const full = error instanceof DOMException && error.name === 'QuotaExceededError'
        if (full && this.kept) {
          // Start over without the media from before the seek.
          this.crowded = true
          this.relocated()
        }
        if (!full || !this.ahead(buffer)) throw error
      }
      // Removal reaches to the next key frame, so stay well behind.
      const old = this.video.currentTime - 10
      if (buffer.buffered.start(0) < old) {
        buffer.remove(0, old)
        await this.wait(buffer, 'updateend')
      } else await this.wait(this.video, 'timeupdate', 500)
      this.signal.throwIfAborted()
      transfer.throwIfAborted()
    }
  }

  // The first picture of a segment can also start a few frames after the
  // segment does. Chrome shows it early. WebKit waits forever at such a gap.
  private settle() {
    const { video } = this
    if (this.pendingTarget !== undefined) {
      if (this.covers(video.buffered, this.pendingTarget)) {
        this.start = undefined
        this.land()
      }
      return
    }
    this.bufferedClock?.()
    // WebKit can acknowledge a seek into a partial fragment with the next
    // keyframe on screen. It can report future data before the target arrives.
    // Seek once more as soon as the target is buffered.
    const retry =
      this.start !== undefined &&
      video.seeking &&
      video.readyState >= HTMLMediaElement.HAVE_METADATA &&
      (this.unbuffered || video.readyState <= HTMLMediaElement.HAVE_CURRENT_DATA) &&
      navigator.vendor === 'Apple Computer, Inc.'
    if (!retry && video.readyState !== HTMLMediaElement.HAVE_METADATA) return
    const { buffered } = video
    const target = this.start ?? video.currentTime
    for (let i = 0; i < buffered.length; i++) {
      const first = buffered.start(i)
      if (first > target + 0.5 || buffered.end(i) <= target) continue
      if (first > target && video.readyState > HTMLMediaElement.HAVE_METADATA) return
      const seconds = Math.max(first, target)
      if (retry) this.start = undefined
      if (retry || Math.abs(video.currentTime - seconds) > 0.001) video.currentTime = seconds
      return
    }
  }

  // Without media left to play nothing would ever make room.
  private ahead({ buffered }: SourceBuffer) {
    const { currentTime } = this.video
    for (let i = 0; i < buffered.length; i++)
      if (buffered.start(i) <= currentTime + 0.1 && currentTime + 0.5 < buffered.end(i)) return true
    return false
  }

  async append(
    track: number,
    mime: string,
    bytes: Uint8Array<ArrayBuffer>,
    offset: number,
    init: boolean,
    /** Whether the beginning of this media is there already. */
    again = false,
  ) {
    const buffer = this.ready(track, mime, offset)
    const sound = mime.includes('mp4a') ? this.sound : undefined
    const transfer = this.transfers[track]!.signal
    const staged = !init && !this.has_keys() ? EventTimeline.stage(bytes, offset) : undefined
    try {
      if (sound && !init)
        await sound.stage(track, bytes, offset, anySignal([this.signal, transfer]), again)
      this.signal.throwIfAborted()
      transfer.throwIfAborted()
      // A seek can supersede an in-flight append. Wait until MSE is ready
      // to be cleared, but never schedule the superseded fragment's audio.
      await this.write(buffer, this.rest(track, bytes), transfer)
      transfer.throwIfAborted()
      this.signal.throwIfAborted()
      sound?.commit(track, bytes, init)
      if (staged) this.events.commit(staged)
    } catch (error) {
      sound?.rollback()
      throw error
    } finally {
      staged?.free()
    }
  }

  /** What a seek could keep: a track, a start and an end for each stretch. */
  held(stale: ReadonlySet<number>, continuing?: number) {
    // Managed sound can follow an append in place, but not a partial clear.
    if (
      this.crowded ||
      (this.sound && (continuing === undefined || !this.sound.covers(continuing)))
    )
      return new Float64Array()
    const current = Array.from(this.buffers).filter(([track]) => !stale.has(track))
    const ranges = current.flatMap(([track, { buffer }]) =>
      Array.from({ length: buffer.buffered.length }, (_, i) => [
        track,
        buffer.buffered.start(i),
        buffer.buffered.end(i),
      ]),
    )
    return new Float64Array(ranges.flat())
  }

  async keep(start: number, end: number) {
    // Managed sound has a queue of its own that follows one range.
    if (this.sound || this.crowded) {
      this.crowded = false
      return false
    }
    this.kept = true
    this.hole = undefined
    if (start > 0) await this.clear(0, start)
    await this.clear(end, Infinity)
    return true
  }

  /** Let go of everything that one output has. */
  async empty(track: number) {
    this.signal.throwIfAborted()
    const buffer = this.buffers.get(track)?.buffer
    if (track === 1 || this.buffers.size === 1) this.sound?.removeBefore(Infinity)
    if (!buffer?.buffered.length) return
    buffer.remove(0, Infinity)
    await this.wait(buffer, 'updateend')
  }

  async clear(start: number, end: number) {
    this.signal.throwIfAborted()
    if (start === 0 && end === Infinity) {
      this.filled = 0
      this.hole = undefined
      this.kept = this.crowded = false
    }
    this.events.remove(start, end)
    this.sound?.removeBefore(end)
    for (const { buffer } of this.buffers.values()) {
      this.signal.throwIfAborted()
      const { buffered } = buffer
      const last = buffered.length - 1
      if (last < 0 || buffered.start(0) >= end || buffered.end(last) <= start) continue
      buffer.remove(start, end)
      await this.wait(buffer, 'updateend')
    }
  }

  end() {
    for (const track of this.beginnings.keys()) this.restart(track)
    if (this.source.readyState === 'open') this.source.endOfStream()
  }
}
