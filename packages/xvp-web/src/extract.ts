import { DecodeInterval } from '../generated/files.js'
import { decoded, pixelReader } from './codecs'
import { inspect } from './media'
import { soundReader } from './sound'
import { resolveFile } from './source'
import { requestPolicy } from './requests'
import type { DecodeOptions, DecodeResult, RandomAccessSource } from './sdk'
import { anySignal } from './signals'

// A consumer can delay one reader without retaining a queue of frames.
// On cancellation release even a borrowed frame whose consumer never settles.
async function delivered(result: void | Promise<void>, signal: AbortSignal) {
  if (!result) return
  let stop: () => void
  const cancelled = new Promise<never>((_, reject) => {
    stop = () => reject(signal.reason)
    if (signal.aborted) stop()
    else signal.addEventListener('abort', stop, { once: true })
  })
  try {
    await Promise.race([result, cancelled])
  } finally {
    signal.removeEventListener('abort', stop!)
  }
}

export async function extract(
  source: Blob | URL | RandomAccessSource,
  { start = 0, end, requests, signal: external, onVideo, onPixels, onAudio }: DecodeOptions,
): Promise<DecodeResult> {
  if (
    (!onVideo && !onPixels && !onAudio) ||
    (onVideo && onPixels) ||
    (onPixels !== undefined && typeof onPixels !== 'function') ||
    (onVideo !== undefined && typeof onVideo !== 'function') ||
    (onAudio !== undefined && typeof onAudio !== 'function')
  )
    throw new TypeError('Supply one picture callback, a PCM callback or both.')
  if (
    !Number.isFinite(start) ||
    !Number.isFinite(end) ||
    start < 0 ||
    end <= start ||
    end - start > 300
  )
    throw new RangeError('Choose an interval of up to 300 seconds.')
  const stop = new AbortController()
  const signal = anySignal([stop.signal, AbortSignal.timeout(300000), external])
  signal.throwIfAborted()
  const tasks: Promise<void>[] = []
  let interval: DecodeInterval | undefined
  let pictures = 0,
    samples = 0
  try {
    const file = await resolveFile(
      source instanceof URL ? source.href : source,
      signal,
      source instanceof URL ? requestPolicy(source, requests) : undefined,
    )
    const media = await inspect(file, signal, { forceSoftware: true })
    media.plan.free()
    signal.throwIfAborted()
    if ((onVideo || onPixels) && !media.videoDecoder) throw new Error('Missing video track.')
    if (onAudio && !media.audioDecoder) throw new Error('Missing decodable audio track.')
    const clip = (interval = new DecodeInterval(media.origin, start, end, media.duration))
    if (onVideo || onPixels)
      tasks.push(
        (async () => {
          const reader = onPixels
            ? pixelReader(file, clip.seek_time(), signal)
            : decoded(file, 'video', clip.seek_time(), signal)
          try {
            while (true) {
              const { value, done } = await reader.read()
              if (done) break
              try {
                signal.throwIfAborted()
                const selection = clip.select(value.timestamp, undefined, 1)
                if (!selection) break
                if (!selection.length) continue
                const time = selection[0]!
                const response =
                  'picture' in value ? onPixels!(value.picture, time) : onVideo!(value, time)
                await delivered(response, signal)
                pictures++
              } finally {
                if (!('picture' in value)) value.close()
              }
            }
          } finally {
            await reader.cancel().catch(() => {})
          }
        })(),
      )
    if (onAudio)
      tasks.push(
        (async () => {
          const reader = soundReader(file, media, clip.seek_time(), signal)
          try {
            while (true) {
              const { value, done } = await reader.read()
              signal.throwIfAborted()
              if (done) break
              const { rate, channels, samples: pcm, timestamp } = value
              const length = pcm.length / channels
              if (
                !Number.isInteger(length) ||
                !Number.isInteger(channels) ||
                channels < 1 ||
                channels > 64
              )
                throw new Error('Invalid PCM layout.')
              const selection = clip.select(timestamp, rate, length)
              if (!selection) break
              if (!selection.length) continue
              const first = selection[1]!,
                count = selection[2]!
              const planes = Array.from({ length: channels }, (_, i) => {
                const index = i * length + first
                return pcm.subarray(index, index + count)
              })
              await delivered(
                onAudio({ position: selection[0]!, sampleRate: rate, planes }),
                signal,
              )
              samples += count
            }
          } finally {
            await reader.cancel().catch(() => {})
          }
        })(),
      )
    await Promise.all(tasks)
    signal.throwIfAborted()
    return { pictures, samples }
  } finally {
    stop.abort()
    await Promise.allSettled(tasks)
    interval?.free()
  }
}
