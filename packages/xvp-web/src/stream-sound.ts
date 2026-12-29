import { StreamAudio } from '../generated/xvp.js'
import { aac_packets } from '../generated/files.js'
import { prepareFiles } from './files'
import { copyAudio } from './decode'
import { FragmentAudio } from './codecs'
import { FilePitch, adjustable, audioBuffer, planar } from './pitch'
import { forSpeakers } from './speakers'
import { Voices } from './voice'
import type { Player } from './player'
import { abortable, anySignal } from './signals'

// Keep the fragment private until every packet has produced sound. A decoder
// that rejects the configuration or stops early leaves nothing to replay twice.
async function decodeAac(
  header: Uint8Array,
  bytes: Uint8Array<ArrayBuffer>,
  signal: AbortSignal,
  previous?: EncodedAudioChunk,
) {
  await abortable(prepareFiles(), signal)
  const rows = aac_packets(header, bytes)
  if (!rows) return
  const start = 3 + rows[2]!
  const buffers: AudioBuffer[] = []
  // AAC overlaps adjacent packets. Seed the decoder only across a continuous join.
  const prime = previous && Math.abs(rows[start + 2]! - previous.timestamp - 1024e6 / rows[0]!) <= 1
  let skip = prime
  let last: EncodedAudioChunk | undefined
  let failed = false
  const decoder = new AudioDecoder({
    error: () => {
      failed = true
    },
    output(data) {
      try {
        if (data.numberOfFrames !== 1024 || data.sampleRate !== rows[0]) failed = true
        if (skip) skip = false
        else if (!failed) buffers.push(copyAudio(data, 'aac'))
      } catch {
        failed = true
      } finally {
        data.close()
      }
    },
  })
  try {
    decoder.configure({
      codec: 'mp4a.40.2',
      sampleRate: rows[0]!,
      numberOfChannels: rows[1]!,
      description: new Uint8Array(rows.subarray(3, start)),
    })
    if (prime) decoder.decode(previous)
    for (let i = start; i < rows.length; i += 3) {
      const offset = rows[i]!
      last = new EncodedAudioChunk({
        type: 'key',
        timestamp: rows[i + 2]!,
        data: bytes.subarray(offset, offset + rows[i + 1]!),
      })
      decoder.decode(last)
    }
    await abortable(decoder.flush(), signal)
    if (!failed && last && buffers.length * 3 === rows.length - start)
      return {
        last,
        buffers: buffers.map((buffer, i) => ({ buffer, timestamp: rows[start + i * 3 + 2]! })),
      }
    return undefined
  } finally {
    if (decoder.state !== 'closed') decoder.close()
  }
}

// In the WebKit harness, createMediaElementSource yields a silent analyser
// for MediaSource playback. Decode clear AAC separately and
// drive the player's gain node from the same clock as the native picture.
export class StreamSound {
  private readonly queue = new StreamAudio()
  private readonly lifetime = new AbortController()
  private readonly decoder = new FragmentAudio(this.lifetime.signal)
  private readonly scheduled = new Set<{ stop(): void }>()
  private voices?: Voices
  private readonly headers = new Map<number, Uint8Array<ArrayBuffer>>()
  private readonly selfContained = new WeakSet<Uint8Array<ArrayBuffer>>()
  private disabled = false
  private rejected?: Uint8Array
  private previous?: { header: Uint8Array; offset: number; last: EncodedAudioChunk }
  private pending?: StreamSound['previous']
  webCodecs = false
  private running = false
  private pitch?: FilePitch
  // The speed of the scheduled sound.
  private rate = 0
  private shift?: number
  active = false

  constructor(
    private readonly video: HTMLVideoElement,
    private readonly player: Player,
    signal: AbortSignal,
    private readonly volume = () => video.volume,
  ) {
    this.setVolume(volume())
    for (const event of ['pause', 'waiting', 'seeking', 'ended']) {
      video.addEventListener(
        event,
        () => {
          this.running = false
          this.stop()
        },
        { signal },
      )
    }
    video.addEventListener('ratechange', () => this.tick(), { signal })
    const resume = () => {
      this.running = true
      this.tick()
    }
    video.addEventListener('playing', resume, { signal })
    // A seek to loaded media while playing never waits, so WebKit continues
    // without another playing event.
    video.addEventListener(
      'seeked',
      () => {
        if (!video.paused && video.readyState > HTMLMediaElement.HAVE_CURRENT_DATA) resume()
      },
      { signal },
    )
    signal.addEventListener(
      'abort',
      () => {
        this.disabled = true
        this.active = false
        this.lifetime.abort(signal.reason)
        this.stop()
        this.queue.free()
        this.headers.clear()
      },
      { once: true },
    )
  }

  private stop(correction?: number) {
    for (const source of this.scheduled) source.stop()
    this.scheduled.clear()
    this.pitch?.dispose()
    this.pitch = this.shift = undefined
    this.queue.reset(correction)
  }

  removeBefore(end: number) {
    if (!this.disabled) this.queue.remove_before(end)
  }

  covers(position: number) {
    return this.disabled || this.queue.covers(position)
  }

  private native() {
    if (this.disabled) return
    this.disabled = true
    this.lifetime.abort()
    this.stop()
    this.queue.remove_before(Infinity)
    this.headers.clear()
    this.active = false
    this.video.muted = this.volume() === 0
  }

  // Both TS remuxers provide their own movie box. Prepending a previous
  // rendition's EXT-X-MAP would override the new clock and sample defaults.
  markSelfContained(bytes: Uint8Array<ArrayBuffer>) {
    this.selfContained.add(bytes)
  }

  async stage(
    track: number,
    bytes: Uint8Array<ArrayBuffer>,
    offset: number,
    signal: AbortSignal,
    recoverParent = false,
  ) {
    if (this.disabled) return
    signal.throwIfAborted()
    const header = this.selfContained.has(bytes) ? undefined : this.headers.get(track)
    const task = anySignal([signal, this.lifetime.signal])
    const stage = (buffer: AudioBuffer, timestamp: number) => {
      const size = buffer.length * buffer.numberOfChannels * 4
      if (
        !this.queue[recoverParent ? 'stage_tail' : 'stage'](
          timestamp / 1e6 + offset,
          buffer.duration,
          size,
          buffer,
        )
      )
        throw new Error('Audio replay window full.')
    }
    try {
      if (
        header &&
        header !== this.rejected &&
        typeof AudioDecoder !== 'undefined' &&
        bytes.length <= 1024 * 1024
      ) {
        const prior = this.previous
        const decoded = await decodeAac(
          header,
          bytes,
          task,
          prior?.header === header && prior.offset === offset ? prior.last : undefined,
        ).catch(() => undefined)
        task.throwIfAborted()
        if (decoded) {
          for (const { buffer, timestamp } of decoded.buffers) stage(buffer, timestamp)
          this.pending = { header, offset, last: decoded.last }
          return
        }
        this.rejected = header
      }
      const file = new File(header ? [header, bytes] : [bytes], 'audio.mp4')
      await this.decoder.decode(file, offset, task, (block) =>
        stage(audioBuffer(forSpeakers(block)), block.timestamp),
      )
    } catch {
      signal.throwIfAborted()
      this.native()
    }
  }

  // Only Media Source knows if an append succeeded, including init segments.
  commit(track: number, bytes: Uint8Array<ArrayBuffer>, init: boolean) {
    if (this.disabled) return
    if (init) {
      if (bytes.length > 1024 * 1024) return this.native()
      this.headers.set(track, bytes)
      return
    }
    if (this.selfContained.has(bytes)) this.headers.delete(track)
    this.previous = this.pending
    this.pending = undefined
    this.webCodecs = Boolean(this.previous)
    if (this.queue.commit()) {
      this.active = true
      this.video.muted = true
    }
  }

  rollback() {
    // Disconnection already freed the replay window.
    this.pending = undefined
    if (!this.disabled) this.queue.rollback()
  }

  /** Muted autoplay needs the timeline but no sound device. */
  setVolume(value: number) {
    if (this.disabled || (!value && !this.voices)) return
    this.voices ??= new Voices(this.player.audio, () => this.player.equalizer.input)
    this.player.setVolume(value)
    if (this.running && value) {
      this.resume()
      this.tick()
    }
  }

  get blocked() {
    return (
      this.active &&
      this.volume() > 0 &&
      this.player.audio.state === 'suspended' &&
      navigator.userActivation?.hasBeenActive === false
    )
  }

  resume() {
    if (this.disabled || !this.volume()) return
    this.player.claimSound()
    void this.player.audio.resume().catch(() => this.native())
  }

  tick() {
    if (!this.running || !this.active || this.disabled || this.video.paused || !this.voices) return
    const { currentTime: now } = this.player.audio
    const { currentTime, playbackRate } = this.video
    // The element can stand still for a moment when its speed changes. Move
    // all of the sound to its new clock, not only what is still to come.
    if (playbackRate === this.rate && !this.queue.drifted(currentTime, now, playbackRate))
      return this.schedule(now)
    const correction = playbackRate === this.rate ? currentTime : undefined
    this.rate = playbackRate
    this.voices.replace(() => {
      this.stop(correction)
      this.schedule(now)
    })
  }

  private schedule(now: number) {
    const { currentTime, playbackRate, duration } = this.video
    let buffer: AudioBuffer | undefined
    while ((buffer = this.queue.due(currentTime, now, playbackRate))) {
      const { from, skip } = this.queue
      if (playbackRate === 1 || !adjustable(buffer.numberOfChannels, buffer.sampleRate)) {
        this.start(buffer)
        continue
      }
      // Playing the samples faster raises their pitch. Lower it by as much.
      this.pitch ??= new FilePitch(0, playbackRate, 1000, (block) => {
        const part = audioBuffer(block)
        if (this.queue.place(block.timestamp / 1e6, part.duration, now, playbackRate))
          this.start(part)
      })
      const first = Math.round(skip * buffer.sampleRate)
      if (first < buffer.length) this.pitch.push(planar(buffer, from * 1e6, first))
    }
    // The processor holds the last tenth of a second until it knows that no
    // more sound follows.
    if (this.pitch && this.queue.drained && currentTime + playbackRate * 0.4 >= duration) {
      this.pitch.finish()
      this.pitch = undefined
    }
  }

  private start(buffer: AudioBuffer) {
    // The element's clock falls between output samples. Move all of the sound
    // by the same fraction of a sample, so that adjacent blocks still touch.
    const { sampleRate } = this.player.audio
    const { when, trim } = this.queue
    this.shift ??= Math.round(when * sampleRate) / sampleRate - when
    const sound = this.voices!.start(buffer, when + this.shift, trim, this.rate)
    this.scheduled.add(sound)
    sound.source.onended = () => this.scheduled.delete(sound)
  }
}
