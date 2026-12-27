import { decoded, ownDecoders, type Planar } from './codecs'
import { storedPackets } from './file'
import type { Media } from './media'
import type { Source } from './source'
import type { Reply, Request } from './sound-worker'
import { Watchdog } from './watchdog'
import { Worker } from './worker'

/** Whether XVP has a decoder of its own for a codec. */
export const decodesSound = (codec: string) => codec === 'ac3' || codec === 'eac3'

/** How many packets may be on their way through a decoder. */
const AHEAD = 4
/** After so many packets in a row without sound, another decoder has a turn. */
const PATIENCE = 24
/** Seconds to start early. Each packet needs what the one before it left behind. */
const RUN_UP = 0.048

// One worker serves all players of a page, and stays for a while for the next seek.
let worker: Worker | undefined
let retire: number | undefined
let issued = 0
const tracks = new Map<number, Track>()

function start() {
  clearTimeout(retire)
  if (worker) return worker
  const fresh = new Worker(new URL('./sound-worker.ts', import.meta.url), { type: 'module' })
  fresh.onmessage = ({ data }: MessageEvent<Reply>) => tracks.get(data.id)?.accept(data)
  fresh.onerror = (event) => {
    event.preventDefault()
    giveUp()
  }
  // A bundler that packs this worker again moves it away from its module.
  fresh.postMessage({ module: ownDecoders() } satisfies Request)
  return (worker = fresh)
}

function stop() {
  clearTimeout(retire)
  worker?.terminate()
  worker = undefined
}

/** Another decoder has to go on. */
function giveUp() {
  stop()
  for (const track of tracks.values()) track.fail(new Error('The sound decoder stopped.'))
}

function rest() {
  clearTimeout(retire)
  if (!tracks.size) retire = window.setTimeout(stop, 15_000)
}

/** Load the decoder while a player still reads the start of its file. */
export function prepareSound() {
  start()
  rest()
}

/** One track from one position on, as a source for a stream. */
class Track implements UnderlyingDefaultSource<Planar> {
  private readonly id = ++issued
  private readonly worker = start()
  private controller!: ReadableStreamDefaultController<Planar>
  /** Packets that the decoder has not answered yet. */
  private asked = 0
  private readonly watchdog = new Watchdog(giveUp)
  private silent = 0
  private reading = false
  private ended = false

  constructor(
    private readonly input: ReadableStreamDefaultReader<{
      data: Uint8Array<ArrayBuffer>
      timestamp: number
    }>,
    private readonly signal: AbortSignal,
  ) {}

  start(controller: ReadableStreamDefaultController<Planar>) {
    this.controller = controller
    tracks.set(this.id, this)
    this.send({ id: this.id, open: true })
    this.signal.addEventListener('abort', this.abort)
  }

  async pull() {
    if (this.reading || this.ended) return
    this.reading = true
    try {
      while (this.open && this.controller.desiredSize! > this.asked) {
        const { done, value } = await this.input.read()
        if (!this.open) return
        if (done) {
          this.ended = true
          return this.finish()
        }
        const { timestamp, data } = value
        this.watchdog.expect(++this.asked)
        this.send({ id: this.id, timestamp, data }, [data.buffer])
      }
    } catch (error) {
      this.fail(error)
    } finally {
      this.reading = false
    }
  }

  accept({ timestamp, rate, channels, places, samples }: Reply) {
    this.watchdog.expect(--this.asked)
    if (samples) {
      this.silent = 0
      this.controller.enqueue({ timestamp, rate, channels, places, samples })
    } else if (++this.silent === PATIENCE)
      return this.fail(new Error('The sound is damaged or has an unknown format.'))
    this.finish()
    // A packet without sound leaves room that the stream does not know of.
    void this.pull()
  }

  fail(error: unknown) {
    if (!this.open) return
    this.controller.error(error)
    this.cancel()
  }

  cancel() {
    if (!tracks.delete(this.id)) return
    this.watchdog.expect(0)
    this.signal.removeEventListener('abort', this.abort)
    this.send({ id: this.id, open: false })
    void this.input.cancel().catch(() => {})
    rest()
  }

  private readonly abort = () => this.fail(this.signal.reason)

  private get open() {
    return tracks.has(this.id)
  }

  private finish() {
    if (!this.ended || this.asked || !this.open) return
    this.controller.close()
    this.cancel()
  }

  private send(request: Request, transfer: Transferable[] = []) {
    this.worker.postMessage(request, transfer)
  }
}

/** The samples of a file's sound from a time on, or from a little before it. */
export function soundReader(
  file: Source,
  media: Media,
  from: number,
  signal: AbortSignal,
): ReadableStreamDefaultReader<Planar> {
  const { audio, audioDecoder, audioIndex, fullReader } = media
  if (audioDecoder === 'software' || !audio || !decodesSound(audio.codec))
    return decoded(file, 'audio', from, signal, audioIndex)
  const packets = storedPackets(file, 'audio', from - RUN_UP, signal, fullReader, audioIndex)
  const track = new Track(packets.getReader(), signal)
  return new ReadableStream(track, { highWaterMark: AHEAD }).getReader()
}
