import { DecoderRenewals } from '../generated/files.js'
import { audioBuffer } from './pitch'
import { superseded } from './shutdown'
import { forSpeakers } from './speakers'

type Decoder = VideoDecoder | AudioDecoder

// Yield to the renderer when its queue fills. Decoder reordering may retain input
// internally, so also listen for dequeue independently of output callbacks.
export async function feed<T extends EncodedAudioChunk | EncodedVideoChunk>(
  reader: ReadableStreamDefaultReader<T>,
  decoder: Decoder,
  signal: AbortSignal,
  room: () => boolean,
  flow: Flow,
) {
  decoder.ondequeue = () => flow.wake()
  // Do not wait for a slow source once there is nothing left to decode with.
  flow.interrupt = () => void reader.cancel().catch(() => {})
  try {
    while (!signal.aborted && !flow.failure) {
      if (!room() || decoder.decodeQueueSize >= (flow.prerolling ? 24 : 4)) {
        await flow.wait()
        continue
      }
      if (flow.full) {
        await flow.drain()
        continue
      }
      const { done, value } = await reader.read()
      if (signal.aborted || flow.failure) return
      try {
        if (!done) flow.submit(decoder, value)
        else return await decoder.flush()
      } catch (error) {
        if (!signal.aborted) flow.fail(error)
      }
    }
  } finally {
    flow.interrupt = undefined
    reader.releaseLock()
  }
}

// A browser takes decoders back from a page that nobody looks at.
const taken = (error: unknown) => error instanceof Error && error.name === 'QuotaExceededError'

// Where decoding can begin again behind a time in seconds.
async function keyBehind(
  input: ReadableStream<EncodedAudioChunk | EncodedVideoChunk>,
  time: number,
) {
  const reader = input.getReader()
  try {
    for (;;) {
      const { done, value } = await reader.read()
      if (done) return
      // The reader takes the last one up to a time, and this one is rounded.
      if (value.type === 'key' && value.timestamp > time * 1e6) return (value.timestamp + 1) / 1e6
    }
  } finally {
    void reader.cancel().catch(() => {})
  }
}

/** Decode a track with the platform. A decoder can fail while the media is fine, or at a
 * single damaged place. If no other kind is left, a new one takes over. `open` starts one,
 * in hardware if possible when asked to. */
export async function decodeTrack<T extends EncodedAudioChunk | EncodedVideoChunk>(
  start: number,
  read: (start: number) => ReadableStream<T>,
  open: (hardware: boolean) => Decoder,
  signal: AbortSignal,
  room: () => boolean,
  flow: Flow,
  last: () => boolean,
) {
  const renewals = new DecoderRenewals()
  try {
    for (let from: number | undefined = start; from !== undefined;) {
      const input = read(from)
      signal.throwIfAborted()
      const decoder = open(renewals.hardware)
      await feed(input.getReader(), decoder, signal, room, flow)
      const { failure } = flow
      if (!failure || signal.aborted) return
      if (decoder.state !== 'closed') decoder.close()
      const only = last()
      const gap = only || taken(failure.error) ? renewals.fail(flow.renew()) : undefined
      if (gap === undefined || (gap && !only)) throw failure.error
      from = Math.max(start, flow.returned / 1e6)
      if (gap) from = await keyBehind(read(from), from + gap)
      // A paused player has enough to show. Without this it would take a new decoder in
      // the background each time, only to lose that one too.
      while (!room() && !signal.aborted) await flow.wait()
    }
  } finally {
    renewals.free()
  }
}

export class Flow {
  // Pictures before a seek target replace each other in the queue, so the
  // decoder can take a deeper run of packets until the target arrives.
  prerolling = false
  private resume?: () => void
  private unanswered = 0
  // Timestamps the decoder has taken and not returned yet.
  private held: number[] = []
  private limit = 24
  private silentSince?: number
  /** Why the decoder stopped. */
  failure?: { error: unknown }
  /** Stops waiting for input. */
  interrupt?: () => void
  /** The timestamp of the latest output. */
  returned = -Infinity
  // The latest output before the last failure. A new decoder repeats what led to it.
  private repeated = -Infinity

  // decodeQueueSize counts pending requests, not decoded output. A device
  // can acknowledge every packet without ever producing a frame. Allow
  // reordering and device warmup, then let the track's fallback policy run.
  submit(decoder: Decoder, chunk: EncodedAudioChunk | EncodedVideoChunk) {
    if (this.unanswered >= 64) throw new Error('WebCodecs stopped producing output.')
    this.unanswered++
    this.held.push(chunk.timestamp)
    decoder.decode(chunk)
  }
  // Output follows presentation order, so anything earlier will not come.
  produced(timestamp: number) {
    this.unanswered = 0
    this.held = this.held.filter((time) => time > timestamp)
    this.returned = Math.max(this.returned, timestamp)
    this.wake()
  }

  fail(error: unknown) {
    this.failure ??= { error }
    this.interrupt?.()
    this.wake()
  }

  /** Whether a decoder that took over still works on what the last one returned. */
  repeats(timestamp: number) {
    if (timestamp > this.repeated) return false
    this.produced(timestamp)
    return true
  }

  /** Expect output from another decoder. Tells whether the failed one returned any. */
  renew() {
    const fresh = this.returned > this.repeated
    this.repeated = this.returned
    this.failure = undefined
    this.unanswered = 0
    this.held = []
    this.silentSince = undefined
    return fresh
  }

  // WebKit takes every packet at once and returns the pictures much later.
  // Its decodeQueueSize stays at zero until a burst overflows the queue.
  get full() {
    return this.held.length >= this.limit
  }

  /** Wait for output. A decoder that needs more input before it can deliver
   * anything stays silent. Let it have more. */
  async drain() {
    const before = this.held
    // Playback wakes this wait for its own reasons too. Those must not start
    // the count again, or a decoder that has died would never be noticed.
    this.silentSince ??= performance.now()
    const patience = this.silentSince + 100 - performance.now()
    const timer = setTimeout(() => this.wake(), Math.max(0, patience))
    await this.wait()
    clearTimeout(timer)
    if (this.held !== before) this.silentSince = undefined
    else if (performance.now() - this.silentSince >= 100) {
      this.silentSince = undefined
      this.limit += 8
    }
  }

  wait() {
    return new Promise<void>((resolve) => {
      this.resume = resolve
    })
  }
  wake() {
    this.resume?.()
    this.resume = undefined
  }
}

type Pictures = { output: (frame: VideoFrame) => void; error: (error: DOMException) => void }
type Device = { decoder: VideoDecoder; to: Pictures }
const discard: Pictures = { output: (frame) => frame.close(), error: () => {} }
const devices = new WeakMap<VideoDecoderConfig, Device>()

/** The platform decoder for one seek of a file. A seek resets the device and
 * hands it to the next position, which spares the browser a new decoder
 * session. Anything else that ends the seek closes it. */
export function fileDecoder(
  config: VideoDecoderConfig,
  to: Pictures,
  flow: Flow,
  signal: AbortSignal,
) {
  let device = devices.get(config)
  devices.delete(config)
  if (device && device.decoder.state !== 'closed') device.to = to
  else {
    const fresh: Device = {
      to,
      decoder: new VideoDecoder({
        output: (frame) => fresh.to.output(frame),
        error: (error) => fresh.to.error(error),
      }),
    }
    device = fresh
  }
  const held = device
  const { decoder } = held
  decoder.configure(config)
  signal.addEventListener(
    'abort',
    () => {
      flow.wake()
      if (decoder.state === 'closed') return
      held.to = discard
      decoder.ondequeue = null
      if (!superseded(signal.reason)) return decoder.close()
      // Drop the queued packets of the old position at once.
      decoder.reset()
      devices.set(config, held)
      // The next position starts in this same task. A seek that waits for
      // its source, or that changes decoder, leaves the device unclaimed.
      queueMicrotask(() => {
        if (devices.get(config) !== held) return
        devices.delete(config)
        decoder.close()
      })
    },
    { once: true },
  )
  return decoder
}

export function closeDecoder(decoder: Decoder, flow: Flow, signal: AbortSignal) {
  signal.addEventListener(
    'abort',
    () => {
      flow.wake()
      if (decoder.state !== 'closed') decoder.close()
    },
    { once: true },
  )
}

export function copyAudio(data: AudioData, codec: string) {
  const { numberOfFrames: length, numberOfChannels: channels, sampleRate: rate, timestamp } = data
  const samples = new Float32Array(length * channels)
  for (let i = 0; i < channels; i++) {
    const plane = samples.subarray(i * length, (i + 1) * length)
    data.copyTo(plane, { planeIndex: i, format: 'f32-planar' })
  }
  return audioBuffer(forSpeakers({ samples, channels, rate, timestamp }, codec))
}
