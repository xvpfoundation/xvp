import type {
  XvpPlayer,
  ControlBindings,
  Playback,
  BufferedRange,
  InterstitialBreak,
  TimedMetadata,
  DrmOptions,
  RequestOptions,
  Download,
  PlaybackSource,
  FileInfo,
  TrackKind,
  ListenerOptions,
  OpenOptions,
  GatewaySource,
  PlayerEvents,
  PlayerOutput,
  PlayerTracks,
  State,
  SubscribeOptions,
} from './sdk'
import { gatewayFeed, resolveFeed } from './gateway'
import { Navigation } from './navigation'
import { Synchronization } from './sync'
import { AudioRoute } from './audio-route'
import { Quality } from './quality'
import { SectionRepeat } from './repeat'
import { awaitRelease, Shutdown } from './shutdown'
import { PictureControls } from './picture-controls'
import { SoundControls } from './sound-controls'
import { SubtitleControls } from './subtitle-controls'
import { SystemControls } from './system-controls'
import { castFile } from './cast'
import { StoredDownload } from './downloads'
import { Queue, adaptivePolicy, browserFile, placed, streamEndpoints, type Item } from './queue'
import { bindInputs } from './inputs'
import { Shortcut } from '../generated/xvp.js'
import { holdCodecs } from './codecs'
import { Ahead, SOON } from './ahead'
import { Awake } from './awake'
import { drawPicture } from './preview'
import { Display, encodePicture, paintFrame, type Refresh } from './display'
import { Elements, NEEDS_GESTURE } from './elements'
import { FloatingWindow, type Floor } from './floating'
import { hasPresentationModes } from './presentation'
import { Captions } from './captions'
import { fileInfo, formatLine } from './file-info'
import { inspect, type Media } from './media'
import { Player } from './player'
import { Interstitials } from './interstitials'
import { StreamPlayer } from './streams'
import { playbackSource, resolveFile, type Source as FileSource } from './source'
import { customized, mediaRequest, requestPolicy, type RequestPolicy } from './requests'
import { protocolFor, readPlaylist } from './playlist'
import { XvpError, playbackError } from './errors'
import { Events } from './events'
import { anySignal } from './signals'

type Listener = (playback: Playback) => void
/** When a subscriber is due again, and the state it knows. */
type Subscription = { interval: number; due: number; state?: State }

// Often enough for the edge of a live stream and for the clock of the system.
const LOOK = 250
// A timer for less would not be better than the next refresh of the display.
const FRAME = 16

type Source = PlaybackSource | Download | MediaStream | GatewaySource
function isStream(source: Source): source is MediaStream {
  return typeof MediaStream !== 'undefined' && source instanceof MediaStream
}
function isFeed(source: Source): source is GatewaySource {
  return typeof source === 'object' && source !== null && 'gateway' in source
}

const paused = () => new DOMException('Playback was paused.', 'AbortError')

/** Refuse settings that would change nothing. */
function only(what: string, options: OpenOptions) {
  const given = Object.entries(options).filter(([, value]) => value !== undefined)
  const name = given.map(([key]) => key).find((key) => key !== 'signal')
  if (name) throw new TypeError(`${what} does not take the ${name} setting.`)
}

/** The picture of a file at this time, no wider and no higher than the size. */
async function drawThumbnail(
  source: FileSource,
  media: Media,
  seconds: number,
  maxSize: number,
  signal: AbortSignal,
) {
  const canvas = document.createElement('canvas')
  const context = canvas.getContext('2d')
  if (!context) throw new Error('Canvas is unavailable.')
  await drawPicture(source, media, seconds, signal, (frame) =>
    paintFrame(context, frame, media.geometry, maxSize),
  )
  return canvas
}

export class Session implements XvpPlayer, Floor {
  private bindings?: AbortController
  bindControls(surface: HTMLElement, config: ControlBindings) {
    this.assertOpen()
    const next = bindInputs(surface, config, this.level, (controls, action, repeat) => {
      const player = this.active
      if (!player?.ready || this.ready || this.switching || player.state === 'error') return false
      // Keep held Space from scrolling after the first toggle.
      if (repeat && (action === 'toggle' || action === 'mute')) return true
      if (action === 'mute') {
        this.muted = !this.muted
        return true
      }
      controls.set_volume(this.level)
      const locked =
        (player instanceof StreamPlayer && player.peer) ||
        (player.live && !(player instanceof StreamPlayer && player.liveWindow))
      switch (controls.action(action, repeat, player.position, locked)) {
        case Shortcut.Toggle:
          if (player.playing) this.pause()
          else this.play()
          return true
        case Shortcut.Volume:
          this.muted = false
          this.volume = controls.volume()
          return true
        case Shortcut.Seek:
          this.seek(controls.target())
          return true
        default:
          return false
      }
    })
    this.bindings?.abort()
    this.bindings = next
    return () => next.abort()
  }

  private interstitials?: Interstitials
  private readonly quality = new Quality(() => {
    const { active, stream } = this
    return active && { dropped: active.dropped, bandwidth: stream?.bandwidth }
  })
  private readonly route = new AudioRoute(() => {
    this.pause()
    this.wake()
  })
  readonly sync = new Synchronization(
    () => {
      const current = this.files
      if (
        this.disposed ||
        this.ready ||
        this.switching ||
        this.active !== current ||
        !current.ready ||
        current.live ||
        current.reversing ||
        this.repeat.enabled ||
        current.state === 'error' ||
        !Number.isFinite(current.duration) ||
        current.duration <= 0
      )
        return undefined
      return {
        duration: current.duration,
        position: Math.min(current.duration, current.position),
        rate: this.rate,
        playing: current.playing,
        stable: ['playing', 'paused', 'ended'].includes(current.state),
      }
    },
    (playing, rate, target) => {
      if (rate !== this.rate) this.applyRate(rate)
      if (target !== undefined) {
        const start = playing ? performance.now() : undefined
        this.move(target)
        this.files.synchronize(start)
      }
      if (playing !== this.files.playing) {
        if (playing) this.start()
        else this.hold()
      }
    },
    () => this.files.synchronize(),
  )
  readonly navigation = new Navigation(
    () => {
      this.assertOpen()
      const current = this.active
      if (
        this.ready ||
        this.switching ||
        !current?.ready ||
        current.live ||
        !Number.isFinite(current.duration) ||
        current.duration <= 0 ||
        !['playing', 'paused', 'ended'].includes(current.state)
      )
        throw new Error('Wait for a finite title to be ready.')
      const duration =
        current instanceof StreamPlayer ? current.navigationDuration : current.duration
      return { duration, position: Math.min(duration, current.position), state: current.state }
    },
    (time) => this.seek(time),
    () => this.wake(),
  )
  /** What requests of the current source may do. */
  private policy?: RequestPolicy
  /** Whether playback starts once the source is open. */
  private resumeOnOpen = false
  /** Whether it has played, and nobody has paused since. Whoever goes back from the end then
   * goes on watching. */
  private watching = false
  /** The request that opens a source, until that has worked or failed. */
  private pending?: AbortController
  private switching?: { seconds: number }
  /** The file on the managed output, and the one last handed to the browser. */
  private managed?: Item
  private delegated?: Item
  /** While Safari owns the movie, the file reader stays paused at the handoff. */
  private movie?: StreamPlayer
  // A seek requested while the source was still opening.
  private awaited?: number
  readonly tracks: PlayerTracks
  readonly subtitles: SubtitleControls
  readonly sound: SoundControls
  readonly picture: PictureControls
  readonly output: PlayerOutput = {
    useManaged: () => this.useManaged(),
    useBrowser: (source) => this.useBrowser(source),
    setCastDiscovery: async (enabled) => {
      if (typeof enabled !== 'boolean') throw new TypeError('Expected a discovery preference.')
      await this.cast.discover(enabled)
    },
    promptCast: async () => this.cast.prompt(),
  }
  readonly queue = new Queue(
    async (item, play) => {
      this.assertOpen()
      const entry = { ...placed(item), ready: this.ahead.take(item) }
      // A floating window stays open for the next title.
      this.reset(undefined, true)
      const request = (this.request = new AbortController())
      this.resumeOnOpen = play
      await this.settle(request, () => this.load(entry, request))
      request.signal.throwIfAborted()
      if (this.resumeOnOpen) this.play()
    },
    () => this.active?.playing || this.resumeOnOpen,
  )
  private readonly ahead = new Ahead()
  private readonly canvas = document.createElement('canvas')
  readonly files: Player
  readonly mount = document.createElement('div')
  readonly captions: Captions
  active?: Player | StreamPlayer
  /** What is open, if it is a stream or a file that the browser plays. */
  private get stream() {
    return this.active instanceof StreamPlayer ? this.active : undefined
  }
  private request?: AbortController
  private lease?: AbortController
  private preview?: AbortController
  private probes = 0
  private ready?: { resolve: () => void; reject: (error: Error) => void }
  private readonly system = new SystemControls(
    this,
    () => {
      if (this.floating.presentingPaused) return
      // A seek can be priming while the OS sends play.
      if (this.pending || (!this.ready && this.active?.ready)) this.play()
    },
    () => this.queue.size,
  )
  readonly display: Display
  private readonly floating = new FloatingWindow(this)
  /** Whether the page has a media session only for the floating window. */
  private borrowed = false
  private readonly elements = new Elements()
  private disposed = false
  private closing?: Shutdown
  private readonly repeat = new SectionRepeat((time) => this.seek(time))
  private level = 1
  private silent = false
  private rate = 1
  private readonly listeners = new Map<Listener, Subscription>()
  private readonly events = new Events()
  /** What play() has promised. */
  private starting?: PromiseWithResolvers<void>
  private seeking = false

  private readonly releaseCodecs = holdCodecs()
  private readonly awake = new Awake()
  constructor(container: HTMLElement, context?: AudioContext) {
    this.files = new Player(
      this.canvas,
      this.wake,
      () => this.display.consumed(),
      () => this.display.flush(),
      context,
    )
    this.canvas.style.cssText = 'width:100%;height:100%;object-fit:contain'
    this.captions = new Captions(this.files, this.wake, () => this.stream?.text)
    this.subtitles = new SubtitleControls(this, this.captions)
    this.sound = new SoundControls(this, this.route)
    this.picture = new PictureControls(this, this.canvas)
    const renditions = () => this.active?.tracks ?? []
    this.tracks = {
      get list() {
        return renditions()
      },
      select: (kind, index) => this.selectTrack(kind, index),
    }
    this.mount.style.cssText =
      'position:relative;width:100%;height:100%;overflow:hidden;container-type:size'
    this.mount.append(this.canvas, this.captions.overlay)
    container.append(this.mount)
    this.display = new Display((refresh) => this.render(refresh))
  }

  assertOpen() {
    if (this.disposed) throw new Error('This XVP player has been destroyed.')
  }

  readonly wake = () => {
    if (!this.disposed) this.display.wake()
  }
  private render(refresh?: Refresh) {
    if (this.disposed) return
    const player = this.active
    if (!player) return this.notify()
    if (this.route.watching) this.route.check(this.speaker)
    if (this.awaited !== undefined && player.ready) {
      const seconds = this.awaited
      this.awaited = undefined
      this.quality.record('seek')
      player.seek(seconds)
      this.sought(player)
    }
    this.repeat.tick(player, refresh)
    this.navigation.observe(player.state)
    // A break after the stream plays before the next title.
    if (!this.repeat.enabled && player.state === 'ended' && !this.interstitials?.end()) {
      const advance = this.queue.advance()
      if (advance) {
        // Failed opens already surface through playback.state. Replacement
        // rejects the pending open and transfers ownership to a new source.
        void advance.catch(() => {})
        return
      }
    }
    this.lookAhead(player)
    this.captions.update(player.position, this.video)
    this.floating.update()
    if (
      this.ready &&
      ((player.ready && player.state === 'paused') ||
        player.state === 'error' ||
        player.state === 'ended')
    ) {
      const { resolve, reject } = this.ready
      this.ready = undefined
      if (player.state === 'error') reject(player.error ?? new Error(player.message))
      else if (player.state === 'ended')
        reject(new XvpError('media', 'The source ended during open.'))
      else {
        if (!this.switching) this.quality.record('ready')
        resolve()
      }
    }
    // The browser can pause as well, such as with its own controls.
    if (player.state === 'playing') this.watching = true
    else if (player.state === 'paused') this.watching = false
    if (player.state === 'error') this.releaseFeed()
    this.awake.update(player)
    // A native seek can leave the old playing state visible until waiting.
    if (player.state !== 'playing' || !this.video?.seeking) this.quality.observe(player.state)
    this.system.update(
      player,
      player instanceof StreamPlayer && (player.catchingUp || player.peer)
        ? player.videoElement!.playbackRate
        : this.rate,
      this.system.active &&
        navigator.platform.startsWith('Mac') &&
        !navigator.maxTouchPoints &&
        !document.hidden &&
        !this.floating.open &&
        !this.audioOnly,
    )
    this.answer(player)
    if (this.seeking && !player.seeking) {
      this.seeking = false
      if (player.state !== 'error') this.events.emit('seeked', { currentTime: player.position })
    }
    this.notify()
    if (this.disposed || player !== this.active || !player.needsTick) return
    const rest = this.rest(player)
    if (rest > FRAME) this.display.after(rest)
    else this.wake()
  }

  /** Get the next title ready in the last seconds of this one, once that needs the connection
   * no more. */
  private lookAhead(player: Player | StreamPlayer) {
    const left = player.duration - player.position
    if (player.state !== 'playing' || player.live || !(left < SOON) || !player.loaded) return
    const { connection } = navigator as Navigator & { connection?: { saveData?: boolean } }
    if (this.repeat.enabled || connection?.saveData) return
    const next = this.queue.upcoming
    if (next) this.ahead.prepare(next)
  }

  /** Milliseconds until somebody has to look at the player again. A video element plays by
   * itself, and a look for each of its pictures would only drain a battery. */
  private rest(player: Player | StreamPlayer) {
    const video = player instanceof StreamPlayer && player.videoElement
    // A window outside of a hidden page has a pace that timers do not keep.
    if (!video || this.display.elsewhere) return 0
    const now = performance.now()
    // StreamAudio schedules 400 ms ahead. Leave room for pitch processing
    // and timer jitter, and keep the hidden-page audio refill path.
    const sound = player.usesWebAudio && player.state === 'playing'
    if (sound && document.hidden) return 0
    let due = Math.min(now + (sound ? 100 : LOOK), this.events.due)
    for (const entry of this.listeners.values())
      due = Math.min(due, entry.interval ? entry.due : now)
    // A picture that waits for the network comes no closer to any place.
    const place =
      player.state === 'playing' ? Math.min(this.captions.next, this.repeat.end) : Infinity
    return Math.min(due - now, ((place - player.position) / video.playbackRate) * 1000)
  }

  /** Settle what play() has promised. */
  private answer({ state, playing, error, message }: Player | StreamPlayer) {
    const { starting } = this
    if (!starting || this.pending || this.resumeOnOpen) return
    if (state === 'playing' || state === 'ended') {
      this.starting = undefined
      starting.resolve()
    } else if (error) this.giveUp(error)
    else if (!playing)
      this.giveUp(
        message === NEEDS_GESTURE ? new DOMException(message, 'NotAllowedError') : paused(),
      )
  }
  private giveUp(reason: Error) {
    this.starting?.reject(reason)
    this.starting = undefined
  }

  private sought(player: Player | StreamPlayer) {
    this.seeking = true
    this.captions.seek(player.position)
    this.events.emit('seeking', { currentTime: player.position })
  }

  /** Look for other tracks and other subtitles. */
  private compare() {
    const { active, files, stream } = this
    const source = stream ?? (active && files.media)
    const revision = stream ? stream.revision : files.externalAudio
    this.events.compare('trackschange', [source, revision], () => ({ tracks: this.tracks.list }))
    const { tracks, selected, second } = this.captions
    const parts = tracks.length ? [source, tracks.length, selected, second] : [undefined, 0, null]
    const event = () => ({ tracks: this.subtitles.list, selected, second })
    this.events.compare('subtitleschange', parts, event)
  }

  private notify() {
    // Building a snapshot costs more than finding out that nobody wants one.
    let snapshot: Playback | undefined
    const now = performance.now()
    const state = this.active?.state ?? 'idle'
    let next = Infinity
    for (const [listener, entry] of this.listeners) {
      if (now < entry.due && state === entry.state) {
        next = Math.min(next, entry.due)
        continue
      }
      entry.due = now + entry.interval
      entry.state = state
      snapshot ??= this.playback
      try {
        listener(snapshot)
      } catch (error) {
        reportError(error)
      }
    }
    if (this.events.active) {
      this.events.observe((snapshot ??= this.playback), now)
      this.compare()
    }
    // The change that a subscriber missed can be the last one.
    if (next < Infinity && !this.disposed) this.display.after(next - now)
  }

  private releaseFeed() {
    const lease = this.lease
    this.lease = undefined
    // Finish switching sources before invoking reentrant host callbacks.
    if (lease) queueMicrotask(() => lease.abort())
  }

  private reset(reason?: DOMException, floating = false) {
    this.route.reset()
    this.sync.reset()
    this.navigation.reset()
    this.system.clear()
    this.ahead.drop()
    if (this.movie) {
      this.movie = undefined
      this.files.close(reason)
    }
    if (!floating) awaitRelease(reason, this.floating.exit())
    this.resumeOnOpen = this.watching = false
    this.giveUp(new DOMException('Source closed.', 'AbortError'))
    this.seeking = false
    this.switching = undefined
    this.awaited = undefined
    this.repeat.set(this.active, null)
    this.captions.reset(reason)
    this.preview?.abort(reason)
    this.releaseFeed()
    this.request?.abort(reason)
    this.ready?.reject(new DOMException('Source closed.', 'AbortError'))
    this.ready = undefined
    this.active?.close(reason)
    this.active = undefined
    this.managed = this.delegated = this.policy = undefined
    this.awake.release()
    if (!reason) this.quality.open()
    this.interstitials?.leave()
    // Show that nothing plays until the next source does.
    this.wake()
  }

  /** Record a failed source and give the error its code. */
  private async settle<T>(request: AbortController, work: () => Promise<T>) {
    this.pending = request
    try {
      return await work()
    } catch (error) {
      if (request.signal.aborted) throw error
      this.resumeOnOpen = false
      this.quality.record('error')
      const failure = playbackError(error)
      this.giveUp(failure)
      throw failure
    } finally {
      if (this.pending === request) this.pending = undefined
      this.wake()
    }
  }

  async open(input: Source, options: OpenOptions = {}): Promise<void> {
    this.assertOpen()
    if (typeof options !== 'object')
      throw new TypeError('Pass the settings of a source as an object.')
    const { drm, startTime, signal } = options
    signal?.throwIfAborted()
    if (startTime !== undefined && !(startTime >= 0 && startTime < Infinity))
      throw new RangeError('Expected a start time in seconds.')
    if (isStream(input)) return this.openStream(input, options)
    if (isFeed(input)) return this.openFeed(input, options)
    const stored = input instanceof StoredDownload ? input.place(options) : undefined
    const source = stored?.url ?? playbackSource(input as PlaybackSource)
    const protocol = stored?.protocol ?? options.protocol ?? 'auto'
    const local = browserFile(source, options)
    if (local && drm) throw new TypeError('DRM requires HLS or DASH.')
    const file = !(source instanceof URL)
    if (file && protocol !== 'auto' && protocol !== 'file')
      throw new TypeError('Stream protocols require a URL.')
    let url = file ? undefined : source
    const adaptive = adaptivePolicy(options.adaptive)
    const kind = url && (protocol === 'auto' ? (protocolFor(url) ?? 'file') : protocol)
    const endpoints = streamEndpoints(url, kind, options, !!drm)
    const remote = kind === 'file'
    if (options.toneMapping && url && !remote)
      throw new TypeError('Tone mapping requires a managed file.')
    const { response } = options
    if (response && (local || !['file', 'hls', 'dash'].includes(kind!)))
      throw new TypeError('A response requires the address of a managed file, HLS or DASH.')
    const policy = stored ? stored.policy : url && requestPolicy(url, options.requests)
    await this.replace(options, async (request) => {
      let mode = kind
      if (mode === 'playlist' && url) {
        const entries = await readPlaylist(url, request.signal, policy)
        request.signal.throwIfAborted()
        if (!drm)
          this.queue.channels(
            entries.map((entry) => ({
              source: entry.url,
              protocol: entry.protocol ?? 'file',
              label: entry.label,
              policy,
              adaptive,
              software: options.software,
            })),
          )
        url = entries[0]!.url
        mode = entries[0]!.protocol
      }
      if (drm && mode !== 'hls' && mode !== 'dash')
        throw new XvpError('unsupported', 'DRM requires HLS or DASH.')
      if (mode === 'playlist') throw new XvpError('unsupported', 'Nested playlist.')
      await this.load(
        {
          source: file ? source : url!,
          protocol: mode ?? 'file',
          browserFile: local,
          toneMapping: !!options.toneMapping,
          endpoints,
          label: '',
          policy,
          adaptive,
          software: options.software,
          response,
        },
        request,
        drm,
        startTime ? { seconds: startTime } : undefined,
      )
    })
  }

  /** Close what is open and put something else in its place. */
  private async replace(
    { signal }: { signal?: AbortSignal },
    open: (request: AbortController) => Promise<void>,
  ) {
    this.queue.clear()
    this.reset()
    const request = (this.request = new AbortController())
    // Cancelling an open() that has settled or been replaced changes nothing.
    const cancel = () => {
      if (this.request === request) this.reset()
    }
    signal?.addEventListener('abort', cancel, { once: true })
    try {
      await this.settle(request, () => open(request))
      if (this.resumeOnOpen && this.request === request) this.play()
    } finally {
      signal?.removeEventListener('abort', cancel)
    }
  }

  private openStream(source: MediaStream, options: OpenOptions) {
    only('A MediaStream', options)
    if (!source.active) throw new TypeError('Expected an active MediaStream.')
    return this.replace(options, (request) => {
      const stream = new StreamPlayer('peer', this.wake, source, this.canvas, this.files, {
        elements: this.elements,
      })
      return this.attach(stream, request, () => stream.open())
    })
  }

  private openFeed(source: GatewaySource, options: OpenOptions) {
    only('A gateway', options)
    const { gateway, timeoutMs = 15000 } = source
    const feed = gatewayFeed(source.feed, gateway, timeoutMs)
    return this.replace(options, async (request) => {
      const lease = (this.lease = new AbortController())
      try {
        const item = await resolveFeed(feed, gateway, timeoutMs, lease)
        request.signal.throwIfAborted()
        await this.load(item, request)
        request.signal.throwIfAborted()
      } catch (error) {
        if (!request.signal.aborted) this.releaseFeed()
        throw error
      }
    })
  }

  // Keep source ownership, sidecar captions, section and queue selection.
  // Release the old output first to avoid double audio. A seek during the
  // switch moves the shared start.
  private async switchOutput(
    previous: Player | StreamPlayer,
    request: AbortController,
    open: (start: { seconds: number }) => Promise<void>,
  ) {
    this.quality.record('switch')
    this.navigation.interrupt()
    const start = (this.switching = { seconds: previous.position })
    this.resumeOnOpen = previous.playing
    void this.floating.exit().catch(() => {})
    previous.close()
    try {
      await open(start)
      request.signal.throwIfAborted()
      // Until the switch is over, play() only makes a note.
      this.switching = undefined
      if (this.resumeOnOpen) this.play()
    } catch (error) {
      if (!request.signal.aborted) this.quality.record('error')
      throw error
    } finally {
      if (this.switching === start) {
        this.switching = undefined
        this.resumeOnOpen = false
      }
    }
  }

  private async useManaged() {
    this.assertOpen()
    if (this.movie && !this.ready) return this.floating.exit()
    const previous = this.active
    const request = this.request
    const item =
      previous instanceof StreamPlayer && previous.browserFile
        ? (this.delegated ?? { source: previous.fileSource!, protocol: 'file', label: '' })
        : undefined
    if (!previous || !item || !request || this.ready)
      throw new Error('Open a browser file before switching output.')
    await this.switchOutput(previous, request, async (start) => {
      await this.load(item, request, undefined, start)
      request.signal.throwIfAborted()
      this.delegated = undefined
      this.repeat.restoreAudioEnd(this.files)
    })
  }

  private async useBrowser(location?: string | URL) {
    this.assertOpen()
    const previous = this.files
    const { request, managed } = this
    if (this.active !== previous || !previous.media || !managed || !request || this.ready)
      throw new Error('Open a managed file before switching output.')
    const { source } = managed
    let target: string | Blob
    if (location !== undefined) target = castFile(location).href
    else if (source instanceof Blob)
      // The browser checks the type. The content decides whether it plays.
      target = new Blob([source], { type: previous.media.video ? 'video/mp4' : 'audio/mp4' })
    else if (source instanceof URL && !(managed.policy && customized(managed.policy)))
      target = castFile(source).href
    else throw new TypeError('The browser cannot read this source. Supply a public URL for it.')
    await this.switchOutput(previous, request, async (start) => {
      const { seconds } = start
      const stream = new StreamPlayer('file', this.wake, target, this.canvas, this.files, {
        elements: this.elements,
        start: seconds,
      })
      try {
        await this.attach(stream, request, () => stream.open())
      } catch (error) {
        request.signal.throwIfAborted()
        // Never lose playback to a file the browser cannot decode.
        await this.load(managed, request, undefined, start)
        request.signal.throwIfAborted()
        this.repeat.restoreAudioEnd(this.files)
        if (this.resumeOnOpen) this.play()
        throw error
      }
      request.signal.throwIfAborted()
      this.delegated = managed
      if (start.seconds !== seconds) stream.seek(start.seconds)
    })
  }

  private load(
    {
      source,
      protocol,
      policy,
      software,
      toneMapping,
      adaptive,
      endpoints,
      response,
      ready,
      browserFile: local,
    }: Item,
    request: AbortController,
    drm?: DrmOptions,
    start?: { seconds: number },
  ) {
    this.policy = policy
    let stream: StreamPlayer | undefined
    if (local && (source instanceof Blob || source instanceof URL)) {
      const media = source instanceof URL ? source.href : source
      stream = new StreamPlayer('file', this.wake, media, this.canvas, this.files, {
        elements: this.elements,
        start: start?.seconds,
      })
    } else if (source instanceof URL && protocol !== 'file') {
      stream = new StreamPlayer(protocol, this.wake, source.href, this.canvas, this.files, {
        elements: this.elements,
        drm,
        endpoints,
        policy,
        adaptive,
        response,
        parts: ready?.parts,
        start: start?.seconds,
      })
    }
    if (!stream)
      this.managed = { source, protocol, policy, software, toneMapping, adaptive, label: '' }
    return this.attach(stream, request, () =>
      stream
        ? stream.open()
        : this.files.open(
            source instanceof URL ? source.href : source,
            software,
            policy,
            start,
            toneMapping,
            response,
            ready?.file,
          ),
    )
  }

  private get cast() {
    this.assertOpen()
    const { stream } = this
    if (this.ready || !stream?.cast) throw new Error('Open a public cast file first.')
    return stream.cast
  }

  private attach(
    stream: StreamPlayer | undefined,
    request: AbortController,
    open: () => Promise<void>,
  ) {
    this.canvas.hidden = Boolean(stream && !stream.managed)
    const player = (this.active = stream ?? this.files)
    player.setVolume(this.gain)
    player.changeRate(this.rate)
    return new Promise<void>((resolve, reject) => {
      this.ready = { resolve, reject }
      open().catch((error) => {
        if (!request.signal.aborted) {
          this.ready = undefined
          player.close()
          reject(error)
        }
      })
      this.wake()
    })
  }

  async probe(
    source: PlaybackSource | Download,
    signal?: AbortSignal,
    requests?: RequestOptions,
  ): Promise<FileInfo> {
    this.assertOpen()
    signal?.throwIfAborted()
    if (this.probes >= 4) throw new RangeError('At most four concurrent probes per player.')
    this.probes++
    try {
      return await this.probeFile(source, signal, requests)
    } finally {
      this.probes--
    }
  }

  private async probeFile(
    source: PlaybackSource | Download,
    signal?: AbortSignal,
    requests?: RequestOptions,
  ): Promise<FileInfo> {
    const deadline = AbortSignal.timeout(15000)
    const lifetime = anySignal([deadline, this.lifetime.signal, signal])
    const stored = source instanceof StoredDownload ? source.place({ requests }) : undefined
    const location = stored?.url ?? playbackSource(source as PlaybackSource)
    const file = await resolveFile(
      location instanceof URL ? location.href : location,
      lifetime,
      stored
        ? stored.policy
        : location instanceof URL
          ? requestPolicy(location, requests)
          : undefined,
    )
    try {
      const media = await inspect(file, lifetime, { metadata: true })
      try {
        lifetime.throwIfAborted()
        return fileInfo(media)
      } finally {
        media.plan.free()
      }
    } finally {
      if ('cache' in file) file.cache.close()
    }
  }
  private readonly lifetime = new AbortController()
  private described?: { media: Media; info: FileInfo; line: string }
  /** Describe the open file once, and again after a switch of its tracks. */
  private get description() {
    const { media } = this.files
    if (!media) return undefined
    if (this.described?.media !== media)
      this.described = { media, info: fileInfo(media), line: formatLine(media) }
    return this.described
  }
  get info() {
    return this.description?.info
  }
  get chapters() {
    return this.files.media?.chapters.map((c) => ({ ...c })) ?? []
  }
  get sessionData() {
    return this.stream?.sessionData ?? []
  }
  private async selectTrack(kind: TrackKind, index: number | null) {
    this.assertOpen()
    if (!this.active) throw new Error('No source is open.')
    const previous = this.files.media?.videoIndex
    await this.active.selectTrack(kind, index)
    if (kind === 'video' && previous !== this.files.media?.videoIndex) this.preview?.abort()
  }

  play() {
    try {
      this.sync.interrupt()
      this.start()
    } catch (error) {
      return Promise.reject(error)
    }
    this.starting ??= Promise.withResolvers()
    const { promise } = this.starting
    // Whoever does not wait for it reads in the state that the browser refused.
    promise.catch(() => {})
    this.wake()
    return promise
  }

  private start() {
    this.assertOpen()
    this.navigation.interrupt()
    this.elements.unlock()
    if (this.pending || this.switching) {
      if (this.gain) this.files.unlock()
      this.resumeOnOpen = true
      return this.wake()
    }
    if (this.ready || !this.active?.ready)
      throw new Error('Open a source before starting playback.')
    this.resumeOnOpen = false
    if (this.files.reversing) this.files.toggle()
    if (!this.active.playing) {
      this.quality.record('play')
      this.active.toggle()
      // A synchronized resume already has its picture and audio queued.
      // Anchor both clocks before the host can send another sample, even
      // when one window is waiting longer for its next display callback.
      if (this.sync.active && this.active === this.files && this.files.state === 'paused')
        this.files.tick()
    }
  }

  async playReverse() {
    this.assertOpen()
    if (this.ready || this.active !== this.files || this.repeat.enabled)
      throw new Error('Open a managed video file without section repeat first.')
    this.navigation.interrupt()
    this.resumeOnOpen = false
    this.sync.reset()
    const run = this.files.playReverse()
    this.quality.record('play')
    return run
  }

  pause() {
    this.sync.interrupt()
    this.hold()
  }

  private hold() {
    this.assertOpen()
    this.navigation.interrupt()
    this.watching = false
    this.giveUp(paused())
    if (this.resumeOnOpen) {
      this.resumeOnOpen = false
      this.wake()
    }
    if (this.active?.playing) {
      this.active.toggle()
      this.quality.record('paused')
    }
  }

  seek(seconds: number) {
    this.sync.interrupt()
    this.move(seconds)
  }

  private move(seconds: number) {
    this.assertOpen()
    this.navigation.interrupt()
    if (!Number.isFinite(seconds)) throw new RangeError('Expected a finite time.')
    if (this.stream?.peer) throw new Error('MediaStream playback has no seekable timeline.')
    if (this.switching || this.active?.ready) this.quality.record('seek')
    if (this.switching) this.switching.seconds = seconds
    if (this.active?.ready) {
      this.awaited = undefined
      // A break after the end decides itself when the stream goes on.
      const over = this.active.state === 'ended' && this.watching && !this.interstitials?.holds
      this.active.seek(seconds)
      if (over && this.active.state !== 'ended') this.start()
      this.sought(this.active)
    } else if (this.request && !this.request.signal.aborted && !this.switching) {
      // The first picture can be visible a task before the source reports
      // ready, and a playlist loads before its first entry. Keep the latest
      // request instead of discarding it.
      this.awaited = seconds
    }
  }

  instantReplay(seconds: number) {
    this.assertOpen()
    if (!Number.isFinite(seconds) || seconds <= 0)
      throw new RangeError('Expected positive replay seconds.')
    const { stream } = this
    if (!stream?.instantReplay(seconds)) return false
    this.quality.record('seek')
    this.sought(stream)
    return true
  }

  notifyNetworkChange() {
    this.assertOpen()
    return this.stream?.notifyNetworkChange() ?? false
  }

  goLive(secondsBehind?: number) {
    this.assertOpen()
    if (secondsBehind !== undefined && (!Number.isFinite(secondsBehind) || secondsBehind < 0))
      throw new RangeError('Expected a nonnegative live offset.')
    const { stream } = this
    if (!stream?.goLive(secondsBehind)) return false
    this.quality.record('seek')
    this.sought(stream)
    return true
  }

  skip(seconds: number) {
    this.seek((this.active?.position ?? 0) + seconds)
  }
  stepFrame(direction: -1 | 1) {
    this.assertOpen()
    this.navigation.interrupt()
    if (direction !== 1 && direction !== -1) throw new RangeError('Use −1 or 1 to step.')
    if (this.active !== this.files) return false
    this.sync.interrupt()
    return this.files.step(direction)
  }
  setLoop(range: { start: number; end: number } | null) {
    this.assertOpen()
    if (range && this.files.reversing)
      throw new Error('Pause reverse playback before setting a loop.')
    this.repeat.set(this.active, range)
    if (range) this.sync.reset()
    this.wake()
  }

  get opening() {
    return !!this.ready
  }
  get looping() {
    return this.repeat.enabled
  }
  get video() {
    return this.stream?.videoElement
  }
  get look() {
    return this.picture.style
  }
  get audioOnly() {
    if (this.stream) return this.stream.audioOnly
    return this.active === this.files && !!this.files.media && !this.files.media.video
  }
  async snapshot(maxSize?: number) {
    this.assertOpen()
    const { video } = this
    if (
      this.audioOnly ||
      !this.active ||
      (video ? video.seeking || video.readyState < video.HAVE_CURRENT_DATA : !this.files.settled)
    )
      throw new Error('No current picture.')
    this.files.plane.settle()
    return encodePicture(video ?? this.files.filter.source, maxSize)
  }
  get canThumbnail() {
    if (this.stream) return Boolean(this.stream.pictures)
    return Boolean(this.active && !this.ready && this.files.source && this.files.media?.video)
  }
  async thumbnail(seconds: number, maxSize = 320, signal?: AbortSignal) {
    this.assertOpen()
    signal?.throwIfAborted()
    const { source, media } = this.files
    const pictures = this.stream?.pictures
    if (!pictures && (this.active !== this.files || this.ready || !source || !media?.video))
      throw new Error('Open a video before requesting thumbnails.')
    const duration = pictures ? Infinity : media!.duration
    if (!Number.isFinite(seconds) || seconds < 0 || seconds > duration)
      throw new RangeError('Choose a time within the video.')
    if (!Number.isInteger(maxSize) || maxSize < 1 || maxSize > 2048)
      throw new RangeError('Choose a thumbnail size from 1 to 2048 pixels.')
    this.preview?.abort()
    const request = (this.preview = new AbortController())
    const lifetime = anySignal([request.signal, AbortSignal.timeout(10000), signal])
    try {
      const canvas = await (pictures
        ? pictures.draw(seconds, maxSize, lifetime)
        : drawThumbnail(source!, media!, seconds, maxSize, lifetime))
      const picture = await encodePicture(canvas)
      lifetime.throwIfAborted()
      return picture
    } finally {
      if (this.preview === request) this.preview = undefined
    }
  }
  get canPictureInPicture() {
    return Boolean(!this.audioOnly && this.active?.ready && this.floating.supports(this.video))
  }

  // Safari marks every captured canvas as Live. Give it the finite source when
  // the browser can play the same picture and sound without XVP's processing.
  private movieSource() {
    const { files, managed } = this
    const { media } = files
    if (
      !hasPresentationModes() ||
      this.active !== files ||
      !managed ||
      managed.software ||
      managed.toneMapping ||
      files.live ||
      !media?.video ||
      !['h264', 'hevc'].includes(media.video.codec) ||
      (media.audio && media.audio.codec !== 'aac') ||
      media.videoIndex !== media.videoTracks[0]?.index ||
      media.audioIndex !== media.audioTracks[0]?.index ||
      this.captions.hasPictures ||
      files.needsProcessing ||
      this.route.watching ||
      this.sync.active ||
      this.look.aspectRatio ||
      (this.look.fit && this.look.fit !== 'contain') ||
      this.canvas.style.filter ||
      this.canvas.style.transform
    )
      return
    const { source, policy } = managed
    if (
      source instanceof Blob &&
      ['video/mp4', 'video/quicktime', 'video/x-m4v'].includes(source.type)
    )
      return source
    if (source instanceof URL && !(policy && customized(policy))) {
      try {
        return castFile(source).href
      } catch {
        // A private address belongs only to the file reader.
      }
    }
    return undefined
  }

  private async floatMovie(source: Blob | string, request: AbortController) {
    const { files } = this
    this.elements.unlock()
    const start = (this.switching = { seconds: files.position })
    this.resumeOnOpen = files.playing
    if (files.playing) files.toggle()
    files.plane.hide()
    const movie = (this.movie = new StreamPlayer('file', this.wake, source, this.canvas, files, {
      elements: this.elements,
      start: start.seconds,
    }))
    try {
      try {
        await this.attach(movie, request, () => movie.open())
      } catch (error) {
        request.signal.throwIfAborted()
        if (error instanceof DOMException && error.name === 'AbortError') throw error
        // A server or the native decoder can decline an otherwise playable movie.
        this.returnMovie(movie)
        return this.floating.enter()
      }
      request.signal.throwIfAborted()
      if (Math.abs(movie.position - start.seconds) > 0.05) movie.seek(start.seconds)
      this.switching = undefined
      if (this.resumeOnOpen) this.play()
      await this.floating.enter()
    } finally {
      if (!this.floating.open) this.returnMovie(movie)
    }
  }

  private returnMovie(movie: StreamPlayer) {
    if (this.movie !== movie) return
    const seconds = this.switching?.seconds ?? movie.position
    const play = this.switching ? this.resumeOnOpen : movie.playing
    this.switching = this.movie = undefined
    this.resumeOnOpen = false
    movie.close()
    this.active = this.files
    this.canvas.hidden = false
    this.files.setVolume(this.gain)
    this.files.changeRate(this.rate)
    this.files.setAudioEnd()
    this.repeat.restoreAudioEnd(this.files)
    this.files.seek(seconds)
    if (play) this.play()
    this.wake()
  }

  async setPictureInPicture(enabled: boolean) {
    this.assertOpen()
    if (!enabled) {
      if (this.movie && this.switching && this.ready) {
        this.ready.reject(new DOMException('Picture in Picture cancelled.', 'AbortError'))
        this.ready = undefined
      }
      return this.floating.exit()
    }
    if (this.audioOnly || !this.active?.ready) throw new Error('No current picture.')
    if (this.floating.open) return
    if (!this.floating.supports(this.video)) throw new Error('Picture in Picture is unavailable.')
    const source = this.movieSource()
    if (source && this.request) return this.floatMovie(source, this.request)
    await this.floating.enter()
  }
  floated(open: boolean) {
    if (this.disposed) return
    const { movie } = this
    if (!open && movie) queueMicrotask(() => this.returnMovie(movie))
    // The window takes its buttons from the page's media session.
    if (open && !this.system.active) this.borrowed = this.system.enable({ title: document.title })
    else if (!open && this.borrowed) this.system.release()
    if (!open) this.borrowed = false
    // A button that shows the window does the wrong thing until it knows.
    for (const entry of this.listeners.values()) entry.due = 0
    this.wake()
  }
  async setFullscreen(enabled: boolean) {
    this.assertOpen()
    if (enabled) {
      await this.mount.requestFullscreen()
      await this.floating.exit()
    } else if (this.mount.matches(':fullscreen')) await document.exitFullscreen()
  }
  get speaker() {
    return this.video && this.stream && !this.stream.usesWebAudio ? this.video : this.files.audio
  }

  setMediaSession(metadata: MediaMetadataInit | null) {
    this.assertOpen()
    this.borrowed = false
    if (metadata === null) {
      this.system.release()
      return true
    }
    const enabled = this.system.enable(metadata)
    if (enabled) this.wake()
    return enabled
  }

  private adjust(level: number, silent: boolean) {
    this.level = level
    this.silent = silent
    this.active?.setVolume(this.gain)
    this.events.emit('volumechange', { volume: level, muted: silent })
  }

  private get gain() {
    return this.silent ? 0 : this.level
  }
  get volume() {
    return this.level
  }
  set volume(volume) {
    this.assertOpen()
    if (!(volume >= 0 && volume <= 1)) throw new RangeError('Volume must be between 0 and 1.')
    if (volume !== this.level) this.adjust(volume, this.silent)
  }
  get muted() {
    return this.silent
  }
  set muted(muted) {
    this.assertOpen()
    if (muted !== this.silent) this.adjust(this.level, Boolean(muted))
  }
  get playbackRate() {
    return this.rate
  }
  set playbackRate(rate) {
    this.sync.interrupt()
    this.applyRate(rate)
  }
  get currentTime() {
    if (this.movie && this.switching) return this.switching.seconds
    return this.active?.position ?? 0
  }
  set currentTime(seconds) {
    this.seek(seconds)
  }
  get duration() {
    if (this.movie && this.switching) return this.files.duration
    return this.active?.duration ?? 0
  }
  get state(): State {
    return this.active?.state ?? 'idle'
  }

  private applyRate(rate: number) {
    this.assertOpen()
    if (!(rate >= 0.25 && rate <= 3)) throw new RangeError('Use a rate between 0.25 and 3.')
    if (this.stream?.peer && rate !== 1)
      throw new Error('MediaStream playback follows the source rate.')
    const changed = rate !== this.rate
    this.rate = rate
    this.active?.changeRate(rate)
    if (changed) this.events.emit('ratechange', { playbackRate: rate })
  }

  get buffered(): readonly BufferedRange[] {
    return this.active?.buffered ?? []
  }

  playInterstitials(changed?: (current: InterstitialBreak | null) => void) {
    this.assertOpen()
    this.interstitials?.stop()
    return (this.interstitials = new Interstitials(
      this,
      this.mount,
      () => this.gain,
      {
        create: (container) => new Session(container),
        // Ads come from the stream, so they get no more access than it has.
        request: (url, signal) =>
          mediaRequest(url, this.policy, { signal, credentials: 'omit', cache: 'no-store' })(),
        open: (player, url) => (player as Session).openAsset(url, this.policy),
        settled: this.wake,
      },
      changed,
    ))
  }

  /** Open a URL under the request policy of another source. */
  async openAsset(source: URL, policy?: RequestPolicy) {
    this.assertOpen()
    const protocol = protocolFor(source) ?? 'file'
    if (protocol === 'playlist') throw new TypeError('Expected media.')
    return this.replace({}, (request) =>
      this.load({ source, protocol, policy, label: '' }, request),
    )
  }
  metadataBetween(start: number, end: number): readonly TimedMetadata[] {
    this.assertOpen()
    if (!Number.isFinite(start) || !Number.isFinite(end) || start < 0 || end <= start)
      throw new RangeError('Choose a finite, nonempty metadata interval.')
    return this.stream?.metadataBetween(start, end) ?? []
  }

  qualityReport() {
    return this.quality.report()
  }

  get playback(): Playback {
    const { active: player, stream, video } = this
    const liveWindow = stream?.liveWindow
    const currentTime = this.currentTime
    const drawn = !this.audioOnly && Boolean(player) && this.files.pictured
    return {
      opening: Boolean(this.pending),
      playing: Boolean(player?.playing) || this.resumeOnOpen,
      managed: stream?.managed ?? true,
      reader: stream?.backend,
      summary: (stream ? stream.summary : this.description?.line) ?? '',
      width: video ? video.videoWidth : drawn ? this.canvas.width : 0,
      height: video ? video.videoHeight : drawn ? this.canvas.height : 0,
      audioOnly: this.audioOnly,
      castState: stream?.cast?.state,
      castAvailable: stream?.cast?.available,
      pictureInPicture: this.floating.open,
      liveWindow,
      localHistory: stream?.localHistory,
      liveOffset: liveWindow && Math.max(0, liveWindow.end - currentTime),
      programTime: stream?.programTime,
      catchingUp: liveWindow && stream?.catchingUp,
      activeCues: this.captions.active,
      subtitleError: this.captions.subtitleError,
      reversing: this.files.reversing,
      decoder:
        stream && !this.files.reversing
          ? stream.peer
            ? 'MediaStream'
            : stream.browserFile
              ? 'Browser file'
              : stream.managed
                ? stream.decoder
                : stream.usesWebAudio
                  ? `Browser + ${stream.audioDecoder} audio`
                  : 'Browser'
          : this.files.decoder,
      retries: player?.retries ?? 0,
      endpointIndex: stream?.endpointIndex ?? 0,
      mirroredResources: stream?.mirroredResources ?? 0,
      state: player?.state ?? 'idle',
      message: player?.message || (player === this.files && this.files.warning) || '',
      error: player?.state === 'error' ? player.error : undefined,
      currentTime,
      activeMarker: this.navigation.markerAt(currentTime),
      audioOutputLost: this.route.lost,
      calibratedLatency: this.files.calibratedLatency,
      externalAudio: this.files.externalAudio,
      externalAudioLost: this.files.externalAudioLost,
      filterFailed: player === this.files ? this.files.filter.failed : undefined,
      duration: this.duration,
      live: player?.live ?? false,
      presented: player?.presented ?? 0,
      dropped: player?.dropped ?? 0,
      contentFps: player === this.files ? this.files.contentFps : undefined,
      refreshHz: player === this.files ? this.files.refreshHz : undefined,
    }
  }

  subscribe(listener: Listener, { signal, interval = 0 }: SubscribeOptions = {}) {
    this.assertOpen()
    if (!(interval >= 0)) throw new RangeError('Expected an interval in milliseconds.')
    const remove = () => {
      this.listeners.delete(listener)
      signal?.removeEventListener('abort', remove)
    }
    if (signal?.aborted) return remove
    listener(this.playback)
    if (!this.disposed && !signal?.aborted) {
      const due = performance.now() + interval
      this.listeners.set(listener, { interval, due, state: this.state })
      signal?.addEventListener('abort', remove, { once: true })
      if (this.active?.playing) this.wake()
    }
    return remove
  }

  on<T extends keyof PlayerEvents>(
    type: T,
    listener: (event: PlayerEvents[T]) => void,
    options?: ListenerOptions,
  ) {
    this.assertOpen()
    const remove = this.events.on(type, listener, options)
    if (this.events.active) {
      this.events.begin(this.playback)
      this.compare()
    }
    return remove
  }

  destroy() {
    void this.dispose(false).catch(() => {})
  }

  shutdown() {
    return this.dispose(true)
  }

  private dispose(graceful: boolean) {
    if (this.closing) return this.closing.done
    const closing = (this.closing = new Shutdown(graceful))
    this.interstitials?.stop()
    this.disposed = true
    this.bindings?.abort()
    this.quality.close()
    this.system.release()
    this.awake.release()
    this.reset(closing.reason)
    this.elements.clear()
    this.display.detach()
    this.queue.dispose()
    this.listeners.clear()
    this.events.clear()
    this.lifetime.abort(closing.reason)
    this.releaseCodecs()
    this.mount.remove()
    awaitRelease(closing.reason, this.files.closeAudio())
    closing.finish()
    return closing.done
  }

  [Symbol.dispose]() {
    this.destroy()
  }

  async [Symbol.asyncDispose]() {
    await this.shutdown()
  }
}
