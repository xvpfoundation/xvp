import { decoded, ownDecoders, previousTimestamps, type Packet } from './codecs'
import { storedPackets } from './file'
import type { Media } from './media'
import type { Reply, Request } from './picture-worker'
import type { Source } from './source'
import { Watchdog } from './watchdog'
import { Worker } from './worker'

/** How many packets and pictures may be on their way. A picture takes up to 14 MB. */
const AHEAD = 4
/** The same while packets come from before the start, for their pictures are not kept. */
const RUN_UP = 16
/** After so many packets in a row without a picture, another decoder has a turn. A film
 * that already plays gets more, as FFmpeg does. */
const PATIENCE = { first: 24, later: 512 }

/** A worker decodes one track at a time, and stays for a while for the next seek. A
 * preview beside a playing film has another one. */
class Host {
  static readonly idle: Host[] = []
  track?: Track
  private retire?: number
  private readonly worker = new Worker(new URL('./picture-worker.ts', import.meta.url), {
    type: 'module',
  })

  constructor() {
    this.worker.onmessage = ({ data }: MessageEvent<Reply>) => {
      if (this.track?.id === data.id) this.track.accept(data)
      else for (const frame of data.frames) frame.close()
    }
    this.worker.onerror = (event) => {
      event.preventDefault()
      this.giveUp()
    }
    // A bundler that packs this worker again moves it away from its module.
    this.send({ module: ownDecoders() })
  }

  static take(track: Track) {
    const host = Host.idle.pop() ?? new Host()
    clearTimeout(host.retire)
    host.track = track
    return host
  }

  send(request: Request, transfer: Transferable[] = []) {
    this.worker.postMessage(request, transfer)
  }

  rest() {
    this.track = undefined
    if (this.stopped) return
    Host.idle.push(this)
    this.retire = window.setTimeout(() => this.stop(), 15_000)
  }

  /** Another decoder has to go on. */
  giveUp() {
    this.stop()
    this.track?.fail(new Error('The picture decoder stopped.'))
  }

  private stopped = false
  private stop() {
    this.stopped = true
    clearTimeout(this.retire)
    const at = Host.idle.indexOf(this)
    if (at >= 0) Host.idle.splice(at, 1)
    this.worker.terminate()
  }
}

/** Load the decoder while a player still reads the start of its file. */
export function preparePictures() {
  if (!Host.idle.length) new Host().rest()
}

let issued = 0

/** One track from one position on, as a source for a stream. */
class Track implements UnderlyingDefaultSource<VideoFrame> {
  readonly id = ++issued
  private readonly host = Host.take(this)
  private controller!: ReadableStreamDefaultController<VideoFrame>
  /** Pictures that nobody asked for yet. A stream would not close them. */
  private readonly frames: VideoFrame[] = []
  private wanted?: () => void
  /** Requests that the decoder has not answered yet. */
  private asked = 0
  private readonly watchdog = new Watchdog(() => this.host.giveUp())
  /** Whether the last packet comes from before the start. */
  private early = false
  private lost = 0
  private seen = false
  private reading = false
  private ended = false
  private last = false

  constructor(
    private readonly input: ReadableStreamDefaultReader<Packet>,
    private readonly signal: AbortSignal,
    private readonly from: number,
    { extra: config, color }: NonNullable<Media['video']>,
  ) {
    this.host.send({ id: this.id, from, config, color })
  }

  start(controller: ReadableStreamDefaultController<VideoFrame>) {
    this.controller = controller
    this.signal.addEventListener('abort', this.abort)
  }

  pull() {
    return new Promise<void>((resolve) => {
      this.wanted = resolve
      this.supply()
    })
  }

  accept({ frames, previous, failed, last }: Reply) {
    if (previous !== undefined) previousTimestamps.set(frames[0]!, previous)
    this.frames.push(...frames)
    if (failed === 'unsupported') return this.fail(new Error('Unsupported video features.'))
    if (last) this.last = true
    this.watchdog.expect(--this.asked)
    if (frames.length) this.seen = true
    if (frames.length || !failed) this.lost = 0
    else if (++this.lost === PATIENCE[this.seen ? 'later' : 'first'])
      return this.fail(new Error('The video is damaged or has an unknown format.'))
    this.supply()
  }

  fail(error: unknown) {
    if (!this.open) return
    this.controller.error(error)
    this.cancel()
  }

  cancel() {
    if (!this.open) return
    this.watchdog.expect(0)
    this.signal.removeEventListener('abort', this.abort)
    for (const frame of this.frames.splice(0)) frame.close()
    this.host.send({ id: this.id, stop: true })
    this.host.rest()
    this.wanted?.()
    void this.input.cancel().catch(() => {})
  }

  private readonly abort = () => this.fail(this.signal.reason)

  private get open() {
    return this.host.track === this
  }

  /** Hand a picture over if one is wanted, and ask for more. */
  private supply() {
    const frame = this.wanted && this.frames.shift()
    if (frame) {
      this.controller.enqueue(frame)
      this.wanted?.()
      this.wanted = undefined
    }
    if (!this.last) void this.read()
    else if (this.wanted) {
      this.controller.close()
      this.cancel()
    }
  }

  private get room() {
    return this.asked + this.frames.length < (this.early ? RUN_UP : AHEAD)
  }

  private ask(packet?: Packet) {
    this.host.send({ id: this.id, packet }, packet && [packet.data.buffer])
    this.watchdog.expect(++this.asked)
  }

  private async read() {
    if (this.reading || this.ended) return
    this.reading = true
    try {
      while (this.open && this.room) {
        const { done, value } = await this.input.read()
        if (!this.open) return
        if (done) {
          this.ended = true
          return this.ask()
        }
        this.early = value.timestamp < this.from
        this.ask(value)
      }
    } catch (error) {
      this.fail(error)
    } finally {
      this.reading = false
    }
  }
}

/** The pictures of a file from a time on, for a file that the browser cannot decode. */
export function pictureReader(
  file: Source,
  media: Media,
  from: number,
  signal: AbortSignal,
  joining?: () => boolean,
): ReadableStreamDefaultReader<VideoFrame> {
  const { video, videoDecoder, videoIndex, fullReader, toneMapping } = media
  if (videoDecoder !== 'own' || !video)
    return decoded(file, 'video', from, signal, videoIndex, toneMapping, joining)
  const packets = storedPackets(file, 'video', from, signal, fullReader, videoIndex)
  const track = new Track(packets.getReader(), signal, Math.round(from * 1e6), video)
  return new ReadableStream(track, { highWaterMark: 0 }).getReader()
}
