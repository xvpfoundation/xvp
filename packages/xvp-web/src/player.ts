import type { ReadyFile } from './ahead'
import { XvpError, playbackError } from './errors'
import { NEEDS_GESTURE } from './elements'
import { VideoRetirement } from './shutdown'
import { checkedCurve } from './compression'
import { prepareFiles } from './files'
import { isProgram } from './sequence'
import { decodeRadio } from './radio'
import type { RequestPolicy } from './requests'
import { resolveFile, type Source } from './source'
import {
  NeedsFFmpeg,
  prepareCodecs,
  releaseCodecs,
  SourceReadError,
  usesFFmpeg,
  WorkerFailure,
  type Track,
} from './codecs'
import { soundReader } from './sound'
import { SilenceScan, Transport } from '../generated/files.js'
import { load_deadline_ms } from '../generated/xvp.js'
import { decoderName, inspect, nextDecoder, type Media } from './media'
import { paintFrame, type Refresh } from './display'
import { Plane } from './plane'
import { TrackMix } from './mix'
import { checkFilm, type FieldOrder } from './film'
import { Equalizer } from './equalizer'
import { VideoOutputs } from './video-outputs'
import { PictureFilter } from './video-filter'
import { Reverse } from './reverse'
import { adjustable } from './pitch'
import { Voices } from './voice'
import { Segment, type ExternalAudio } from './segment'
import type {
  DynamicRange,
  BufferedRange,
  OpenOptions,
  SilenceOptions,
  RandomAccessSource,
  State as SessionState,
  TrackKind,
  Rendition,
} from './sdk'
import { anySignal } from './signals'

export type State = Exclude<SessionState, 'idle'>

class AudioGraph {
  readonly gain: GainNode
  readonly equalizer: Equalizer
  readonly mix: TrackMix
  readonly voices: Voices

  constructor(readonly context: AudioContext) {
    this.gain = context.createGain()
    this.equalizer = new Equalizer(context, context.createGain(), this.gain)
    this.mix = new TrackMix(context, this.equalizer.input)
    this.voices = new Voices(context, () => this.mix.input)
    this.gain.connect(context.destination)
  }
}

/** Owns one playback session. A seek replaces the segment, while opening a
 * different source also replaces the clock, metadata and decoder plan. */
export class Player {
  // An SDK host can play a whole queue through an HTMLMediaElement.
  // Leave the managed output clock unallocated until it has a consumer.
  readonly outputs: VideoOutputs
  private device?: AudioGraph
  private get graph() {
    return (this.device ??= new AudioGraph(new AudioContext()))
  }
  get audio() {
    return this.graph.context
  }
  get gain() {
    return this.graph.gain
  }
  get spatialModel() {
    return this.device?.mix.spatialModel
  }
  get mix() {
    return this.graph.mix
  }
  private get voices() {
    return this.graph.voices
  }
  get equalizer() {
    return this.graph.equalizer
  }
  closeAudio() {
    this.retiredVideo.close()
    return this.device?.context.close() ?? Promise.resolve()
  }

  private calibration?: { seconds: number; events: AbortController }

  get calibratedLatency() {
    return this.calibration?.seconds
  }

  calibrate(seconds: number | null) {
    if (this.transport && !this.transport.calibrate(seconds ?? undefined))
      throw new RangeError('Choose an output delay from 0 to 0.4 seconds.')
    this.calibration?.events.abort()
    this.calibration = undefined
    if (seconds === null) return
    const events = new AbortController()
    this.calibration = { seconds, events }
    const clear = () => {
      if (events.signal.aborted) return
      this.calibrate(null)
      this.wake()
    }
    // A changed system default may retain the same sink ID. Be
    // conservative on device changes without enumerating any devices.
    this.audio.addEventListener('sinkchange', clear, { signal: events.signal })
    navigator.mediaDevices?.addEventListener('devicechange', clear, { signal: events.signal })
  }

  private delay = 0
  private transport?: Transport
  private openRequest?: AbortController
  private segment?: Segment
  private readonly retiredVideo = new VideoRetirement()
  private reverse?: Reverse
  private selection?: AbortController
  private external?: ExternalAudio
  externalAudioLost = false

  get externalAudio() {
    return Boolean(this.external)
  }
  /** A native movie cannot reproduce the decoded track or its processing. */
  get needsProcessing() {
    return Boolean(
      this.film ||
      this.reversing ||
      this.outputs.active ||
      this.filter.active ||
      this.external ||
      this.pitch ||
      this.delay ||
      this.compression ||
      this.calibration ||
      this.device?.mix.active ||
      this.device?.equalizer.active,
    )
  }
  get sound() {
    return this.external?.media ?? this.media
  }

  private clearExternal() {
    this.external?.media.plan.free()
    this.external = undefined
    this.externalAudioLost = false
  }

  async setExternalAudio(
    source: Blob | RandomAccessSource | string | null,
    policy?: RequestPolicy,
    cancel?: AbortSignal,
  ) {
    if (!this.media?.video || this.live || this.reversing)
      throw new Error('Open a managed video file first.')
    cancel?.throwIfAborted()
    this.selection?.abort()
    if (source !== null) {
      const request = (this.selection = new AbortController())
      const signal = anySignal([request.signal, AbortSignal.timeout(15000), cancel])
      const file = await resolveFile(source, signal, policy)
      signal.throwIfAborted()
      const media = await inspect(file, signal, { forceSoftware: this.forceSoftware })
      if (signal.aborted || !media.audioDecoder) {
        media.plan.free()
        signal.throwIfAborted()
        if (media.audio && !usesFFmpeg()) throw new NeedsFFmpeg()
        throw new Error('External source has no playable audio.')
      }
      this.clearExternal()
      this.external = { file, media }
    } else {
      const changed = this.externalAudio
      this.clearExternal()
      if (!changed) return
    }
    this.resetTrackMix()
    this.seek(this.position)
  }

  private forceSoftware = false
  private file?: Source
  private speed = 1
  // Semitones from the recording, or null to let the pitch follow the speed.
  private pitch: number | null = 0
  private compression?: DynamicRange
  private film: FieldOrder | null = null
  private quiet = false
  private waiting?: number
  // Zero of the system clock, in milliseconds, while it replaces the audio clock.
  private since?: number
  private audioStop?: number
  private lastConsumption?: number
  private timeout?: number
  private reopening?: number
  private lastRetries = 0
  private ctx: CanvasRenderingContext2D
  readonly filter: PictureFilter
  /** Shows what a canvas cannot. Hide or settle it before reading the canvas. */
  readonly plane: Plane
  media?: Media
  state: State = 'loading'
  message = ''
  /** What the viewer misses while the rest of the file plays. */
  get warning() {
    const media = this.media
    if (!media?.audio || media.audioDecoder || this.external) return ''
    const { codec } = media.audio
    const sound = codec ? codec.toUpperCase() + ' audio' : 'the sound of this file'
    const reason = usesFFmpeg()
      ? 'Cannot decode ' + sound + '.'
      : sound[0]!.toUpperCase() + sound.slice(1) + ' needs FFmpeg, which is turned off.'
    return 'Playing without sound. ' + reason
  }
  error?: XvpError
  presented = 0
  /** Whether a window outside of the page takes its pictures from the canvas. */
  elsewhere = false
  /** The pictures presented before the last seek to another place. */
  private outdated = 0
  dropped = 0

  constructor(
    canvas: HTMLCanvasElement,
    private readonly wake: () => void,
    private readonly consumed?: () => void,
    private readonly flush?: () => void,
    context?: AudioContext,
  ) {
    if (context) this.device = new AudioGraph(context)
    // Whoever brings a context has started it in a press.
    this.pressed = Boolean(context)
    const ctx = canvas.getContext('2d', { alpha: false })
    if (!ctx) throw new Error('Canvas rendering is unavailable.')
    this.ctx = ctx
    this.filter = new PictureFilter(ctx, wake)
    this.outputs = new VideoOutputs(canvas, () => this.filter.source)
    this.plane = new Plane(canvas, (frame) => paintFrame(ctx, frame, this.media?.geometry))
  }

  get canvas() {
    return this.ctx.canvas
  }
  get source() {
    return this.file
  }
  get tracks(): Rendition[] {
    const media = this.media
    if (!media) return []
    const choices: Rendition[] = media.audioTracks.map((track) => ({
      ...track,
      kind: 'audio',
      bandwidth: 0,
      selected: !this.external && track.index === media.audioIndex,
    }))
    if (media.videoTracks.length > 1)
      for (const track of media.videoTracks)
        choices.push({
          ...track,
          kind: 'video',
          bandwidth: 0,
          selected: track.index === media.videoIndex,
        })
    return choices
  }

  async selectTrack(kind: TrackKind, index: number | null) {
    const file = this.file
    const media = this.media
    if (!file || !media || (kind !== 'audio' && kind !== 'video'))
      throw new RangeError('No file track is available.')
    const video = kind === 'video'
    const choices = video ? media.videoTracks : media.audioTracks
    const selected = index ?? choices[0]?.index
    if (selected === undefined || !choices.some((track) => track.index === selected))
      throw new RangeError('Unknown file ' + kind + ' track.')
    this.selection?.abort()
    if (selected === (video ? media.videoIndex : media.audioIndex)) {
      if (!video) {
        if (this.external) await this.setExternalAudio(null)
        this.externalAudioLost = false
      }
      return
    }
    const request = (this.selection = new AbortController())
    const signal = anySignal([request.signal, AbortSignal.timeout(15000)])
    const next = await inspect(file, signal, {
      audioIndex: video ? media.audioIndex : selected,
      forceSoftware: this.forceSoftware,
      videoIndex: video ? selected : media.videoIndex,
    })
    next.toneMapping = media.toneMapping
    next.tags = media.tags
    next.artwork = media.artwork
    if (signal.aborted || !(video ? next.videoDecoder : next.audioDecoder)) {
      next.plan.free()
      signal.throwIfAborted()
      throw usesFFmpeg()
        ? new Error('Unsupported ' + kind + ' track.')
        : new NeedsFFmpeg(kind + ' track')
    }
    if (video) {
      this.film = null
      media.services?.close()
    } else {
      this.resetTrackMix()
      this.clearExternal()
      next.services = media.services
      next.subtitles = media.subtitles
    }
    this.media?.plan.free()
    this.media = next
    this.seek(this.position)
  }

  live = false
  get ready() {
    return Boolean(this.media)
  }
  /** Whether the canvas shows a picture of the open source. Closing clears it. */
  get pictured() {
    return Boolean(this.transport) && this.presented > 0
  }
  /** Whether that picture is from the current position, and not from before a seek. */
  get settled() {
    return this.pictured && this.presented > this.outdated
  }
  setVolume(value: number) {
    this.quiet = value === 0
    // Muted pictures leave the music of another app alone.
    if (this.playing || this.audio.state === 'running') this.claimSound()
    this.gain.gain.setTargetAtTime(value, this.audio.currentTime, 0.01)
    if (this.since === undefined) return this.awaitSound()
    this.joinSound()
    if (this.since !== undefined && !this.quiet) this.audio.resume().catch(() => {})
  }

  // Seconds on the clock that times the sound. The audio clock can start while
  // the system clock stands in for it, so read one or the other.
  private get now() {
    if (this.since === undefined) return this.audio.currentTime
    return (performance.now() - this.since) / 1000
  }
  private get running() {
    return this.since !== undefined || this.audio.state === 'running'
  }

  /** An iPhone mutes Web Audio with its ring switch, and stops it while the browser is in
   * the background, until the page says that it plays media. A page that chose something
   * else keeps that. */
  claimSound() {
    const { audioSession } = navigator as Navigator & { audioSession?: { type: string } }
    if (!this.quiet && audioSession?.type === 'auto') audioSession.type = 'playback'
  }

  /** Whether the viewer has pressed something to start the sound. */
  private pressed: boolean
  /** Whether the browser lets sound start, however long its device takes. Most only want the
   * page to have been used before. Safari wants a press, and a drop is none. */
  private get permitted() {
    const { userActivation, vendor } = navigator
    if (!userActivation) return true
    if (!userActivation.hasBeenActive) return false
    return vendor !== 'Apple Computer, Inc.' || (this.pressed ||= userActivation.isActive)
  }

  /** Start the audio clock while a tap is handled. Safari forgets the tap after a few
   * seconds, and a source can take longer than that to open. */
  unlock() {
    if (navigator.vendor !== 'Apple Computer, Inc.' || navigator.userActivation?.isActive === false)
      return
    this.pressed ||= Boolean(navigator.userActivation?.isActive)
    this.claimSound()
    void this.audio.resume().catch(() => {})
  }

  /** A browser holds the audio clock until the viewer first uses the page. It
   * lets muted pictures play, so they follow the system clock until there is
   * something to hear. */
  private awaitSound() {
    clearTimeout(this.waiting)
    // A system can also stop the sound of a page while it plays.
    this.audio.onstatechange ??= () => {
      if (this.audio.state === 'suspended') this.awaitSound()
    }
    const held = () =>
      this.playing && !this.live && this.since === undefined && this.audio.state !== 'running'
    if (this.audio.state === 'running') this.pressed = true
    if (!held()) return
    // After a click the device may only be slow to start, as over Bluetooth.
    const { permitted } = this
    this.waiting = window.setTimeout(
      () => {
        if (!held()) return
        if (this.quiet) {
          this.since = performance.now() - this.audio.currentTime * 1000
          this.audio.addEventListener('statechange', this.joinSound)
        } else if (this.audio.state === 'suspended') {
          this.message = NEEDS_GESTURE
          // After a click, sound that starts late still starts playback.
          if (!this.permitted) this.toggle()
        }
        this.wake()
      },
      this.quiet || !permitted ? 300 : 3000,
    )
  }

  private readonly joinSound = () => {
    if (this.quiet || this.since === undefined || this.audio.state !== 'running') return
    this.audio.removeEventListener('statechange', this.joinSound)
    const { position } = this
    this.since = undefined
    // Queued sound was let go, and the clocks differ.
    if (this.playing && !this.reverse) this.seek(position)
  }
  get duration() {
    return this.media?.duration ?? 0
  }
  get position() {
    return this.reverse?.position ?? this.transport?.position(this.now) ?? 0
  }
  get contentFps() {
    return this.segment?.queue.content_fps()
  }
  get refreshHz() {
    if (this.state === 'playing' && !this.reversing && this.media?.video)
      return this.transport?.refresh_hz()
    return undefined
  }
  matchDisplayRate(modes: Float64Array) {
    return this.segment?.queue.matching_rate(this.speed, modes)
  }
  /** Whether everything up to the end is here. */
  get loaded() {
    return !this.file || !('cache' in this.file) || this.file.cache.loaded
  }

  get buffered(): readonly BufferedRange[] {
    const ranges: BufferedRange[] = []
    if (!this.transport || !this.segment) return ranges
    const bounds = this.segment.queue.buffered(this.transport, this.now)
    for (let i = 0; i < bounds.length; i += 2)
      ranges.push({ start: bounds[i]!, end: bounds[i + 1]! })
    return ranges
  }
  /** What decodes the file now, for the playback information. */
  get decoder() {
    const media = this.reverse?.media ?? this.media
    return media ? decoderName(media) : ''
  }

  get reversing() {
    return Boolean(this.reverse)
  }
  get playing() {
    return this.reversing || (this.transport?.requested() ?? false)
  }
  /** Whether the picture of the last seek is still on its way. */
  get seeking() {
    return this.state === 'loading' || this.state === 'buffering'
  }
  get retries() {
    return this.transport?.reader_retries() ?? this.lastRetries
  }
  // Paused media can still be priming a seek or draining calibrated output.
  get needsTick() {
    return this.reverse?.needsTick ?? this.transport?.needs_tick() ?? this.state === 'loading'
  }

  private fail(reason: unknown) {
    const error = playbackError(reason, 'Could not read this video. Try an H.264 MP4 file.')
    if (error instanceof XvpError) this.error = error
    this.message = error.message
    this.close()
    this.state = 'error'
    // Nothing will seek until another source opens. Keep no worker waiting.
    releaseCodecs()
    this.wake()
  }

  close(reason?: DOMException) {
    this.reverse?.dispose(false, undefined, reason)
    this.reverse = undefined
    this.calibrate(null)
    this.plane.hide()
    this.outputs.clear()
    this.filter.reset()
    this.film = null
    this.lastRetries = this.retries
    clearTimeout(this.timeout)
    clearTimeout(this.reopening)
    this.reopening = undefined
    this.selection?.abort(reason)
    this.openRequest?.abort(reason)
    this.openRequest = undefined
    // A replacement may occur between the two transfers of a join
    // refill. Give the worker the same bounded drain as a file seek.
    // The following open calls close again with no current segment.
    const segment = this.segment
    if (segment && !reason && !this.live) {
      this.retiredVideo.replace((signal) => segment.dispose(signal))
    } else {
      if (reason || segment) this.retiredVideo.close()
      segment?.dispose(reason)
    }
    this.segment = undefined
    this.transport?.free()
    this.transport = undefined
    this.resetTrackMix()
    this.clearExternal()
    this.media?.services?.close()
    this.media?.plan.free()
    this.media = undefined
    if (this.file && 'cache' in this.file) this.file.cache.close()
    this.file = undefined
    this.delay = 0
    this.device?.equalizer.set('flat')
    this.live = false
    this.ctx.clearRect(0, 0, this.ctx.canvas.width, this.ctx.canvas.height)
  }

  openRadio(
    address: string,
    policy: RequestPolicy | undefined,
    publish: (start: number, title: string) => void,
    failed: (error: Error & { status?: number }) => void,
  ) {
    this.close()
    this.presented = this.dropped = this.outdated = 0
    this.state = 'loading'
    this.live = true
    this.transport = Transport.radio()
    this.transport.rate(this.now, this.speed)
    // Unlike interleaved TS the reader can wait for audio queue space.
    const segment = (this.segment = new Segment(this.transport.seek(0), 0, this.wake, 0))
    segment.sound(this.pitch, this.speed)
    void decodeRadio(address, policy, segment, publish).catch((error) => {
      if (!segment.lifetime.signal.aborted) failed(error)
    })
    this.wake()
  }

  openBroadcast(
    address: string,
    allowPlatform: boolean,
    selected: () => void,
    rejected: () => void,
    policy?: RequestPolicy,
  ) {
    this.close()
    this.presented = this.dropped = this.outdated = 0
    this.state = 'loading'
    this.live = true
    this.transport = new Transport()
    this.transport.rate(this.now, this.speed)
    const segment = (this.segment = new Segment(this.transport.seek(0), 0, this.wake))
    segment.sound(this.pitch, this.speed)
    void segment
      .receive(
        address,
        allowPlatform,
        selected,
        () => {
          if (!segment.lifetime.signal.aborted) rejected()
        },
        policy,
      )
      .catch((error) => {
        if (!segment.lifetime.signal.aborted) this.fail(error)
      })
    this.wake()
  }

  async open(
    file: Blob | RandomAccessSource | string,
    software = false,
    policy?: RequestPolicy,
    start?: { seconds: number },
    toneMapping = false,
    response?: OpenOptions['response'],
    ready?: ReadyFile,
  ) {
    this.forceSoftware = software || toneMapping
    this.close()
    this.lastRetries = 0
    this.presented = this.dropped = this.outdated = 0
    this.message = ''
    this.error = undefined
    this.state = 'loading'
    this.wake()
    const request = (this.openRequest = new AbortController())
    this.timeout = window.setTimeout(
      () => this.fail(new XvpError('timeout', 'Opening the file timed out.')),
      load_deadline_ms(),
    )
    try {
      // Beside the first bytes of the file, not after them.
      prepareFiles().catch(() => {})
      if (!this.forceSoftware) prepareCodecs(file as Source | string)
      const source = ready?.source ?? (await resolveFile(file, request.signal, policy, response))
      request.signal.throwIfAborted()
      this.file = source
      const { forceSoftware } = this
      const media = ready?.media ?? (await inspect(source, request.signal, { forceSoftware }))
      if (request.signal.aborted) return media.plan.free()
      if (toneMapping && media.videoDecoder !== 'software') {
        media.plan.free()
        throw new XvpError('unsupported', 'Tone mapping requires a software video decoder.')
      }
      media.toneMapping = toneMapping
      this.media = media
      // Size the shared network window from the average bit rate.
      if ('address' in source && 'cache' in source && media.duration > 0)
        source.cache.budget(source.size / media.duration)
      this.transport =
        !media.video && isProgram(source)
          ? Transport.web_audio_sequence(this.duration)
          : Transport.web_audio_file(this.duration, Boolean(media.video))
      this.transport.rate(this.now, this.speed)
      this.seek(start?.seconds ?? 0)
    } catch (error) {
      if (!request.signal.aborted)
        this.fail(
          typeof file === 'string' && (!(error instanceof Error) || error instanceof TypeError)
            ? new XvpError(
                'network',
                'Could not read the URL. Check the address, network and CORS permissions.',
                { cause: error },
              )
            : error,
        )
    } finally {
      request.abort()
    }
  }

  synchronize(start?: number) {
    const segment = this.segment
    const clock = this.transport
    if (!segment || !clock) return
    segment.join =
      start === undefined
        ? undefined
        : () => this.running && segment.queue.align_join(clock, (performance.now() - start) / 1000)
  }

  seek(seconds: number) {
    if (!this.media || !this.file || !this.transport || !Number.isFinite(seconds)) return
    if (seconds !== this.position) this.outdated = this.presented
    this.reverse?.dispose()
    this.reverse = undefined
    clearTimeout(this.timeout)
    this.outputs.invalidate()
    this.filter.invalidate()
    this.retiredVideo.replace((reason) => this.segment?.dispose(reason))
    const epoch = this.transport.seek(seconds)
    const segment = (this.segment = new Segment(
      epoch,
      this.position,
      this.wake,
      this.media.origin,
      this.flush,
    ))
    this.state = this.transport.state()
    this.wake()
    // Drop stale output immediately but keep the one pending connection
    // deadline. Its callback reads the latest position, even while paused.
    if (this.reopening !== undefined) return
    const fail = (e: unknown) => {
      if (!segment.lifetime.signal.aborted) this.fail(e)
    }
    this.timeout = window.setTimeout(
      () => fail(new XvpError('timeout', 'Timed out waiting for decoded frames.')),
      load_deadline_ms(),
    )
    const recover = (track: Track, error: unknown) => {
      if (!segment.lifetime.signal.aborted) this.decoderFailure(track, error)
    }
    segment
      .decode(
        this.file,
        this.media,
        recover,
        this.delay,
        this.external,
        this.pitch,
        this.speed,
        this.film,
        this.compression,
      )
      .catch(fail)
  }

  setAudioDelay(seconds: number) {
    if (!this.sound?.audioDecoder) throw new Error('Open a file with playable audio first.')
    if (!Number.isFinite(seconds) || Math.abs(seconds) > 0.2)
      throw new RangeError('Audio delay must be within 200 ms.')
    if (this.delay === seconds) return
    this.delay = seconds
    this.seek(this.position)
  }

  setInverseTelecine(order: FieldOrder | null) {
    if (!this.media || this.reversing) throw new Error('Open a managed video file first.')
    if (order !== null) checkFilm(this.media, order)
    if (order === this.film) return
    this.film = order
    this.seek(this.position)
  }

  playReverse() {
    if (this.film) throw new Error('Disable inverse telecine before reversing playback.')
    if (
      this.reversing ||
      !this.media?.video ||
      !this.file ||
      this.live ||
      this.reopening !== undefined ||
      !['playing', 'paused', 'ended'].includes(this.state)
    )
      throw new Error('Open a seekable video file first.')
    if (this.playing) this.toggle()
    if (!this.media || !this.transport) throw new Error('Cannot pause the forward decoder.')
    const { file, media, position } = this
    if (position <= 0) return Promise.resolve(true)
    this.selection?.abort()
    this.retiredVideo.replace((reason) => this.segment?.dispose(reason))
    this.segment = undefined
    clearTimeout(this.timeout)
    this.outputs.invalidate()
    this.filter.invalidate()
    this.state = 'buffering'
    return new Promise<boolean>((resolve, reject) => {
      this.reverse = new Reverse(file, media, position, this.wake, resolve, reject)
      this.wake()
    })
  }

  private silence?: AbortController
  async scanSilence(
    { thresholdDb = -50, minimum = 0.5, signal: external }: SilenceOptions,
    jump: (target: number) => void,
  ) {
    const media = this.sound
    const file = this.external?.file ?? this.file
    const segment = this.segment
    if (
      !media?.audioDecoder ||
      !file ||
      !segment ||
      this.live ||
      !['playing', 'paused'].includes(this.state)
    )
      throw new Error('Open a managed file with audio first.')
    if (!Number.isFinite(thresholdDb) || !Number.isFinite(minimum))
      throw new RangeError('Invalid silence detection settings.')
    const start = this.position
    const duration = Math.min(this.duration, media.duration)
    if (start >= duration) return false
    const request = new AbortController()
    const signal = anySignal([
      segment.lifetime.signal,
      request.signal,
      AbortSignal.timeout(10000),
      external,
    ])
    signal.throwIfAborted()
    const scan = new SilenceScan(media.origin, start, duration, thresholdDb, minimum)
    this.silence?.abort()
    this.silence = request
    try {
      const reader = soundReader(file, media, media.origin + start, signal)
      try {
        let bytes = 0
        for (let i = 0; i < 4096; i++) {
          const { value, done } = await reader.read()
          signal.throwIfAborted()
          if (done) break
          bytes += value.samples.byteLength
          if (bytes > 32 * 1024 * 1024) break
          if (scan.push(value.timestamp, value.rate, value.channels, value.samples)) break
        }
      } finally {
        await reader.cancel().catch(() => {})
      }
      signal.throwIfAborted()
      const target = scan.target()
      if (target === undefined || target <= this.position || this.segment !== segment) return false
      jump(target)
      return true
    } finally {
      if (this.silence === request) this.silence = undefined
      request.abort()
      scan.free()
    }
  }

  step(direction: -1 | 1) {
    this.silence?.abort()
    const queue = this.segment?.queue
    const clock = this.transport
    if (
      !this.media?.video ||
      !queue ||
      !clock ||
      !['playing', 'paused', 'ended'].includes(this.state)
    )
      return false
    if (this.playing) {
      this.toggle()
      // The final draw on pause can fail and dispose the segment.
      if (queue !== this.segment?.queue || clock !== this.transport) return false
    }
    if (direction === -1) {
      const target = queue.previous_frame()
      if (target === undefined) return false
      this.seek(target)
    } else {
      if (!queue.step(clock)) return false
      this.tick()
      this.wake()
    }
    return true
  }

  // A lost connection says nothing about a codec. Keep the decoder plan and
  // the play request, let queued media play out and open new readers at the
  // playhead after the wait Rust allows. Both readers can report the same loss.
  private sourceLost(error: SourceReadError) {
    if (!error.lost) return this.fail(error)
    const clock = this.transport
    if (!clock) return
    const delay = clock.reader_failed(performance.now(), error.status)
    if (delay === undefined) return this.fail(error)
    if (this.reopening !== undefined) return
    clearTimeout(this.timeout)
    const timer = window.setTimeout(() => {
      if (this.transport !== clock || this.reopening !== timer) return
      this.reopening = undefined
      if (!clock.reopen_readers(performance.now())) return this.fail(error)
      this.seek(this.position)
    }, delay)
    this.reopening = timer
  }

  private decoderFailure(track: Track, error: unknown) {
    if (track === 'audio' && this.external) {
      const next =
        error instanceof SourceReadError ? undefined : nextDecoder(this.external.media, track)
      if (next?.audioDecoder) this.external.media = next
      else {
        this.clearExternal()
        this.externalAudioLost = true
        this.resetTrackMix()
      }
      return this.seek(this.position)
    }
    if (error instanceof SourceReadError) return this.sourceLost(error)
    if (error instanceof WorkerFailure) {
      if (!this.transport?.restart_reader()) return this.fail(error)
      return this.seek(this.position)
    }
    const next = this.media && nextDecoder(this.media, track)
    if (!next) return this.fail(usesFFmpeg() ? error : new NeedsFFmpeg('file', error))
    if (track === 'video' && next.services) {
      next.services.close()
      next.services = undefined
      next.subtitles = next.subtitles.filter((item) => !item.instreamId)
    }
    this.media = next
    this.seek(this.position)
  }

  toggle() {
    if (this.reverse) return this.seek(this.position)
    this.silence?.abort()
    if (!this.transport) return
    this.wake()
    const settlePicture = this.state === 'playing' && !this.live && this.media?.video
    const replay = this.transport.toggle(this.now)
    if (!this.playing) {
      this.segment?.queue.silence()
      this.state = this.transport.state()
      // A busy tab can pause between display callbacks. Present the queued
      // picture at the frozen clock before a caller can take a snapshot.
      if (settlePicture) this.tick()
      return
    }
    this.message = ''
    this.claimSound()
    if (replay) this.seek(0)
    const clock = this.transport
    this.audio.resume().catch((error) => {
      if (clock === this.transport) this.fail(error)
    })
    this.awaitSound()
  }

  private resetTrackMix() {
    this.pitch = 0
    this.compression = undefined
    this.device?.mix.reset()
  }

  setDynamicRange(value: DynamicRange | null) {
    const track = this.sound?.audio
    if (!track || !this.sound?.audioDecoder || this.live || this.reversing)
      throw new Error('Open a managed audio file first.')
    if (
      value !== null &&
      (track.channels < 1 || track.channels > 8 || track.rate < 8000 || track.rate > 192000)
    )
      throw new Error('Compression requires one to eight channels at 8–192 kHz.')
    const next = value === null ? undefined : checkedCurve(value)
    const previous = this.compression
    if (
      previous?.thresholdDb === next?.thresholdDb &&
      previous?.ratio === next?.ratio &&
      previous?.releaseMs === next?.releaseMs
    )
      return
    this.compression = next
    this.seek(this.position)
  }

  setPitch(value: number | null) {
    const track = this.sound?.audio
    if (!track || !this.sound?.audioDecoder || this.live || this.reversing)
      throw new Error('Open a managed audio file first.')
    if (value !== null) {
      if (!Number.isFinite(value) || Math.abs(value) > 12)
        throw new RangeError('Choose a pitch between −12 and 12 semitones.')
      if (!adjustable(track.channels, track.rate))
        throw new Error('Pitch requires one to eight channels at 8–192 kHz.')
    }
    if (value === this.pitch) return
    this.pitch = value
    this.retune()
  }

  changeRate(rate: number) {
    if (!this.transport || this.transport.rate(this.now, rate)) {
      this.speed = rate
      this.retune()
    }
  }

  // Replace the queued sound and start it in this same task.
  private retune() {
    const tune = () => this.segment?.tune(this.pitch, this.speed)
    if (this.state !== 'playing' || this.reversing) return tune()
    this.voices.replace(() => {
      tune()
      this.tick()
    })
  }

  setAudioEnd(end?: number) {
    if (end !== undefined) this.silence?.abort()
    if (!this.transport || !this.segment) return
    this.segment.queue.set_audio_end(this.transport, end)
    this.wake()
  }

  // Synchronous device operations called by Rust during a refresh.
  schedule(buffer: AudioBuffer, when: number, trim: number) {
    // A held audio clock would keep every buffer waiting.
    if (this.since !== undefined) return { stop() {} }
    // Let the audio thread enforce the endpoint even if the next display
    // callback arrives after a loop boundary or the end of the file.
    const sound = this.voices.start(buffer, when, trim, this.speed, this.audioStop)
    // A file can become hidden after the buffers have been submitted.
    // Observe at most one real completion per 100 ms of scheduled audio.
    // A seek or source change retires the originating segment.
    const bucket = Math.floor(when * 10)
    if (this.consumed && !this.live && this.segment && this.lastConsumption !== bucket) {
      this.lastConsumption = bucket
      const owner = this.segment
      sound.source.onended = () => {
        if (this.segment === owner && this.playing) this.consumed?.()
      }
    }
    return sound
  }

  draw(frame: VideoFrame) {
    const geometry = this.media?.geometry
    // Filters, additional outputs and the floating window read every picture from the canvas.
    const direct = !this.filter.active && !this.outputs.active && !this.elsewhere
    if (!direct) this.plane.hide()
    if (!direct || !this.plane.show(frame, geometry))
      paintFrame(this.filter.target, frame, geometry)
    this.outputs.drawn()
    this.filter.drawn(frame.timestamp / 1e6 - (this.media?.origin ?? 0))
    this.presented++
  }

  /** Run one refresh. Pass the display's clock readings when an animation
   * frame drives it, so Rust can place each picture on a display refresh. */
  tick(refresh?: Refresh) {
    const reverse = this.reverse
    if (reverse) {
      try {
        const state = reverse.tick(this.speed, (frame) => this.draw(frame))
        if (state !== 'complete') {
          this.state = state
          return
        }
        this.reverse = undefined
        reverse.dispose(true)
        this.seek(0)
      } catch (error) {
        this.reverse = undefined
        reverse.dispose(false, error)
        this.seek(reverse.position)
      }
      return
    }
    const segment = this.segment
    const clock = this.transport
    if (!segment || !clock || this.state === 'ended') return
    try {
      const { outputLatency, baseLatency } = this.audio
      const now = this.now
      if (segment.join?.()) {
        segment.audio.wake()
        segment.video.wake()
        return
      }
      this.audioStop = clock.audio_stop(now)
      this.dropped += segment.queue.refresh(
        clock,
        now,
        this.running,
        this,
        refresh?.display,
        refresh?.wall,
        // Safari reports only the processing delay inside the context.
        outputLatency || baseLatency || 0,
      )
    } catch (error) {
      return this.fail(error)
    }
    segment.audio.wake()
    segment.video.wake()
    this.state = clock.state()
    if (this.state === 'playing') {
      segment.join = undefined
      this.message = ''
    }
    if (this.state === 'error') {
      const track = this.live || this.media?.video ? 'video' : 'audio'
      return this.decoderFailure(track, new Error(`No ${track} frames decoded at this position.`))
    }
    if (this.state !== 'loading' && this.state !== 'buffering') clearTimeout(this.timeout)
  }
}
