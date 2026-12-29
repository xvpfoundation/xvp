import { Film, type FieldOrder } from './film'
import { SoundStage, audioBuffer } from './pitch'
import { forSpeakers } from './speakers'
import type { DynamicRange } from './sdk'
import type { RequestPolicy } from './requests'
import type { Source } from './source'
import { lastDecoder, videoConfig, type Media } from './media'
import { OutputQueue } from '../generated/files.js'
import { valid_picture } from '../generated/xvp.js'
import {
  broadcast,
  deliver,
  previousTimestamps,
  type Details,
  type Planar,
  type Track,
} from './codecs'
import { packets, storedPackets } from './file'
import { FileServices } from './file-captions'
import { pictureReader } from './pictures'
import { soundReader } from './sound'
import { Flow, closeDecoder, copyAudio, decodeTrack, fileDecoder } from './decode'

// The caption reader has already seen these packets. Keep just the last
// group of pictures needed to decode the target. For a very long group,
// hand it to the decoder rather than retaining unbounded compressed data.
function skipPictures(input: ReadableStream<EncodedVideoChunk>, target: number) {
  const held: EncodedVideoChunk[] = []
  let bytes = 0
  let ready = false
  const flush = (output: TransformStreamDefaultController<EncodedVideoChunk>) => {
    for (const chunk of held) output.enqueue(chunk)
    held.length = 0
    ready = true
  }
  return input.pipeThrough(
    new TransformStream<EncodedVideoChunk, EncodedVideoChunk>({
      transform(chunk, output) {
        if (ready) return output.enqueue(chunk)
        if (chunk.type === 'key' && chunk.timestamp <= target * 1e6) held.length = bytes = 0
        held.push(chunk)
        bytes += chunk.byteLength
        if (chunk.timestamp >= target * 1e6 || held.length >= 240 || bytes >= 16 << 20)
          flush(output)
      },
      flush,
    }),
  )
}

export type ExternalAudio = { file: Source; media: Media }

type TrackFailure = (track: Track, error: unknown) => void

// Decoder callbacks and all retained media belong to exactly one seek.
export class Segment {
  readonly lifetime = new AbortController()
  readonly video = new Flow()
  readonly audio = new Flow()
  readonly queue: OutputQueue
  join?: () => boolean
  private catchingUp = false
  private stage?: SoundStage
  private film?: Film
  // A platform video decoder is still working toward the seek target.
  private awaitingPicture = false
  private heard = 0

  constructor(
    epoch: number,
    target: number,
    private readonly wake: () => void,
    origin?: number,
    // Paints the picture that covers the target without waiting a refresh.
    private arrive?: () => void,
  ) {
    this.video.prerolling = true
    this.queue = new OutputQueue(epoch, target, origin)
  }

  dispose(reason?: DOMException) {
    this.join = undefined
    this.lifetime.abort(reason)
    this.video.wake()
    this.audio.wake()
    this.film?.dispose()
    this.stage?.dispose()
    this.queue.free()
  }

  /** Prepare for sound at a pitch, or null to let the pitch follow the speed. */
  sound(pitch: number | null, speed: number, tick?: number, curve?: DynamicRange) {
    this.stage = new SoundStage(this.queue, pitch, speed, () => this.audio.wake(), tick, curve)
  }

  /** Continue at another pitch or speed without decoding again. */
  tune(pitch: number | null, speed: number) {
    this.stage?.tune(pitch, speed)
    this.wake()
  }

  /** Whether the audio reader can continue. */
  audioRoom() {
    return this.queue.audio_room() && !this.stage!.behind
  }

  hear(timestamp: number, buffer: AudioBuffer) {
    if (this.lifetime.signal.aborted) return
    this.stage!.push({ timestamp, buffer })
    this.refill()
  }

  private enqueueAudio(block: Planar) {
    this.heard++
    this.hear(block.timestamp, audioBuffer(forSpeakers(block)))
  }

  private refill() {
    // At a remote seek the six-picture queue can fill several times
    // between refreshes. Retire obsolete data without drawing or starting
    // audio until the normal display tick.
    if (
      this.join &&
      (this.catchingUp || !this.queue.video_room() || !this.queue.audio_room()) &&
      this.join()
    ) {
      this.catchingUp = true
      this.video.wake()
      this.audio.wake()
    }
    this.wake()
  }

  private pictured() {
    this.awaitingPicture = false
    this.audio.wake()
  }

  private picture(frame: VideoFrame) {
    if (this.lifetime.signal.aborted) return frame.close()
    this.video.produced(frame.timestamp)
    this.queue.picture(frame.timestamp, frame, previousTimestamps.get(frame))
    if (this.video.prerolling && this.queue.preview()) {
      this.video.prerolling = false
      this.pictured()
      const arrive = this.arrive
      this.arrive = undefined
      arrive?.()
    }
    this.refill()
  }

  // File readers can wait for room on each track independently. Live TS has
  // a single interleaved reader, so only video can apply backpressure.
  async receive(
    address: string,
    allowPlatform: boolean,
    selected: () => void,
    rejected: () => void,
    policy?: RequestPolicy,
  ) {
    const { signal } = this.lifetime
    let decoder: VideoDecoder | undefined
    let waitingForKey = true

    const configure = async (video: Details) => {
      if (!allowPlatform || !window.VideoDecoder || !valid_picture(video.width, video.height))
        return false
      const config = videoConfig(video, true)
      if (!config || !(await VideoDecoder.isConfigSupported(config)).supported || signal.aborted)
        return false
      const device = new VideoDecoder({
        error: rejected,
        output: (frame) => {
          try {
            this.picture(frame)
          } catch {
            rejected()
          }
        },
      })
      closeDecoder(device, this.video, signal)
      device.ondequeue = () => this.video.wake()
      device.configure(config)
      decoder = device
      selected()
      return true
    }
    const reader = broadcast(address, signal, configure, policy)
    try {
      while (!signal.aborted) {
        if (!this.queue.video_room() || (decoder && decoder.decodeQueueSize >= 4)) {
          await this.video.wait()
          continue
        }
        if (this.video.full) {
          await this.video.drain()
          continue
        }
        const { done, value } = await reader.read()
        if (done) throw new Error('The broadcast ended.')
        if (value instanceof VideoFrame) {
          this.picture(value)
        } else if (signal.aborted) {
          return
        } else if ('samples' in value) {
          this.enqueueAudio(value)
        } else {
          if (!decoder) throw new Error('No decoder for live video.')
          if (waitingForKey && value.type !== 'key') continue
          waitingForKey = false
          try {
            this.video.submit(decoder, value)
          } catch {
            return rejected()
          }
        }
      }
    } finally {
      await reader.cancel().catch(() => {})
    }
  }

  // Both readers start at the same absolute timestamp. A track can finish
  // early, so record each EOF independently and let the other reader drain.
  async decode(
    file: Source,
    media: Media,
    fail: TrackFailure,
    delay: number,
    external?: ExternalAudio,
    pitch: number | null = null,
    speed = 1,
    order: FieldOrder | null = null,
    compression?: DynamicRange,
  ) {
    this.sound(pitch, speed, (external?.media ?? media).audio?.tickUs, compression)
    if (external) this.queue.external_audio(external.media.origin)
    const start = this.queue.start()
    if (order) this.film = new Film(order, media, start)
    await Promise.all([
      this.decodeVideo(file, media, this.film?.start ?? start, fail).then(
        () => {
          if (this.lifetime.signal.aborted) return
          this.film?.finish()
          this.queue.finish_video()
          this.wake()
        },
        (error) => fail('video', error),
      ),
      this.decodeAudio(
        external?.file ?? file,
        external?.media ?? media,
        this.queue.audio_start(delay),
        fail,
      ).then(
        () => {
          if (this.lifetime.signal.aborted) return
          this.stage?.finish()
          this.queue.finish_audio()
          this.wake()
        },
        (error) => fail('audio', error),
      ),
    ])
  }

  private async decodeVideo(file: Source, media: Media, start: number, fail: TrackFailure) {
    const { signal } = this.lifetime
    if (!media.videoDecoder) return
    const room = () => this.queue.video_room()
    const output = (frame: VideoFrame) => {
      try {
        if (signal.aborted) return frame.close()
        const picture = this.film ? this.film.read(frame) : frame
        if (picture) this.picture(picture)
      } catch (error) {
        fail('video', error)
      }
    }
    if (typeof media.videoDecoder === 'string')
      return deliver(
        pictureReader(file, media, start, signal, () =>
          Boolean(this.catchingUp && this.join && this.queue.join_refill_room()),
        ),
        signal,
        room,
        () => this.video.wait(),
        output,
      )
    let captions: ReturnType<typeof FileServices.watch>
    let config = media.videoDecoder
    this.awaitingPicture = true
    try {
      await decodeTrack(
        start,
        (from) => {
          captions = FileServices.watch(media, this.wake, (at) =>
            storedPackets(file, 'video', at, signal, media.fullReader, media.videoIndex),
          )
          const preroll = from === start ? (media.services?.lookback(from - media.origin) ?? 0) : 0
          const input = packets(
            file,
            'video',
            from - preroll,
            signal,
            media.fullReader,
            media.videoIndex,
            !this.film && from === start ? this.queue : undefined,
            captions?.push,
          )
          return preroll ? skipPictures(input, from) : input
        },
        (hardware) => {
          const chosen: VideoDecoderConfig = hardware
            ? { ...config, hardwareAcceleration: 'prefer-hardware' }
            : config
          const to = {
            error: (error: unknown) => this.video.fail(error),
            output: (frame: VideoFrame) => {
              if (signal.aborted || this.video.repeats(frame.timestamp)) return frame.close()
              captions?.advance(frame.timestamp)
              // Later seeks begin with what works.
              media.videoDecoder = config = chosen
              output(frame)
            },
          }
          return fileDecoder(chosen, to, this.video, signal)
        },
        signal,
        room,
        this.video,
        () => lastDecoder(media, 'video'),
      )
      if (!signal.aborted) captions?.advance(Infinity)
    } finally {
      this.pictured()
    }
  }

  private async decodeAudio(file: Source, media: Media, start: number, fail: TrackFailure) {
    const { signal } = this.lifetime
    if (!media.audioDecoder || start >= media.origin + media.duration) return
    this.queue.set_audio_tick(media.audio?.tickUs ?? 0)
    // The transport starts with eight sound buffers. Past that, the sound
    // reader waits until the picture is up: its blocks pass through the same
    // thread that hands the pictures to the display.
    const room = () => this.audioRoom() && !(this.awaitingPicture && this.heard >= 12)
    if (typeof media.audioDecoder === 'string') {
      return deliver(
        soundReader(file, media, start, signal),
        signal,
        room,
        () => this.audio.wait(),
        (data) => this.enqueueAudio(data),
      )
    }
    const config = media.audioDecoder
    const open = () => {
      const decoder = new AudioDecoder({
        error: (error) => this.audio.fail(error),
        output: (data) => {
          try {
            // Firefox starts Vorbis with a block that has no sound in it.
            const useful = data.numberOfFrames > 0 && !this.audio.repeats(data.timestamp)
            if (!signal.aborted && useful) {
              this.audio.produced(data.timestamp)
              this.hear(data.timestamp, copyAudio(data, media.audio!.codec))
            }
          } catch (error) {
            fail('audio', error)
          } finally {
            data.close()
          }
        },
      })
      closeDecoder(decoder, this.audio, signal)
      decoder.configure(config)
      return decoder
    }
    await decodeTrack(
      start,
      (from) => packets(file, 'audio', from, signal, media.fullReader, media.audioIndex),
      open,
      signal,
      room,
      this.audio,
      () => lastDecoder(media, 'audio'),
    )
  }
}
