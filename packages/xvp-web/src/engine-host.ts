import { MediaError, NeedsFFmpeg } from './codecs'
import { Damage, type Fragment, type Watch } from './fragment'
import { Rejection, type MediaOutput, type Source } from './media-source'
import { XvpError, type ErrorCode } from './errors'
import type { AdaptiveOptions, OpenOptions } from './sdk'
import {
  StreamEngine,
  request_overlap,
  type BroadcastText,
  type CaptionTimeline,
  type EventMessage,
  type Media,
} from '../generated/xvp.js'
import { EnginePictures } from './engine-pictures'
import { BroadcastReader, EngineText } from './engine-text'
import { Refusal } from './requests'
import { anySignal } from './signals'

type Bytes = Uint8Array<ArrayBuffer>

/** What the engine reads itself: a manifest, a playlist, an index inside a
 * file, subtitles, a clock that is in the body or in the headers, or which
 * servers to prefer. */
type Reading = 'm' | 'p' | 'x' | 'c' | 't' | 'h' | 'r'

/** Milliseconds since a request, and how many of them it had no answer. */
type Took = [all: number, wait: number]
type Writing = { fragment: Fragment; start: number; end: number; target?: number }
/** A manifest or a piece of media, and how long it was on its way. */
type Part = { bytes: Bytes; url: string; took: Took }
/** What is here before the engine asks for it. */
export type Parts = Map<string, Part>

export const key = ([address, first, limit]: Source) => JSON.stringify([address, first, limit])

// A manifest that is larger than this is an attack or a mistake.
const TEXT_LIMIT = 16 * 1024 * 1024
/** How often a running download is judged, in milliseconds. */
const JUDGE = 250
/** Browsers play on across a shorter hole, in seconds. */
const HOLE = 0.1
/** How far from the end of its media a browser can stop, in seconds. */
const SHORT = 0.25

const is = (error: unknown, name: string) => error instanceof DOMException && error.name === name

/**
 * Carries out what the streaming engine decides. It downloads, keeps and
 * appends media, and reports what happened. It decides nothing about the stream.
 */
export class EngineHost {
  private readonly engine = new StreamEngine(this)
  private readonly loads = new Map<number, AbortController>()
  private readonly media = new Map<number, Bytes>()
  /** The key and the start vector of downloads that are encrypted. */
  private readonly locks = new Map<number, [number, Bytes]>()
  /** How long a silent server may take for a download, in milliseconds. */
  private readonly limits = new Map<number, number>()
  /** Downloads that no cache may answer. */
  private readonly doubted = new Set<number>()
  /** Segments that the output can take while they arrive. */
  protected readonly arriving = new Map<number, Fragment>()
  private timer?: ReturnType<typeof setTimeout>
  /** Work on each output, in order. */
  private readonly queues: Promise<void>[] = []
  /** Work from before the last flush is void. */
  private era = 0
  /** The same for one output, after its media was replaced. */
  private readonly turns = [0, 0]
  /** The setup and the clock that each output has now. */
  private readonly setups: (number | undefined)[] = []
  private readonly shifts: (number | undefined)[] = []
  private readonly ended = new Set<number>()
  /** Where the setups and segments come from that an output has yet to take. */
  private readonly sources = new Map<number, Source>()
  /** Segments that an output took before their end. */
  private readonly given = new Set<number>()
  private readonly writing = new Set<Writing>()
  /** The subtitles that the viewer has open. */
  private readonly readers: EngineText[] = []
  /** Pictures for the timeline. */
  private readonly pictures: EnginePictures
  /** Where the engine moved the playhead to. */
  private moved?: number
  /** The target of a seek while the browser waits for media. */
  private pending?: number
  /** Whether the output has yet to go where the engine sent it. */
  private flushing = false
  /** The outputs that still have media that has to go. */
  private readonly stale = new Set<number>()
  /** What the application did not allow. */
  private refusal?: Error
  /** The outputs that got a segment which XVP converted. */
  private readonly converted = new Set<number>()
  /** The first segment for an output since then that only FFmpeg converts. */
  private readonly missing = new Map<number, { segment: string; reason: NeedsFFmpeg }>()
  /** The answer to a request for the manifest that the page has made itself. */
  private response: OpenOptions['response']
  private parts?: Parts
  /** What the engine was last told about the viewer and the screen. */
  private told = ''
  protected settle!: (error: unknown) => void
  private readonly over: Promise<never>

  constructor(
    private readonly output: MediaOutput,
    private readonly video: HTMLVideoElement,
    private readonly options: AdaptiveOptions = {},
    private readonly alternatives = false,
  ) {
    this.over = new Promise<never>((_, reject) => (this.settle = reject))
    this.over.catch(() => {})
    const { signal } = output
    output.pictures = this.pictures = new EnginePictures(this.engine, signal)
    const on = (name: string, listener: () => void) =>
      video.addEventListener(name, listener, { signal })
    const report = () => {
      this.prefer()
      if (!this.flushing) this.engine.position(output.position())
    }
    on('timeupdate', report)
    if (
      navigator.vendor === 'Apple Computer, Inc.' &&
      typeof video.requestVideoFrameCallback === 'function'
    )
      this.observePictures()
    on('playing', report)
    // What the engine did not want by now, it does not want.
    on('playing', () => (this.parts = undefined))
    on('seeking', () => {
      if (this.covered(video.currentTime)) report()
    })
    on('seeked', () => (this.moved = this.pending = undefined))
    on('waiting', () => {
      report()
      // A queued wait can arrive after the seek and discard both retained ranges.
      if (this.flushing) return
      if (video.seeking || video.readyState === HTMLMediaElement.HAVE_ENOUGH_DATA) {
        if (this.covered(video.currentTime)) return
      }
      this.engine.starved(this.beyond())
    })
    on('play', () => this.engine.play(true))
    on('pause', () => this.engine.play(false))
    // The default is what the viewer chose. The other one also catches up with a stream.
    on('ratechange', () => this.engine.rate(video.defaultPlaybackRate))
    output.chosen = (track, index) => {
      report()
      this.engine.select(track, index ?? undefined)
    }
    output.continues = (target) => {
      if (this.flushing || this.pending !== undefined) return false
      const held = output.held(this.stale, target)
      // A later segment can be downloading while this one waits to append.
      const part = Array.from(this.writing).find(
        ({ start, end }) => start <= target && target < end,
      )
      const finishing = part?.fragment.complete ? part : undefined
      if (!this.engine.continues(target, held, finishing?.start, finishing?.end)) return false
      if (part) part.target = target
      return true
    }
    output.relocated = () => {
      const { currentTime } = video
      if (this.moved !== undefined && Math.abs(currentTime - this.moved) < 0.01) return
      if (video.seeking && output.continues(currentTime)) return
      this.seek(currentTime, video.seeking ? this.pending : undefined)
    }
    signal.addEventListener(
      'abort',
      () => {
        clearTimeout(this.timer)
        this.engine.free()
        this.settle(signal.reason)
      },
      { once: true },
    )
  }

  /** Play a manifest until the connection closes. Rejects if it cannot go on.
   * Nothing that is avoided is loaded. */
  play(
    address: string,
    start?: number,
    avoided: readonly Source[] = [],
    response?: OpenOptions['response'],
    parts?: Parts,
  ) {
    this.response = response
    this.parts = parts
    this.prefer()
    for (const source of avoided) this.engine.avoid(...source)
    this.engine.rate(this.video.defaultPlaybackRate)
    if (!this.video.paused) this.engine.play(true)
    if (start !== undefined) this.seek(start)
    this.engine.open(address, Date.now())
    return this.over
  }

  private seek(to: number, pending?: number) {
    this.engine.seek(to, this.output.held(this.stale), pending)
    if (!this.flushing && pending !== undefined) this.pending = to
  }

  private covered(time: number, through = time) {
    const { buffered } = this.video
    for (let i = 0; i < buffered.length; i++)
      if (buffered.start(i) <= time && through < buffered.end(i)) return true
    return false
  }

  // WebKit can play sound to the end of a buffered movie on a frozen picture.
  // Check a pending presentation against the decoder counter before moving.
  private observePictures() {
    const { video, engine, output } = this
    const { signal } = output
    let pending: number | undefined
    let previous = -1
    const reset = () => {
      previous = -1
      if (pending !== undefined) video.cancelVideoFrameCallback(pending)
      pending = undefined
      if (!signal.aborted) engine.frozen(0, 0)
    }
    for (const event of ['seeking', 'pause', 'waiting'])
      video.addEventListener(event, reset, { signal })
    document.addEventListener('visibilitychange', reset, { signal })
    signal.addEventListener('abort', reset, { once: true })
    let sampled = -Infinity
    const sample = (now: number) => {
      if (signal.aborted) return
      sampled = now
      if (
        this.flushing ||
        video.paused ||
        video.seeking ||
        video.ended ||
        document.hidden ||
        video.playbackRate !== 1 ||
        !video.videoWidth ||
        !Number.isFinite(output.presentationDuration) ||
        output.has_keys() ||
        video.readyState < HTMLMediaElement.HAVE_FUTURE_DATA
      )
        return reset()
      const at = video.currentTime
      const { totalVideoFrames } = video.getVideoPlaybackQuality()
      if (previous !== totalVideoFrames) {
        previous = totalVideoFrames
        engine.frozen(now, at, totalVideoFrames)
        return
      }
      if (pending === undefined) {
        pending = video.requestVideoFrameCallback(() => {
          pending = undefined
        })
        return
      }
      if (
        this.covered(at, at + 0.2) &&
        video.getClientRects().length &&
        engine.frozen(now, at, totalVideoFrames)
      ) {
        reset()
        // The position is already buffered. Preserve the running rate.
        video.currentTime = at
      }
    }
    video.addEventListener('timeupdate', () => sample(performance.now()), { signal })
    // When the clock itself stops there are no time updates. Use the
    // existing player tick only when an expected report did not arrive.
    output.checkPictures = () => {
      const now = performance.now()
      if (now - sampled >= 300) sample(now)
    }
  }

  /** Where media starts again after the hole at the playhead, if it is there. */
  private beyond(): number | undefined {
    const { buffered } = this.video
    const at = this.output.position()
    for (let i = 0; i < buffered.length; i++) {
      // Browsers can stop some pictures short of the end of a range.
      if (buffered.start(i) <= at && at + SHORT < buffered.end(i)) return undefined
      if (buffered.start(i) > at) return buffered.start(i)
    }
    return undefined
  }

  private prefer() {
    const { output, options } = this
    const wishes = [
      options.maxVideoBitrate,
      options.audioLanguage ?? '',
      options.audioDescription,
      output.hdr,
      Math.round(output.surface(0)),
      Math.round(output.surface(1)),
      output.overload(),
      output.has_keys(),
      this.alternatives,
      options.historySeconds,
      options.liveTargetSeconds,
    ] as const
    const text = JSON.stringify(wishes)
    if (text === this.told) return
    this.told = text
    this.engine.prefer(...wishes)
  }

  // Everything below is called by the engine.

  now() {
    return performance.now()
  }

  supported(mime: string) {
    return this.output.supported(mime)
  }

  wake(delay?: number) {
    clearTimeout(this.timer)
    if (delay !== undefined) this.timer = setTimeout(() => this.engine.tick(), delay)
  }

  /** Take a part that is here already, or load it. The engine learns how fast the network is
   * from the time that it took back then. */
  protected async part(
    source: Source,
    load: () => Promise<{ bytes: Bytes; url: string }>,
    took: () => Took,
  ): Promise<Part> {
    const known = this.parts?.get(key(source))
    if (!known) return { ...(await load()), took: took() }
    this.parts!.delete(key(source))
    return known
  }

  read(id: number, kind: Reading, address: string, first: number | undefined, limit: number) {
    void this.attempt(id, async (watch, took) => {
      const { output } = this
      if (kind === 'h' || kind === 't') {
        const text = await this.output.time(address, kind === 'h', watch.signal)
        return () => this.engine.body(id, new TextEncoder().encode(text), address)
      }
      if (kind === 'r') {
        const bytes = await this.output.servers(address, watch.signal)
        return () => this.engine.body(id, bytes, address)
      }
      if (kind === 'x') {
        const load = () => output.mediaResource(address, first, limit, watch)
        const { bytes } = await this.part([address, first, limit], load, took)
        return () => this.engine.body(id, bytes, address)
      }
      if (kind === 'c') {
        const note = { object: 'c' }
        const { bytes } = await this.output.request(address, first, limit, watch, { note })
        return () => this.engine.body(id, bytes, address)
      }
      const { response } = this
      this.response = undefined
      const load = () => output.request(address, undefined, TEXT_LIMIT, watch, { response })
      const { bytes, url } = await this.part([address, undefined, TEXT_LIMIT], load, took)
      return () => this.engine.body(id, bytes, url)
    })
  }

  hurry(id: number, patience: number) {
    this.limits.set(id, patience)
  }

  doubt(id: number) {
    this.doubted.add(id)
  }

  lock(id: number, secret: number, iv: Bytes) {
    this.locks.set(id, [secret, iv.slice()])
  }

  load(
    id: number,
    kind: 'i' | 's' | 'k' | 'g',
    address: string,
    first: number | undefined,
    limit: number,
    media: Media,
  ) {
    const { track, bitrate, seconds, top, speed, progressive, growing } = media
    media.free()
    const lock = this.locks.get(id)
    this.locks.delete(id)
    if (kind === 'k')
      return void this.attempt(id, async (watch, took) => {
        const note = { object: 'k' }
        const load = () => this.output.request(address, undefined, 16, watch, { note })
        const part = await this.part([address, undefined, 16], load, took)
        return () => this.engine.stored(id, part.bytes, ...part.took)
      })
    if (kind === 'g')
      return void this.attempt(id, async (watch, took) => {
        const note = { object: 'o' }
        const { bytes } = await this.output.request(address, first, limit, watch, { note })
        return () => this.engine.stored(id, bytes, ...took())
      })
    const source: Source = [address, first, limit]
    this.sources.set(id, source)
    const object = kind === 'i' ? 'i' : track ? 'a' : 'v'
    const note = { object, bitrate, seconds, top, speed }
    const arriving = progressive && !this.output.has_keys() && !this.parts?.has(key(source))
    void this.attempt(
      id,
      async (watch, took) => {
        if (arriving) {
          const fragment = this.output.fragment(address, first, limit, watch, note, growing)
          this.arriving.set(id, fragment)
          const start = (bytes: Bytes) => {
            if (!fragment.complete && !watch.signal.aborted) this.engine.started(id, bytes)
          }
          fragment.head().then(start, () => {})
          try {
            const load = async () => ({ bytes: await fragment.whole(), url: address })
            const pieces = (): Took =>
              fragment.elapsed === undefined ? took() : [fragment.elapsed, 0]
            const part = await this.part(source, load, pieces)
            return () => this.engine.stored(id, part.bytes, ...part.took)
          } finally {
            this.arriving.delete(id)
          }
        }
        const load = () => this.output.mediaResource(address, first, limit, watch, note)
        const part = await this.part(source, load, took)
        let { bytes } = part
        if (lock) bytes = await this.output.decrypt(bytes, this.media.get(lock[0])!, lock[1])
        let origin: number | undefined
        if (kind === 's' && bytes[0] === 0x47) {
          // Half a packet at the end means that more of them are missing.
          const rest = bytes.length % 188
          if (rest && bytes[bytes.length - rest] === 0x47)
            throw new Damage('A media segment is incomplete.')
          const converted = await this.output.remux(bytes, watch.signal).catch((cause) => {
            watch.signal.throwIfAborted()
            if (cause instanceof NeedsFFmpeg) this.lack(track, address + '#' + first, cause)
            // All of it is here, so this is about what it says.
            throw new Damage('A media segment cannot be read.', { cause })
          })
          this.converted.add(track)
          this.missing.delete(track)
          bytes = converted.bytes
          origin = converted.origin
        }
        return () => this.engine.stored(id, bytes, ...part.took, origin)
      },
      arriving && !track && !growing && first === undefined,
    )
  }

  /** Without FFmpeg a damaged segment looks like one that only FFmpeg reads. The
   * engine can do without one, so only a second one tells what the stream is. */
  private lack(track: number, segment: string, reason: NeedsFFmpeg) {
    const before = this.missing.get(track)
    if (!before) this.missing.set(track, { segment, reason })
    else if (before.segment !== segment && !this.converted.has(track)) this.settle(reason)
  }

  /** Do one attempt and report how it went, unless the engine lost interest. */
  private async attempt(
    id: number,
    task: (watch: Watch, took: () => Took) => Promise<() => void>,
    video = false,
  ) {
    const stop = new AbortController()
    this.loads.set(id, stop)
    let started = performance.now()
    let answered = started
    const took = (): Took => [performance.now() - started, answered - started]
    let total = 0
    let received = 0
    let reserved = false
    let lead: number | undefined
    const limit = this.limits.get(id) ?? Infinity
    this.limits.delete(id)
    const silence = new AbortController()
    const watch: Watch = {
      fresh: this.doubted.delete(id),
      signal: anySignal([stop.signal, silence.signal]),
      expect: (length, opened, headers) => {
        started = opened ?? started
        answered = headers ?? performance.now()
        total = Number(length ?? 0)
        received = 0
        lead = undefined
      },
      arrived: (count) => {
        received += count
        if (
          !video ||
          received >= total ||
          received * 2 < total ||
          stop.signal.aborted ||
          this.output.signal.aborted
        )
          return
        // Sample once halfway through. The periodic progress tick can miss the whole tail.
        lead ??= request_overlap(received, total, ...took(), true)
        if (total - received > lead) return
        video = false
        const next = this.engine.successor(id, this.output.position())
        if (next) {
          this.output.reserve(next, stop.signal)
          reserved = true
        }
      },
    }
    const timer = setInterval(() => {
      if (received && total > received && !stop.signal.aborted)
        this.engine.progress(id, received, total, ...took())
      if (!received && took()[0] > limit)
        silence.abort(new DOMException('The server is silent.', 'TimeoutError'))
    }, JUDGE)
    const rest = () => clearInterval(timer)
    this.output.signal.addEventListener('abort', rest, { once: true })
    let report: () => void
    try {
      report = await task(watch, took)
    } catch (error) {
      if (reserved && !stop.signal.aborted) this.output.discard()
      const answer = error instanceof MediaError ? error : undefined
      report = () => {
        this.given.delete(id)
        if (error instanceof Refusal) {
          this.refusal = error
          this.engine.refused(id)
        } else if (error instanceof Damage || is(error, 'OperationError')) {
          // What does not decrypt is not what was asked for.
          this.engine.damaged(id)
        } else {
          this.engine.failed(id, answer?.status, answer?.retryAfter, is(error, 'TimeoutError'))
        }
      }
    } finally {
      rest()
      this.output.signal.removeEventListener('abort', rest)
    }
    if (stop.signal.aborted || this.output.signal.aborted) return
    this.loads.delete(id)
    report()
  }

  store(id: number, bytes: Bytes) {
    // The output has this one already.
    if (!this.given.delete(id)) this.media.set(id, bytes)
  }

  cancel(id: number) {
    this.loads.get(id)?.abort()
    this.loads.delete(id)
    this.media.delete(id)
    this.sources.delete(id)
    this.given.delete(id)
  }

  rendition(...quality: Parameters<MediaOutput['rendition']>) {
    this.output.rendition(...quality)
  }

  subtitle(
    label: string,
    language: string,
    codec: string,
    forced: boolean,
    generated: boolean,
    translated: boolean,
    inside?: BroadcastText,
  ) {
    const { text, signal } = this.output
    const index = text.tracks.length
    const plan = inside
      ? {
          instreamId: inside.instream_id(),
          open: () => new BroadcastReader(inside, text),
          free: () => inside.free(),
        }
      : {
          open: (delay: number, second: boolean) => {
            const reader = new EngineText(this.engine, signal, index, second)
            this.readers[Number(second)] = reader
            reader.delay(delay)
            return reader
          },
        }
    this.output.subtitle(label, language, codec, forced, generated, translated, plan)
  }

  cues(second: boolean, from: number, until: number, cues?: CaptionTimeline) {
    const reader = this.readers[Number(second)]
    if (reader) reader.take(from, until, cues)
    else cues?.free()
    this.output.textChanged()
  }

  captioned() {
    this.output.textChanged()
  }

  selected(track: number, index: number) {
    this.output.selected(track, index)
  }

  // Media Source wants every output before the first header. A playlist does not
  // always name its formats, so start with common ones.
  outputs(video?: string, audio?: string) {
    if (this.queues.length) return
    const formats = [
      video === '' ? 'video/mp4; codecs="avc1.42E01E"' : video,
      audio === '' ? 'audio/mp4; codecs="mp4a.40.2"' : audio,
    ]
    const both = video !== undefined && audio !== undefined
    const ready = Promise.resolve(this.output.opened()).then(() => {
      if (both) formats.forEach((mime, track) => this.output.prepare(track, mime!))
    })
    formats.forEach((mime, track) => {
      if (mime !== undefined) this.queues[track] = this.guard(ready, () => true)
    })
  }

  timeline(start: number, end: number, live: boolean, distance: number) {
    this.output.distance = distance
    this.together(() => {
      const { output } = this
      const length = live ? Infinity : end
      if (output.presentationDuration !== length) output.duration(length)
      if (live) output.replay(start, end)
    })
  }

  release(until: number) {
    this.together(() => this.output.clear(0, until))
  }

  date(zero?: number) {
    this.output.wall = zero
  }

  mark(
    start: number,
    length: number | undefined,
    number: number,
    kind: string,
    attributes: string,
  ) {
    // A flush forgets the marks, so it has to be over.
    this.together(() => this.output.dateRange(start, length, number, kind, attributes))
  }

  announce(message: EventMessage) {
    this.together(() => this.output.announce(message))
  }

  about(...data: Parameters<MediaOutput['about']>) {
    this.output.about(...data)
  }

  licence(data: Uint8Array<ArrayBuffer>) {
    // The engine only lends its memory, and the keys can take a while.
    this.output.licence(data.slice())
  }

  cell(media: number, column: number, row: number, columns: number, rows: number) {
    const bytes = this.media.get(media)!
    this.pictures.found({ media, bytes, column, row, columns, rows })
  }

  frame(setup: number | undefined, media: number, at: number) {
    const bytes = this.media.get(media)!
    const header = setup === undefined ? undefined : this.media.get(setup)
    this.pictures.found({ media, bytes, setup: header, at })
  }

  blank() {
    this.pictures.found()
  }

  give(
    track: number,
    mime: string,
    setup: number | undefined,
    media: number,
    shift: number,
    skip: number,
    again: boolean,
    start: number,
    end: number,
  ) {
    const bytes = this.media.get(media)?.subarray(skip)
    this.media.delete(media)
    const fragment = this.arriving.get(media)
    if (!bytes) this.given.add(media)
    const header = setup === undefined ? undefined : this.media.get(setup)
    const source = this.sources.get(media)
    this.sources.delete(media)
    const part: Writing | undefined =
      !track && fragment && !bytes ? { fragment, start, end } : undefined
    if (part) this.writing.add(part)
    this.enqueue(track, async () => {
      // Media on another clock starts anew. Otherwise the browser takes it for a
      // broken continuation of what came before.
      if (this.shifts[track] !== undefined && this.shifts[track] !== shift)
        this.output.discontinuity(track)
      this.shifts[track] = shift
      let refused = setup === undefined ? undefined : this.sources.get(setup)
      let target: number | undefined
      try {
        if (header && this.setups[track] !== setup)
          await this.output.append(track, mime, header, shift, true)
        this.setups[track] = setup
        refused = source
        if (bytes) await this.output.append(track, mime, bytes, shift, false, again)
        else {
          await fragment!.finish(track, mime, shift)
          if (part && this.writing.has(part)) target = part.target
        }
        this.output.begun[track] ??= source
        if (this.output.mended(track)) this.skip(this.output.position())
      } catch (error) {
        // The engine hears about a failed download by itself.
        if (fragment?.error) return
        if (error instanceof Rejection) error.source = refused
        throw error
      } finally {
        if (part) this.writing.delete(part)
      }
      // The listed end can be later than the last actual picture.
      if (
        target !== undefined &&
        !this.output.signal.aborted &&
        this.video.seeking &&
        this.video.currentTime === target &&
        !this.covered(target)
      )
        return this.seek(target)
      // The playhead can wait where nothing will come.
      if (this.video.readyState >= HTMLMediaElement.HAVE_FUTURE_DATA) return
      const next = this.beyond()
      if (next !== undefined && next > this.output.position() + HOLE) this.engine.starved(next)
    })
  }

  finish(track: number) {
    this.enqueue(track, async () => {
      this.ended.add(track)
      if (this.queues.every((_, other) => this.ended.has(other))) this.output.end()
    })
  }

  flush(to: number, from?: number, until?: number) {
    this.writing.clear()
    const era = ++this.era
    const { video } = this
    const [at, since] = [video.currentTime, performance.now()]
    this.flushing = true
    this.pending = undefined
    this.ended.clear()
    this.output.interrupt()
    const keeps = from !== undefined && until !== undefined
    if (!keeps) this.queues.forEach((_, track) => this.stale.add(track))
    this.together(async () => {
      const kept = keeps && (await this.output.keep(from, until))
      if (kept) for (const track of this.stale) await this.output.empty(track)
      else await this.output.clear(0, Infinity)
      if (era !== this.era) return
      this.stale.clear()
      this.flushing = false
      // The engine counts on what is gone now.
      if (keeps && !kept) return this.seek(to)
      // The viewer can go somewhere else meanwhile. A browser reports that later,
      // so tell it from playback, which moves on only as fast as time.
      const moved = video.currentTime - at
      const played = ((performance.now() - since) / 1000) * video.playbackRate
      if (moved < -0.01 || moved > played + 0.1) return this.seek(video.currentTime)
      if (kept && video.seeking) this.pending = to
      if (Math.abs(this.output.position() - to) < 0.001) return
      this.moved = to
      this.output.startAt(to)
    })
  }

  replace(track: number) {
    if (!track) this.writing.clear()
    this.pending = undefined
    this.turns[track]!++
    this.stale.add(track)
    this.ended.delete(track)
    this.output.interrupt(track)
    this.enqueue(track, async () => {
      await this.output.empty(track)
      this.stale.delete(track)
    })
  }

  skip(to: number) {
    this.pending = undefined
    this.moved = to
    this.output.startAt(to)
  }

  fail(code: ErrorCode, message: string, status?: number, retryAfter?: number, refused?: boolean) {
    const [missing] = this.missing.values()
    if (missing && code === 'media') return this.settle(missing.reason)
    const reason = (refused && this.refusal?.message) || message
    this.settle(new XvpError(code, reason, { status, retryAfter, cause: this.refusal }))
  }

  protected enqueue(track: number, task: () => Promise<void>) {
    const { era } = this
    const turn = this.turns[track]
    const current = () => era === this.era && turn === this.turns[track]
    const done = this.queues[track]!.then(async () => {
      if (current()) await task()
    })
    this.queues[track] = this.guard(done, current)
  }

  /** Work on all outputs at once. */
  protected together(task: () => void | Promise<void>) {
    const { era } = this
    const current = () => era === this.era
    const done = Promise.all(this.queues).then(async () => {
      if (current()) await task()
    })
    const settled = this.guard(done, current)
    this.queues.forEach((_, track) => (this.queues[track] = settled))
  }

  /** An output that refuses media ends the session, unless a seek did it. */
  private guard(work: Promise<void>, current: () => boolean) {
    return work.catch((error) => {
      // Media that one output refused also stops the others. The player hears about
      // it from the video element, and from the output that has the culprit.
      if (this.video.error && !(error instanceof Rejection)) return
      if (current() && !this.output.signal.aborted) this.settle(error)
    })
  }
}
