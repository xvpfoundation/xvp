import { Cast } from './cast'
import type { Refresh } from './display'
import { NEEDS_GESTURE, type Elements } from './elements'
import type { Endpoint } from './queue'
import type { RequestPolicy } from './requests'
import { RadioFormatError } from './radio'
import { StreamSound } from './stream-sound'
import { NeedsFFmpeg, usesFFmpeg } from './codecs'
import { attachKeys } from './eme'
import type {
  AdaptiveOptions,
  BufferedRange,
  DrmOptions,
  OpenOptions,
  TrackKind,
  Protocol as SourceProtocol,
} from './sdk'
import { XvpError, playbackError, type ErrorCode } from './errors'
import { prepareFiles } from './files'
import { EngineHost, type Parts } from './engine-host'
import { Choices } from './choices'
import {
  mediaSource,
  readEvents,
  MediaOutput,
  Rejection,
  UnsupportedSwitch,
  type Source,
} from './media-source'
import { EventTimeline, StreamSession, StreamAction, replay_start } from '../generated/xvp.js'
import type { Player, State } from './player'

export type Protocol = Exclude<SourceProtocol, 'auto' | 'file' | 'playlist'>

// WebKit can freeze a stream for good when it starts again in the same moment
// it was paused, even after the "pause" event. A few milliseconds prevent it.
const PAUSE_SETTLES = 20

const lost = (message: string, status?: number) =>
  new XvpError(status === undefined ? 'network' : 'http', message, { status })

interface StreamOptions {
  /** Where a recording opens, in seconds. */
  start?: number
  drm?: DrmOptions
  policy?: RequestPolicy
  endpoints?: readonly Endpoint[]
  adaptive?: AdaptiveOptions
  /** The answer to a request for the manifest, for the first connection. */
  response?: OpenOptions['response']
  parts?: Parts
  elements?: Elements
}

// TimeRanges are ordered and disjoint. A fragmented DVR window may have
// many older islands before the one containing the playhead.
function nextRange(ranges: TimeRanges, position: number) {
  let low = 0
  let high = ranges.length
  while (low < high) {
    const index = Math.floor((low + high) / 2)
    if (ranges.end(index) <= position) low = index + 1
    else high = index
  }
  return low
}

/** Own one browser or software stream connection at a time. */
export class StreamPlayer {
  private readonly session = new StreamSession()
  cast?: Cast
  private objectURL?: string
  private failedPosition?: number
  private playRequest?: Promise<void>
  // A start that waits for the pause just before it.
  private pausedAt = -Infinity
  private starting?: number
  private connection = new AbortController()
  private video: HTMLVideoElement
  // iPhone keeps the volume of an element at 1, so it cannot be read back.
  private volume = 1
  private sound?: StreamSound
  private media?: MediaOutput
  private radioEvents?: EventTimeline
  private closed = false
  private retry?: number
  private watchdog?: number
  private lastAttempts = 0
  private lastEndpoint = 0
  private following = true
  catchingUp = false
  private opening?: number
  private releaseSeekFrame?: () => void
  // The replacement element of a reconnecting stream has no duration yet.
  private length = 0
  state: State = 'loading'
  message = ''
  error?: XvpError
  backend = 'Media Source'
  summary = ''
  readonly managed: boolean
  private allowPlatform: boolean
  private response: OpenOptions['response']
  private parts?: Parts
  /** The next connection may not use a cache. */
  private distrust = false
  /** What the browser refused although no cache was used. */
  private readonly avoided: Source[] = []
  /** How often a decoder gave up before it showed anything. */
  private failures = 0
  private readonly choices = new Choices()
  decoder = 'FFmpeg · WASM'

  constructor(
    private readonly protocol: Protocol | 'file' | 'peer',
    private readonly wake: () => void,
    private readonly address: string | Blob | MediaStream,
    private readonly canvas: HTMLCanvasElement,
    private readonly output: Player,
    private readonly options: StreamOptions = {},
  ) {
    this.video = this.createVideo()
    this.managed = protocol === 'ts' || protocol === 'ts-wasm' || protocol === 'icy'
    this.allowPlatform = protocol === 'ts'
    this.response = options.response
    this.parts = options.parts
  }

  private createVideo() {
    return this.options.elements?.take() ?? document.createElement('video')
  }

  get peer() {
    return this.protocol === 'peer'
  }
  get audioOnly() {
    if (this.protocol === 'icy' || this.localSource?.type === 'audio/mp4') return true
    const source = this.address
    return (
      this.peer &&
      typeof source !== 'string' &&
      !(source instanceof Blob) &&
      !source.getVideoTracks().some((track) => track.readyState === 'live')
    )
  }

  get browserFile() {
    return this.protocol === 'file'
  }

  get localSource() {
    return this.address instanceof Blob ? this.address : undefined
  }

  /** The file a browser element plays, to open it elsewhere. */
  get fileSource() {
    if (!this.browserFile) return
    return this.localSource ?? new URL(this.address as string)
  }

  private listen(signal: AbortSignal) {
    const video = this.video
    video.playsInline = true
    video.crossOrigin = 'anonymous'
    const on = (event: string, handler: () => void) =>
      video.addEventListener(
        event,
        () => {
          handler()
          this.wake()
        },
        { signal },
      )
    const loaded = () => {
      clearTimeout(this.opening)
      if (
        this.browserFile &&
        (Boolean(video.videoWidth) === this.audioOnly ||
          !Number.isFinite(video.duration) ||
          video.duration <= 0)
      )
        return this.fail(
          this.audioOnly ? 'Expected a finite audio file.' : 'Expected a finite video file.',
        )
      this.describe()
      // A replacement connection to an on-demand stream starts where the
      // last one stopped.
      const resume = this.session.resume()
      if (resume !== undefined) video.currentTime = resume
      this.apply(this.session.loaded(performance.now()))
    }
    // Even on small HEVC files WebKit can report HAVE_ENOUGH_DATA while
    // drawing the paused preview still yields transparent pixels. Subscribe
    // before assigning src because the first frame can precede loadeddata.
    let pending: number | undefined
    let preview: number | undefined
    const release = () => {
      if (preview !== undefined) video.cancelVideoFrameCallback(preview)
      preview = undefined
      clearTimeout(pending)
      pending = undefined
    }
    const finish = () => {
      const waiting = pending !== undefined
      release()
      if (waiting && !signal.aborted) {
        loaded()
        this.wake()
      }
    }
    if (
      this.browserFile &&
      !this.audioOnly &&
      typeof video.requestVideoFrameCallback === 'function'
    ) {
      preview = video.requestVideoFrameCallback(finish)
      signal.addEventListener('abort', release, { once: true })
    }
    on('loadeddata', () => {
      if (
        preview !== undefined &&
        video.videoWidth &&
        video.videoHeight &&
        !document.hidden &&
        video.getClientRects().length
      ) {
        // Background tabs and hidden elements can stop receiving callbacks.
        // Bound the extra wait without changing the existing open deadline.
        pending ??= window.setTimeout(finish, 250)
      } else {
        release()
        loaded()
      }
    })
    on('enterpictureinpicture', this.wake)
    on('leavepictureinpicture', this.wake)
    on('webkitpresentationmodechanged', this.wake)
    on('progress', this.wake)
    on('seeked', this.wake)
    on('resize', () => this.describe())
    on('durationchange', () => {
      if (this.backend === 'Native HLS') this.session.set_live(video.duration === Infinity)
      if (Number.isFinite(video.duration)) this.length = video.duration
      this.describe()
    })
    // External controls can pause any element, including a live MSE stream.
    // Read current state to ignore a queued event after a newer action.
    // A media failure and natural end have their own recovery transitions.
    const reconcile = () => {
      if (!this.ready || video.ended || video.error || this.starting !== undefined) return
      if (this.playing === video.paused) this.toggle()
    }
    on('pause', reconcile)
    on('play', reconcile)
    on('ratechange', this.wake)
    on('playing', () => this.playingStarted())
    on('waiting', () => this.waiting())
    on('ended', () => {
      if (this.peer) return this.endPeer()
      // Somebody can leave the end while the word about it is on its way.
      if (!video.ended) return
      this.stopMonitoring()
      this.apply(
        this.session.ended(performance.now()),
        new XvpError('network', 'The stream ended.'),
      )
    })
    on('error', () => {
      if (this.peer) return this.fail('The browser could not play the media stream.', 'unsupported')
      if (this.browserFile)
        return this.fail('The browser could not decode this MP4 file.', 'unsupported')
      const message = 'Stream playback failed. Check the source, codecs and CORS permissions.'
      if (video.error?.code !== MediaError.MEDIA_ERR_DECODE)
        return this.interrupted(new XvpError('network', message))
      const error = new XvpError('media', message)
      const culprit = this.culprit()
      if (culprit) return this.refused(this.media!, culprit, error)
      this.distrust = true
      const end = this.duration || undefined
      this.apply(this.session.rejected(performance.now(), video.currentTime, end), error)
    })
  }

  private endPeer() {
    if (this.closed) return
    if (!this.ready) return this.fail('The media stream ended before it was ready.')
    // The host owns the connection. A terminal stream cannot be reopened
    // by retrying the same object, and the tracks may have other consumers.
    this.session.set_live(false)
    this.apply(this.session.ended(performance.now()))
    this.close()
  }

  private attach(signal: AbortSignal) {
    this.video.style.cssText = this.canvas.style.cssText
    this.canvas.after(this.video)
    this.listen(signal)
    this.wake()
  }

  // Set before any data arrives, this is where the element opens the file. The
  // first picture is then the right one.
  private startAt() {
    if (this.options.start) this.video.currentTime = this.options.start
  }

  private describe() {
    const { videoWidth, videoHeight } = this.video
    const format = this.protocol.toUpperCase()
    this.summary = [
      videoWidth ? videoWidth + ' × ' + videoHeight : '',
      format,
      this.live ? 'Live' : 'On demand',
    ]
      .filter(Boolean)
      .join('  ·  ')
    this.wake()
  }

  async open() {
    const { signal } = this.connection
    const endpoint = this.options.endpoints?.[this.endpointIndex]
    const address = endpoint?.address ?? this.address
    const policy = endpoint?.policy ?? this.options.policy
    this.opening = window.setTimeout(
      () =>
        this.peer
          ? this.fail('Opening the media stream timed out.', 'timeout')
          : this.browserFile
            ? this.fail(
                this.cast
                  ? 'Opening the public file timed out.'
                  : 'Opening the local file timed out.',
                'timeout',
              )
            : this.interrupted(
                new XvpError(
                  'timeout',
                  'Stream timed out. Check the address and CORS permissions.',
                ),
              ),
      this.session.timeout_ms(),
    )
    if (typeof address !== 'string' && !(address instanceof Blob)) {
      this.session.set_live(true)
      this.backend = 'MediaStream'
      this.attach(signal)
      const update = () => {
        if (!address.active) this.endPeer()
        else this.wake()
      }
      address.addEventListener('inactive', update, { signal })
      address.addEventListener('removetrack', update, { signal })
      address.addEventListener('addtrack', update, { signal })
      if (!address.active) return this.endPeer()
      this.video.srcObject = address
      return
    }
    if (address instanceof Blob) {
      // Only local, explicitly opted-in MP4 input takes this path. Reject
      // mislabeled playlists before handing anything to the media element.
      try {
        const header = new DataView(await address.slice(0, 12).arrayBuffer())
        if (signal.aborted) return
        if (
          header.byteLength < 12 ||
          header.getUint32(4) !== 0x66747970 ||
          header.getUint32(0) < 16 ||
          header.getUint32(0) > address.size
        )
          return this.fail('Missing MP4 file type box.')
        this.session.set_live(false)
        this.backend = 'Browser file'
        this.video.preload = 'auto'
        this.startAt()
        this.attach(signal)
        this.objectURL = URL.createObjectURL(address)
        this.video.src = this.objectURL
      } catch {
        if (!signal.aborted) this.fail('Could not read the local MP4 file.')
      }
      return
    }
    if (this.browserFile) {
      this.session.set_live(false)
      this.backend = 'Public browser file'
      this.video.preload = 'auto'
      this.startAt()
      this.attach(signal)
      this.cast = new Cast(this.video, signal, this.wake)
      this.video.src = address
      return
    }
    if (this.managed) {
      try {
        await prepareFiles()
      } catch (error) {
        if (!signal.aborted) {
          const reason = { cause: error }
          this.interrupted(new XvpError('network', 'Could not load the player.', reason))
        }
        return
      }
      if (signal.aborted) return
      this.session.set_live(true)
      this.backend = 'FFmpeg · WASM'
      this.summary = 'MPEG-TS  ·  Live'
      this.canvas.hidden = false
      this.output.setVolume(this.volume)
      this.output.changeRate(this.video.defaultPlaybackRate)
      if (this.protocol === 'icy') {
        this.backend = 'ICY · MP3'
        this.decoder = 'WebCodecs'
        this.summary = 'MP3  ·  Live'
        this.canvas.hidden = true
        const timeline = (this.radioEvents = new EventTimeline())
        let serial = 0
        this.output.openRadio(
          address,
          this.options.policy,
          (start, title) => {
            if (signal.aborted) return
            timeline.radio(start, ++serial, title)
            this.wake()
          },
          (error) => {
            if (signal.aborted) return
            if (error instanceof RadioFormatError) return this.fail(error.message)
            this.interrupted(lost('Radio connection interrupted.', error?.status))
          },
        )
        this.startOutput()
        return
      }
      this.decoder = this.backend
      this.output.openBroadcast(
        address,
        this.allowPlatform,
        () => {
          this.decoder = 'WebCodecs + WASM audio'
          this.wake()
        },
        () => {
          if (signal.aborted) return
          // A late platform failure invalidates the video reference frames.
          // Reopen once in software. Never switch back on subsequent retries.
          this.allowPlatform = false
          this.disconnect()
          this.session.fallback()
          this.state = this.session.state()
          this.connection = new AbortController()
          void this.open()
        },
        this.options.policy,
      )
      this.startOutput()
      return
    }
    this.attach(signal)
    try {
      const { drm } = this.options
      let keys: ReturnType<typeof attachKeys> | undefined
      if (drm) {
        const refused = (error: Error) => {
          if (signal.aborted) return
          const known = error instanceof XvpError
          this.fail(known ? error : new XvpError('drm', error.message, { cause: error }))
        }
        keys = attachKeys(this.video, drm, signal, refused)
        keys.catch(refused)
        // Nothing is requested for a screen that is not allowed, or without the license that
        // has to be there. Otherwise the manifest loads in the meantime.
        if (!mediaSource() || drm.minHdcpVersion !== undefined || drm.storedSessionIds) await keys
        signal.throwIfAborted()
      }
      if (!mediaSource()) {
        if (this.options.adaptive)
          return this.fail('Native HLS cannot enforce adaptive preferences.', 'unsupported')
        if (policy)
          return this.fail('Native HLS cannot enforce custom request settings.', 'unsupported')
        if (this.protocol !== 'hls' || !this.video.canPlayType('application/vnd.apple.mpegurl'))
          throw new Error('This browser does not support Media Source.')
        this.backend = 'Native HLS'
        this.startAt()
        this.video.src = address
        return
      }
      this.backend = this.protocol.toUpperCase() + ' · Rust'
      // It decodes with FFmpeg. Without that, the browser plays the sound.
      if (usesFFmpeg() && !this.options.drm && navigator.vendor === 'Apple Computer, Inc.') {
        this.sound = new StreamSound(this.video, this.output, signal, () => this.volume)
      }
      const output = new MediaOutput(
        this.video,
        signal,
        (live) => {
          this.session.set_live(live)
          if (!live) this.resetRate()
          this.describe()
        },
        this.wake,
        this.sound,
        policy,
        this.protocol === 'dash',
        this.options.adaptive,
        this.choices,
      )
      this.media = output
      output.distrust = this.distrust
      this.distrust = false
      output.connect(keys)
      // Whoever attaches the keys says what went wrong.
      output.licence = (box) => void keys?.then((ask) => ask?.(box)).catch(() => {})
      const { adaptive, start } = this.options
      const host = new EngineHost(output, this.video, adaptive, this.alternatives)
      const from = this.session.resume() ?? start
      const { response, parts } = this
      this.response = this.parts = undefined
      void host.play(address, from, this.avoided, response, parts).catch((error) => {
        if (signal.aborted) return
        const failure = playbackError(
          error,
          'Could not load the stream. Check the URL and CORS permissions.',
        )
        if (error instanceof UnsupportedSwitch) return this.fail(failure)
        if (error instanceof Rejection && error.source)
          return this.refused(output, error.source, failure)
        if (error?.retryAfter && endpoint)
          return this.fail('Media service requested a later retry.', 'http')
        this.interrupted(failure)
      })
    } catch {
      if (!signal.aborted) {
        const failure = new XvpError('unsupported', 'Could not start Media Source playback.')
        if (this.options.drm) this.fail(failure)
        else this.interrupted(failure)
      }
    }
  }

  tick(refresh?: Refresh) {
    if (this.options.adaptive?.liveTargetSeconds && !this.connection.signal.aborted)
      this.followEdge()
    this.media?.checkPictures?.()
    this.sound?.tick()
    if (!this.managed || this.connection.signal.aborted) return
    this.output.tick(refresh)
    const state = this.output.state
    if (state === 'error') return this.interrupted(this.output.error ?? lost(this.output.message))
    if (state === 'loading') return
    if (!this.ready || this.state === 'reconnecting') {
      clearTimeout(this.opening)
      if (this.protocol !== 'icy')
        this.summary = this.canvas.width + ' × ' + this.canvas.height + '  ·  MPEG-TS  ·  Live'
      this.apply(this.session.loaded(performance.now()))
    }
    if (state === 'playing' && this.state !== 'playing') this.playingStarted()
    if (state === 'buffering' && this.state === 'playing') this.waiting()
  }

  /** Whether the picture of the last seek is still on its way. */
  get seeking() {
    return (
      this.media?.pendingTarget !== undefined ||
      this.video.seeking ||
      this.state === 'loading' ||
      this.state === 'reconnecting'
    )
  }
  /** Changes with the tracks. */
  get revision() {
    return this.media?.revision
  }
  get tracks() {
    return this.choices.offer(this.media?.tracks ?? [])
  }
  get text() {
    return this.media?.text
  }
  selectTrack(kind: TrackKind, index: number | null) {
    if (this.media?.tracks.length) return this.media.selectTrack(kind, index)
    // The next connection begins with it.
    this.choices.choose(kind, index)
  }

  get videoElement() {
    return this.managed ? undefined : this.video
  }
  get usesWebAudio() {
    return Boolean(this.sound?.active)
  }

  get audioDecoder() {
    return this.sound?.webCodecs ? 'WebCodecs' : 'WASM'
  }
  get live() {
    return !this.closed && this.session.live()
  }
  get ready() {
    return !this.closed && this.session.ready()
  }
  private pastMirrored = 0
  get mirroredResources() {
    return this.pastMirrored + (this.media?.mirroredResources ?? 0)
  }
  /** Whether the application named another address for the same stream. */
  private get alternatives() {
    return this.endpointIndex + 1 < (this.options.endpoints?.length ?? 0)
  }

  get endpointIndex() {
    return this.closed ? this.lastEndpoint : this.session.endpoint()
  }
  get retries() {
    return this.closed ? this.lastAttempts : this.session.attempts()
  }
  get playing() {
    return !this.closed && this.session.requested()
  }
  get needsTick() {
    return (
      this.playing || (this.managed && !this.connection.signal.aborted && this.output.needsTick)
    )
  }
  get position() {
    if (this.managed) return this.output.position
    if (this.failedPosition !== undefined) return this.failedPosition
    // A reconnecting on-demand stream keeps its place on the timeline.
    return (
      this.media?.pendingTarget ??
      ((!this.closed && this.session.resume()) || this.video.currentTime)
    )
  }
  get pictures() {
    return this.media?.pictures
  }
  get programTime() {
    const wall = this.media?.wall
    return wall === undefined ? undefined : wall + this.position * 1000
  }
  get sessionData() {
    return this.media?.sessionData.slice() ?? []
  }
  metadataBetween(start: number, end: number) {
    if (this.closed || this.connection.signal.aborted) return []
    if (this.radioEvents) return readEvents(this.radioEvents, start, end)
    return this.media?.metadataBetween(start, end) ?? []
  }
  /** Whether everything up to the end is here. */
  get loaded() {
    const { buffered } = this.video
    return buffered.length > 0 && buffered.end(buffered.length - 1) > this.duration - 0.5
  }
  get buffered(): readonly BufferedRange[] {
    if (this.closed || this.connection.signal.aborted) return []
    if (this.managed) return this.output.buffered
    const source = this.video.buffered
    // Bound a fragmented browser snapshot, preferring the playhead and
    // forward ranges. Remote seekable history may still need a download.
    const count = Math.min(source.length, 128)
    const first =
      source.length === count
        ? 0
        : Math.min(source.length - count, nextRange(source, this.video.currentTime))
    const ranges: BufferedRange[] = []
    for (let i = first; i < first + count; i++) {
      const start = source.start(i)
      const end = source.end(i)
      if (Number.isFinite(start) && Number.isFinite(end) && end > start) ranges.push({ start, end })
    }
    return ranges
  }
  // MSE can advertise the whole timeline even after eviction. Extend the
  // buffer only where Rust can fetch the missing history from the manifest.
  get liveWindow() {
    if (!this.live || this.peer || this.managed || !this.ready || this.connection.signal.aborted)
      return
    const ranges = this.media ? this.video.buffered : this.video.seekable
    const last = ranges.length - 1
    const remote = this.media?.replayRange
    if (last < 0) return remote
    const start = ranges.start(last)
    const end = ranges.end(last)
    if (remote) {
      if (remote.end < start || remote.start > end) return remote
      return { start: Math.min(start, remote.start), end: Math.max(end, remote.end) }
    }
    if (Number.isFinite(end) && end > start) return { start, end }
    return undefined
  }
  get localHistory(): BufferedRange | undefined {
    if (!this.media || !this.live || !this.ready || this.closed || this.video.seeking) return
    const end = this.video.currentTime
    const ranges = this.video.buffered
    // Include a playhead stopped exactly at the exclusive buffer end.
    let index = nextRange(ranges, end)
    if (index && ranges.end(index - 1) === end) index--
    if (index === ranges.length) return
    const start = replay_start(
      this.options.adaptive?.historySeconds,
      end,
      ranges.start(index),
      ranges.end(index),
    )
    return start === undefined ? undefined : { start, end }
  }

  instantReplay(seconds: number) {
    const history = this.localHistory
    if (!history || !(seconds > 0) || history.end - seconds < history.start) return false
    // A disconnected server window can exclude this buffered island.
    // Avoid the ordinary DVR clamp and never target remote-only media.
    this.relocate(history.end - seconds, history.end)
    return true
  }

  private get liveTarget() {
    return this.media?.distance ?? this.options.adaptive?.liveTargetSeconds ?? 1.5
  }

  private resetRate() {
    if (!this.options.adaptive?.liveTargetSeconds || this.closed) return
    this.session.live_rate(0, 0, 0, 0)
    if (this.catchingUp) this.video.playbackRate = this.video.defaultPlaybackRate
    this.catchingUp = false
  }

  private followEdge() {
    const video = this.video
    if (
      !this.following ||
      this.state !== 'playing' ||
      video.seeking ||
      video.defaultPlaybackRate !== 1
    )
      return this.resetRate()
    const range = this.liveWindow
    if (!range) return this.resetRate()
    const position = video.currentTime
    // Measure contiguous headroom at the playhead. A later buffered island
    // or an advertised DVR interval cannot protect us from starvation.
    const ranges = video.buffered
    const i = nextRange(ranges, position)
    const ahead = i < ranges.length && ranges.start(i) <= position ? ranges.end(i) - position : 0
    const rate = this.session.live_rate(
      performance.now(),
      this.liveTarget,
      range.end - position,
      ahead,
    )
    const accelerating = rate > 1
    if (this.catchingUp !== accelerating) video.playbackRate = rate
    this.catchingUp = accelerating
  }

  notifyNetworkChange() {
    return this.ready && !this.options.drm && !!this.media?.notifyNetworkChange()
  }

  goLive(secondsBehind?: number) {
    const range = this.liveWindow
    if (!range) return false
    this.seek(range.end - (secondsBehind ?? this.liveTarget))
    this.following = secondsBehind === undefined
    return true
  }
  get navigationDuration() {
    return this.media?.presentationDuration ?? this.duration
  }
  get duration() {
    if (this.live) return 0
    return Number.isFinite(this.video.duration) ? this.video.duration : this.length
  }
  /** Bits per second that the network carried lately, once that is known. */
  get bandwidth() {
    return this.media?.speed || undefined
  }
  get dropped() {
    if (this.managed) return this.output.dropped
    return this.video.getVideoPlaybackQuality().droppedVideoFrames
  }
  get presented() {
    if (this.managed) return this.output.presented
    return this.video.getVideoPlaybackQuality().totalVideoFrames - this.dropped
  }
  setVolume(value: number) {
    this.volume = value
    if (this.managed) this.output.setVolume(value)
    this.sound?.setVolume(value)
    this.video.volume = value
    this.video.muted = value === 0 || Boolean(this.sound?.active)
  }
  changeRate(rate: number) {
    if (this.peer) return
    this.resetRate()
    if (this.managed) this.output.changeRate(rate)
    this.video.defaultPlaybackRate = rate
    this.video.playbackRate = rate
  }
  seek(seconds: number) {
    if (!this.ready || !Number.isFinite(seconds)) return
    const range = this.liveWindow
    if (this.live && !range) return
    const min = range?.start ?? 0
    // Avoid landing at the exclusive end of the last decoded buffer.
    const max = range ? range.end - 0.1 : this.duration
    this.relocate(Math.max(min, Math.min(seconds, max)), max)
  }

  // A paused native HEVC seek can complete in WebKit while canvas reads
  // still return the old picture. Ask for the new presentation before
  // changing currentTime. A queued pre-pause callback can arrive first.
  private observeSeek() {
    this.releaseSeekFrame?.()
    const video = this.video
    if (
      this.audioOnly ||
      !this.localSource ||
      !video.paused ||
      typeof video.requestVideoFrameCallback !== 'function'
    )
      return
    const presented = () => {
      if (this.releaseSeekFrame !== release) return
      if (video.paused && video.seeking) {
        id = video.requestVideoFrameCallback(presented)
        return
      }
      this.releaseSeekFrame = undefined
      this.wake()
    }
    let id = video.requestVideoFrameCallback(presented)
    const release = () => {
      video.cancelVideoFrameCallback(id)
      this.releaseSeekFrame = undefined
    }
    this.releaseSeekFrame = release
  }

  private relocate(target: number, max: number) {
    if (this.live) {
      this.following = false
      this.resetRate()
    }
    this.observeSeek()
    // The browser pauses at the end by itself, before the word about it is here.
    const over = this.playing && this.video.ended && target < max
    if (this.media) this.media.startAt(target)
    else this.video.currentTime = target
    this.session.relocate(target)
    if (this.state === 'ended' && target < max) {
      this.session.repositioned()
      this.state = this.session.state()
    }
    if (over) this.startVideo(this.connection.signal)
    // Somebody who paused and lost the connection gets the picture there, once it is back.
    this.apply(this.session.revisit(target))
  }

  toggle() {
    if (!this.closed) this.apply(this.session.toggle(performance.now()))
  }

  private waiting() {
    this.session.waiting()
    this.state = this.session.state()
    this.wake()
  }

  private playingStarted() {
    const monitor = this.session.playing(performance.now(), this.position)
    this.state = this.session.state()
    this.wake()
    if (monitor) this.monitorProgress()
  }

  private monitorProgress() {
    if (this.watchdog !== undefined) return
    this.watchdog = window.setInterval(() => {
      if (this.session.stalled(performance.now(), this.position))
        this.interrupted(new XvpError('timeout', 'Stream stalled.'))
    }, 500)
  }

  private stopMonitoring() {
    clearInterval(this.watchdog)
    this.watchdog = undefined
  }

  /** What a decoder most likely gave up on before it showed anything. A browser
   * does not tell whether that was the picture or the sound, so take turns. */
  private culprit() {
    if (this.ready || !this.media) return
    const [picture, sound] = this.media.begun
    if (this.media.distrust) this.failures++
    return this.failures % 2 ? (picture ?? sound) : (sound ?? picture)
  }

  /** Load a piece of media again after the browser refused it. If it was not a
   * bad copy in a cache, do without it. */
  private refused(output: MediaOutput, source: Source, error: Error) {
    if (output.distrust) this.avoided.push(source)
    this.distrust = true
    const action = this.session.refused(this.position)
    if (action === StreamAction.Open) this.disconnect()
    this.apply(action, error)
  }

  private interrupted(error: Error) {
    if (this.closed || this.connection.signal.aborted) return
    // A new connection would bring the same media.
    if (error instanceof NeedsFFmpeg) return this.fail(error)
    if (this.peer)
      return this.fail('Media stream stopped progressing. Check the connection.', 'network')
    // Never reconnect a receiver by replacing the element behind its picker.
    if (this.cast) return this.fail('Public video stopped progressing.', 'network')
    const endpoints = this.options.endpoints
    const now = performance.now()
    const failure = error instanceof XvpError ? error : undefined
    const status = failure?.status
    const silent = failure?.code === 'timeout'
    const action = endpoints
      ? this.session.interrupted_with_backup(
          now,
          status,
          this.position,
          silent,
          endpoints.length - 1,
        )
      : this.session.interrupted(now, status, this.position)
    this.apply(action, error)
  }

  /** The viewer can press play before there is an output. */
  private startOutput() {
    if (this.playing && !this.output.playing) this.output.toggle()
  }

  // Rust commits the transition first. Browser callbacks can then observe
  // the correct intent even if starting or stopping output emits an event.
  private apply(action: StreamAction, error?: Error) {
    this.state = this.session.state()
    const { signal } = this.connection
    switch (action) {
      case StreamAction.Play:
        // Live playback can stall before the first playing event. Once a
        // finite stream has retried, Rust needs the same progress samples
        // to reset backoff, but only live stalls trigger a reconnect.
        if (this.live || this.retries > 0) this.monitorProgress()
        if (this.managed) {
          this.startOutput()
        } else {
          this.sound?.resume()
          this.message = ''
          const wait = this.pausedAt + PAUSE_SETTLES - performance.now()
          if (wait > 0) this.starting = window.setTimeout(() => this.startVideo(signal), wait)
          else this.startVideo(signal)
        }
        break
      case StreamAction.Pause:
        this.resetRate()
        this.cancelStart()
        this.stopMonitoring()
        if (this.managed && this.output.playing) this.output.toggle()
        else if (!this.managed && !this.video.paused) {
          this.video.pause()
          this.pausedAt = performance.now()
        }
        break
      case StreamAction.Disconnect:
        clearTimeout(this.retry)
        this.disconnect()
        break
      case StreamAction.Wait:
        this.disconnect()
        this.retry = window.setTimeout(() => {
          if (!this.closed) this.apply(this.session.retry(performance.now()))
        }, this.session.delay_ms())
        break
      case StreamAction.Open: {
        const { defaultPlaybackRate } = this.video
        this.video = this.createVideo()
        this.setVolume(this.volume)
        this.changeRate(defaultPlaybackRate)
        this.connection = new AbortController()
        void this.open()
        break
      }
      case StreamAction.Fail:
        return this.fail(error ?? 'Stream playback failed.')
      case StreamAction.Exhausted:
        return this.fail(
          new XvpError(
            error instanceof XvpError ? error.code : 'network',
            'Reconnect limit reached. Open the stream again later.',
            { status: error instanceof XvpError ? error.status : undefined, cause: error },
          ),
        )
    }
    this.wake()
  }

  private startVideo(signal: AbortSignal) {
    this.starting = undefined
    if (signal.aborted) return
    // A muted element can start even when its separate audio clock cannot.
    if (this.sound?.blocked) {
      this.message = NEEDS_GESTURE
      return this.toggle()
    }
    const attempt = this.video.play()
    this.playRequest = attempt
    attempt.catch((error) => {
      if (signal.aborted || this.playRequest !== attempt || !this.playing) return
      if (error?.name === 'NotAllowedError') {
        this.message = NEEDS_GESTURE
        this.toggle()
      } else this.fail('Playback could not start.')
    })
  }

  private cancelStart() {
    clearTimeout(this.starting)
    this.starting = this.playRequest = undefined
  }

  private fail(reason: Error | string, code: ErrorCode = 'media') {
    if (this.closed) return
    const error = typeof reason === 'string' ? new XvpError(code, reason) : playbackError(reason)
    if (error instanceof XvpError) this.error = error
    if (this.browserFile) this.failedPosition = this.video.currentTime
    this.message = error.message
    this.state = 'error'
    this.close()
    this.wake()
  }

  private disconnect(reason?: DOMException) {
    if (this.connection.signal.aborted) return
    this.resetRate()
    this.releaseSeekFrame?.()
    this.connection.abort(reason)
    // Keys and receivers stay tied to their element.
    const tied = this.options.drm || this.cast
    this.cast = undefined
    this.cancelStart()
    this.sound = undefined
    this.pastMirrored = this.mirroredResources
    this.media = undefined
    this.radioEvents?.free()
    this.radioEvents = undefined
    clearTimeout(this.opening)
    this.stopMonitoring()
    if (this.managed) this.output.close(reason)
    this.video.pause()
    if (this.peer) this.video.srcObject = null
    this.video.removeAttribute('src')
    this.video.load()
    this.video.remove()
    if (!tied) this.options.elements?.give(this.video)
    if (this.objectURL) {
      URL.revokeObjectURL(this.objectURL)
      this.objectURL = undefined
    }
  }

  close(reason?: DOMException) {
    if (this.closed) return
    this.lastAttempts = this.retries
    this.lastEndpoint = this.endpointIndex
    this.closed = true
    clearTimeout(this.retry)
    this.disconnect(reason)
    this.session.free()
  }
}
