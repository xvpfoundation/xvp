import type { Segment } from './segment'
import { closeDecoder, copyAudio } from './decode'
import { RadioFrames, RadioBlocks } from '../generated/xvp.js'
import { broadcastRead, continuousResponse, type RequestPolicy } from './requests'
import { anySignal } from './signals'

export class RadioFormatError extends Error {}

// Keep an incomplete metadata block out of both the decoder and UI. Bound
// every audio append even when fetch yields a large or fragmented body.
async function readRadio(
  address: string,
  policy: RequestPolicy | undefined,
  signal: AbortSignal,
  append: (audio: Uint8Array<ArrayBuffer>) => Promise<void>,
  publish: (title: string) => void,
) {
  const response = await continuousResponse(address, policy, { kind: 'icy', signal })
  const reader = response.body?.getReader()
  let parser: RadioBlocks | undefined
  try {
    if (!reader || response.status !== 200)
      throw Object.assign(new Error('Cannot open radio.'), { status: response.status })
    const interval = response.headers.get('icy-metaint') ?? ''
    if (
      !/^\d{1,7}$/.test(interval) ||
      Number(interval) < 512 ||
      Number(interval) > 1048576 ||
      !/^audio\/mpeg(?:;|$)/i.test(response.headers.get('Content-Type') ?? '')
    ) {
      throw new RadioFormatError('Expected MP3 with a visible ICY metadata interval.')
    }
    parser = new RadioBlocks(Number(interval))
    const batch = new Uint8Array(4096)
    let filled = 0
    for (;;) {
      const { value, done } = await broadcastRead(reader, policy)
      signal.throwIfAborted()
      if (done) throw new Error('Radio stream ended.')
      let pos = 0
      while (pos < value.length) {
        signal.throwIfAborted()
        const n = parser.audio(Math.min(value.length - pos, batch.length - filled))
        if (n) {
          batch.set(value.subarray(pos, pos + n), filled)
          pos += n
          filled += n
          if (filled === batch.length || parser.needed()) {
            await append(batch.subarray(0, filled))
            filled = 0
          }
        } else {
          const part = value.subarray(pos, pos + parser.needed())
          pos += part.length
          const title = parser.accept(part)
          if (title !== undefined) publish(title)
        }
      }
    }
  } finally {
    parser?.free()
    await reader?.cancel().catch(() => {})
  }
}

export async function decodeRadio(
  address: string,
  policy: RequestPolicy | undefined,
  segment: Segment,
  publish: (start: number, title: string) => void,
) {
  if (!window.AudioDecoder) throw new RadioFormatError('MP3 radio requires WebCodecs audio.')
  const { audio, queue, lifetime } = segment
  queue.finish_video()
  const controller = new AbortController()
  const signal = anySignal([controller.signal, lifetime.signal])
  const frames = new RadioFrames()
  let tail = new Uint8Array()
  let decoder: AudioDecoder | undefined
  const stop = () => controller.abort(new RadioFormatError('Cannot decode MP3 radio.'))
  async function append(bytes: Uint8Array<ArrayBuffer>) {
    const data = new Uint8Array(tail.length + bytes.length)
    data.set(tail)
    data.set(bytes, tail.length)
    let pos = 0
    while (pos < data.length) {
      signal.throwIfAborted()
      const timestamp = Math.round(frames.position() * 1e6)
      let n: number
      try {
        // At most 1441 bytes per frame plus the next sync header.
        n = frames.scan(data.subarray(pos, pos + 1445))
      } catch {
        throw new RadioFormatError('Invalid MPEG-1 Layer III station.')
      }
      if (!n) break
      if (n < 0) {
        pos -= n
        continue
      }
      if (!decoder) {
        const config = {
          codec: 'mp3',
          sampleRate: frames.rate(),
          numberOfChannels: frames.channels(),
        }
        if (!(await AudioDecoder.isConfigSupported(config)).supported)
          throw new RadioFormatError('MP3 radio requires WebCodecs MP3 support.')
        signal.throwIfAborted()
        decoder = new AudioDecoder({
          error: stop,
          output(block) {
            try {
              if (signal.aborted || !block.numberOfFrames) return
              audio.produced(block.timestamp)
              segment.hear(block.timestamp, copyAudio(block, config.codec))
            } catch {
              stop()
            } finally {
              block.close()
            }
          },
        })
        closeDecoder(decoder, audio, signal)
        decoder.ondequeue = () => audio.wake()
        decoder.configure(config)
      }
      while (!segment.audioRoom() || decoder.decodeQueueSize >= 4) {
        await audio.wait()
        signal.throwIfAborted()
      }
      audio.submit(
        decoder,
        new EncodedAudioChunk({ type: 'key', timestamp, data: data.subarray(pos, pos + n) }),
      )
      pos += n
    }
    tail = data.slice(pos)
  }
  try {
    await readRadio(address, policy, signal, append, (title) => publish(frames.position(), title))
  } catch (error) {
    if (controller.signal.aborted) throw controller.signal.reason
    throw error
  } finally {
    controller.abort()
    frames.free()
  }
}
