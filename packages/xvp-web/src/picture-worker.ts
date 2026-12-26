import init, { Outcome, PictureDecoder } from '../generated/decoders.js'
import type { Packet } from './codecs'
import { pictureColors, type ColorNumbers } from './colors'

/** What the page asks for: the module first, if it is not beside this worker, and then
 * one track after the other. A new one takes the place of the last one at once. */
export type Request =
  | { module?: string }
  | {
      id: number
      /** Microseconds. Pictures that end before are decoded, but nobody sees them. */
      from: number
      config?: Uint8Array
      /** What the file says: primaries, transfer, matrix, and 1 for a full range. */
      color?: Uint16Array
    }
  | { id: number; packet?: Packet }
  | { id: number; stop: true }

/** The answer to each packet in turn, and to the end after the last one. */
export type Reply = {
  id: number
  frames: VideoFrame[]
  /** When the picture before the first of these begins, if it was left out. */
  previous?: number
  failed?: 'damaged' | 'unsupported'
  last?: true
}

type Work = {
  id: number
  decoder: PictureDecoder
  waiting: (Packet | undefined)[]
}
let memory: WebAssembly.Memory
let work: Work | undefined

// Each packet has a turn of its own, so a seek does not wait for those before it.
const { port1: turn, port2: next } = new MessageChannel()
turn.onmessage = () => {
  if (!work?.waiting.length) return
  decode(work, work.waiting.shift())
  if (work.waiting.length) next.postMessage(null)
}

function outcome(result: Outcome): Reply['failed'] {
  if (result === Outcome.Damaged) return 'damaged'
  if (result === Outcome.Unsupported) return 'unsupported'
  return undefined
}

function decode({ id, decoder }: Work, packet?: Packet) {
  const reply: Reply = { id, frames: [] }
  if (packet) {
    const { data, timestamp, duration = 0 } = packet
    reply.failed = outcome(decoder.decode(data, timestamp, duration))
  } else {
    decoder.finish()
    reply.last = true
  }
  while (decoder.advance()) reply.frames.push(frame(decoder))
  if (reply.frames.length) reply.previous = decoder.previous()
  self.postMessage(reply, { transfer: reply.frames })
}

function frame(decoder: PictureDecoder) {
  const { width, height, duration } = decoder
  const colors = decoder.colors as unknown as ColorNumbers
  // This copies the samples. Firefox ignores a layout with gaps between lines.
  return new VideoFrame(new Uint8Array(memory.buffer, decoder.samples, decoder.size), {
    format: 'I420',
    codedWidth: width + (width & 1),
    codedHeight: height + (height & 1),
    visibleRect: { x: 0, y: 0, width, height },
    colorSpace: pictureColors(width, height, colors, decoder.full),
    timestamp: decoder.time,
    duration: duration || undefined,
  })
}

function handle(request: Exclude<Request, { module?: string }>) {
  const { id } = request
  if ('from' in request) {
    const { from, config, color } = request
    work?.decoder.free()
    const decoder = new PictureDecoder(from, color)
    work = { id, decoder, waiting: [] }
    // The packets can still repeat what is damaged here.
    if (config && outcome(decoder.configure(config)) === 'unsupported')
      self.postMessage({ id, frames: [], failed: 'unsupported' } satisfies Reply)
  } else if (work?.id !== id) return
  else if ('stop' in request) {
    work.decoder.free()
    work = undefined
  } else if (work.waiting.push(request.packet) === 1) next.postMessage(null)
}

// Requests wait for the module in their order.
let ready: Promise<unknown> | undefined
self.onmessage = ({ data }: MessageEvent<Request>) => {
  if (!('id' in data)) {
    ready = init(data.module ? { module_or_path: data.module } : undefined).then((module) => {
      memory = module.memory
    })
    return
  }
  ready!
    .then(() => handle(data))
    .catch((error: unknown) => {
      // The page learns of it as a failure of the worker.
      setTimeout(() => {
        throw error
      })
    })
}
