import { AudioSequence } from '../generated/files.js'
import { extract } from './extract'
import type { AudioClip, PreparedAudio } from './sdk'
import { anySignal } from './signals'

// Keep the scheduling preference on the immutable program returned to
// the caller. Never retain the bytes or infer it from untrusted file tags.
const programs = new WeakSet<Blob>()

export function isProgram(source: unknown) {
  return source instanceof Blob && programs.has(source)
}

// Only typed-array views over ordinary buffers can become Blob parts.
function payload(bytes: Uint8Array) {
  return bytes.buffer instanceof ArrayBuffer
    ? new Uint8Array(bytes.buffer, bytes.byteOffset, bytes.byteLength)
    : bytes.slice()
}

export async function assemble(
  clips: Required<AudioClip>[],
  fade: number,
  external?: AbortSignal,
): Promise<PreparedAudio> {
  const signal = anySignal([AbortSignal.timeout(300000), external])
  const starts: number[] = []
  const parts: BlobPart[] = []
  const mono = new Float32Array()
  let mixer: AudioSequence | undefined
  let rate = 0,
    channels = 0,
    blocks = 0
  try {
    for (const { source, start, end } of clips) {
      signal.throwIfAborted()
      let first = true
      await extract(source, {
        start,
        end,
        signal,
        onAudio({ sampleRate, planes, position }) {
          if (++blocks > 65536 || planes[0]!.length > 65536)
            throw new RangeError('Audio sequence block limit exceeded.')
          if (!mixer) {
            rate = sampleRate
            channels = planes.length
            mixer = new AudioSequence(rate, channels, fade)
          }
          if (sampleRate !== rate || planes.length !== channels)
            throw new Error('Audio sequence requires matching sample rates and channel counts.')
          if (first) {
            starts.push(mixer.begin(start, end) / rate)
            first = false
          }
          const bytes = mixer.push(position, planes[0]!, planes[1] ?? mono)
          if (bytes.length) parts.push(payload(bytes))
        },
      })
      if (first) throw new Error('No audio samples in clip.')
    }
    signal.throwIfAborted()
    const active: AudioSequence = mixer!
    mixer = undefined // finish takes ownership, including on failure
    const final = payload(active.finish())
    const source = new Blob([final.subarray(0, 56), ...parts, final.subarray(56)], {
      type: 'audio/wav',
    })
    programs.add(source)
    return Object.freeze({
      source,
      starts: Object.freeze(starts),
      sampleRate: rate,
      duration: (source.size - 56) / (4 * channels * rate),
    })
  } finally {
    mixer?.free()
  }
}
