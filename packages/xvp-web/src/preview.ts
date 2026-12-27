import { OutputQueue } from '../generated/files.js'
import { usesFFmpeg } from './codecs'
import { closeDecoder, Flow } from './decode'
import { packets } from './file'
import type { Media } from './media'
import { pictureReader } from './pictures'
import type { Source } from './source'
import { anySignal } from './signals'

/** Paint the picture shown at a time in seconds. The browser decodes most
 * files and segments, without loading the software decoder. */
export async function drawPicture(
  file: Source,
  media: Media,
  seconds: number,
  signal: AbortSignal,
  paint: (frame: VideoFrame) => void,
) {
  if (!media.videoDecoder) throw new Error('This source has no picture.')
  if (media.videoDecoder !== 'software') {
    // A device can refuse one more decoder. Then the software decoder takes over. Without
    // that one, the browser may have another decoder in hardware.
    const usual = media.videoDecoder
    const decoders = [usual]
    if (typeof usual === 'object' && !usesFFmpeg())
      decoders.push({ ...usual, hardwareAcceleration: 'prefer-hardware' })
    for (const decoder of decoders) {
      const queue = new OutputQueue(0, seconds, media.origin)
      try {
        return paint(await firstFrame(file, { ...media, videoDecoder: decoder }, queue, signal))
      } catch (error) {
        // If the file itself is at fault, the last decoder reports the same reason.
        signal.throwIfAborted()
        if (!usesFFmpeg() && decoder === decoders.at(-1)) throw error
      } finally {
        queue.free()
      }
    }
  }
  const queue = new OutputQueue(0, seconds, media.origin)
  try {
    paint(await decodedFrame(file, { ...media, videoDecoder: 'software' }, queue, signal))
  } finally {
    queue.free()
  }
}

const firstFrame = (file: Source, media: Media, queue: OutputQueue, signal: AbortSignal) =>
  typeof media.videoDecoder === 'object'
    ? platformFrame(file, media, media.videoDecoder, queue, signal)
    : decodedFrame(file, media, queue, signal)

// The caller owns the queue and must paint the borrowed frame before freeing it.
async function decodedFrame(file: Source, media: Media, queue: OutputQueue, signal: AbortSignal) {
  const reader = pictureReader(file, media, queue.start(), signal)
  try {
    for (;;) {
      const { done, value } = await reader.read()
      if (done) queue.finish_video()
      else queue.picture(value.timestamp, value)
      const frame = queue.preview()
      if (frame) return frame
      if (done) throw new Error('No preview frame is available.')
    }
  } finally {
    await reader.cancel().catch(() => {})
  }
}

async function platformFrame(
  file: Source,
  media: Media,
  config: VideoDecoderConfig,
  queue: OutputQueue,
  external: AbortSignal,
) {
  const finished = new AbortController()
  const signal = anySignal([external, finished.signal])
  const flow = new Flow()
  let failure: unknown
  const decoder = new VideoDecoder({
    output: (frame) => {
      if (signal.aborted) return frame.close()
      flow.produced(frame.timestamp)
      queue.picture(frame.timestamp, frame)
    },
    error: (error) => {
      failure = error
      flow.wake()
    },
  })
  decoder.ondequeue = () => flow.wake()
  closeDecoder(decoder, flow, signal)
  const reader = packets(
    file,
    'video',
    queue.start(),
    signal,
    media.fullReader,
    media.videoIndex,
  ).getReader()
  try {
    decoder.configure(config)
    for (let ended = false; ;) {
      const frame = queue.preview()
      if (frame) return frame
      if (failure) throw failure
      if (ended) throw new Error('No preview frame is available.')
      if (decoder.decodeQueueSize > 8) await flow.wait()
      else if (flow.full) await flow.drain()
      else {
        const { done, value } = await reader.read()
        signal.throwIfAborted()
        if (done) {
          await decoder.flush()
          queue.finish_video()
          ended = true
        } else flow.submit(decoder, value)
      }
      signal.throwIfAborted()
    }
  } finally {
    // The queue holds the picture. The caller paints it before freeing that.
    finished.abort()
    await reader.cancel().catch(() => {})
  }
}
