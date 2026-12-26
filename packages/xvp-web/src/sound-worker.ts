import init, { SoundDecoder } from '../generated/decoders.js'

/** What the page asks for: the module first, if it is not beside this worker, and
 * then decoders, which have a number each. */
export type Request =
  | { module?: string }
  | { id: number; open: boolean }
  | { id: number; timestamp: number; data: Uint8Array<ArrayBuffer> }

/** The sound of each packet in turn, without samples if the packet is damaged. */
export type Reply = {
  id: number
  timestamp: number
  rate: number
  channels: number
  places: number
  samples?: Float32Array<ArrayBuffer>
}

const decoders = new Map<number, SoundDecoder>()

function handle(request: Exclude<Request, { module?: string }>) {
  const { id } = request
  if ('open' in request) {
    if (request.open) decoders.set(id, new SoundDecoder())
    else {
      decoders.get(id)!.free()
      decoders.delete(id)
    }
    return
  }
  const decoder = decoders.get(id)!
  const { timestamp, data } = request
  const samples = decoder.decode(data) as Float32Array<ArrayBuffer> | undefined
  const { rate, channels, places } = decoder
  const reply: Reply = { id, timestamp, rate, channels, places, samples }
  self.postMessage(reply, { transfer: samples ? [samples.buffer] : [] })
}

// Requests wait for the module in their order.
let ready: Promise<unknown> | undefined
self.onmessage = ({ data }: MessageEvent<Request>) => {
  if (!('id' in data)) {
    ready = init(data.module ? { module_or_path: data.module } : undefined)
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
