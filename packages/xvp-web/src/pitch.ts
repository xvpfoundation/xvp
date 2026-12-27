import { type OutputQueue } from '../generated/files.js'
import { PitchShift } from '../generated/xvp.js'
import type { Planar } from './codecs'
import { FileCompression } from './compression'
import type { DynamicRange } from './sdk'

export function audioBuffer({ samples, channels, rate }: Planar) {
  const length = samples.length / channels
  const buffer = new AudioBuffer({ length, sampleRate: rate, numberOfChannels: channels })
  for (let i = 0; i < channels; i++)
    buffer.copyToChannel(samples.subarray(i * length, (i + 1) * length), i)
  return buffer
}

// The most samples per channel the processors take at once.
const LIMIT = 65536

/** The reverse, from sample `first` on, up to the limit of the processors. */
export function planar(buffer: AudioBuffer, timestamp: number, first = 0): Planar {
  const { numberOfChannels: channels, sampleRate: rate } = buffer
  const length = Math.min(buffer.length - first, LIMIT)
  const samples = new Float32Array(length * channels)
  for (let i = 0; i < channels; i++)
    buffer.copyFromChannel(samples.subarray(i * length, (i + 1) * length), i, first)
  return { samples, channels, rate, timestamp }
}

/** The formats the pitch processor accepts. */
export const adjustable = (channels: number, rate: number) =>
  channels >= 1 && channels <= 8 && rate >= 8000 && rate <= 192000

/** Pass every block at the original pitch and speed. */
const bypassed = (semitones: number | null, speed: number) =>
  semitones === null || (semitones === 0 && speed === 1)

// Retain only the current continuous span. Decoder packet boundaries and
// the processor's overlap boundaries are independent. Timestamp output by
// the number of frames actually emitted, including the final short tail.
export class FilePitch {
  private stage?: PitchShift
  private start = 0
  private consumed = 0
  private produced = 0
  private rate = 0
  private channels = 0

  constructor(
    private readonly semitones: number,
    private readonly speed: number,
    private readonly tickUs: number,
    private readonly write: (block: Planar) => void,
  ) {}

  push({ samples, channels, rate, timestamp }: Planar) {
    if (!Number.isFinite(timestamp) || samples.length > channels * LIMIT)
      throw new Error('Invalid pitch input.')
    if (
      this.stage &&
      (rate !== this.rate ||
        channels !== this.channels ||
        Math.abs(timestamp - (this.start + (this.consumed * 1e6) / rate)) >
          Math.max(2, Math.min(1000, this.tickUs)))
    )
      this.finish()
    if (!this.stage) {
      this.stage = new PitchShift(rate, channels, this.semitones, this.speed)
      this.start = timestamp
      this.rate = rate
      this.channels = channels
      this.consumed = this.produced = 0
    }
    const result = this.stage.process(samples, false)
    this.consumed += samples.length / channels
    this.emit(result)
  }

  private emit(samples: Float32Array) {
    if (!samples.length) return
    // wasm-bindgen copies the result out of linear memory with slice().
    // Keep that owned array and copy only if a binding returns shared storage.
    const owned =
      samples.buffer instanceof ArrayBuffer
        ? (samples as Float32Array<ArrayBuffer>)
        : samples.slice()
    const timestamp = this.start + (this.produced * 1e6) / this.rate
    this.produced += samples.length / this.channels
    this.write({ timestamp, samples: owned, channels: this.channels, rate: this.rate })
  }

  /** Seconds of input that wait for more before they can be heard. */
  get pending() {
    return this.stage ? (this.consumed - this.produced) / this.rate : 0
  }

  finish() {
    if (!this.stage) return
    const tail = this.stage.process(new Float32Array(), true)
    this.dispose()
    this.emit(tail)
    if (this.produced !== this.consumed) throw new Error('Pitch processor lost audio frames.')
  }

  dispose() {
    this.stage?.free()
    this.stage = undefined
  }
}

type Block = { timestamp: number; buffer: AudioBuffer }
const end = ({ timestamp, buffer }: Block) => timestamp / 1e6 + buffer.duration

/** Decoded sound on its way to the output queue of one seek. The transport
 * resamples sound to change speed, which also moves its pitch, so correct the
 * pitch first. Keep the blocks still ahead of the playhead: another speed can
 * then process them again without a seek or a new request. */
export class SoundStage {
  private readonly blocks: Block[] = []
  // Blocks before this index have been processed.
  private next = 0
  private kept = 128
  private timer?: number
  private pitch?: FilePitch
  private compression?: FileCompression
  private finished = false

  constructor(
    private readonly queue: OutputQueue,
    private semitones: number | null,
    private speed: number,
    // Reports that the stage takes new sound again after a change.
    private readonly ready: () => void,
    private readonly tickUs = 0,
    private readonly curve?: DynamicRange,
  ) {
    this.rebuild()
  }

  private rebuild() {
    this.dispose()
    if (this.curve) this.compression = new FileCompression(this.curve, this.tickUs)
    if (!bypassed(this.semitones, this.speed))
      this.pitch = new FilePitch(this.semitones!, this.speed, this.tickUs, (block) =>
        this.write(block),
      )
  }

  /** Whether sound decoded before a change still waits to be processed. */
  get behind() {
    return this.next < this.blocks.length
  }

  /** The first block that is not entirely in the past. */
  private audible() {
    const last = this.blocks[this.next - 1]
    if (!last) return 0
    const from = end(last) - this.queue.sound_span() - (this.pitch?.pending ?? 0)
    const first = this.blocks.findIndex((block) => end(block) > from + 1e-6)
    return first < 0 ? this.next : first
  }

  /** Choose the pitch and the speed the transport plays at. */
  tune(semitones: number | null, speed: number) {
    const idle = bypassed(this.semitones, this.speed) && bypassed(semitones, speed)
    this.semitones = semitones
    this.speed = speed
    // The same samples suit the new speed. Only their start times change.
    if (idle) return this.queue.silence()
    const next = this.audible()
    this.queue.clear_sound()
    this.rebuild()
    this.next = next
    // Seconds of queued sound can take longer to process than one picture
    // stays up. Start with what plays next. Nobody sees a hidden page.
    this.catchUp(document.hidden ? Infinity : 0.1 + 0.15 * speed)
  }

  private catchUp(seconds: number) {
    clearTimeout(this.timer)
    for (const block of this.blocks.slice(this.next)) {
      this.next++
      this.process(block)
      seconds -= block.buffer.duration
      if (seconds <= 0) break
    }
    if (this.behind)
      this.timer = window.setTimeout(() => this.catchUp(document.hidden ? Infinity : 0))
    else {
      if (this.finished) this.pitch?.finish()
      this.ready()
    }
  }

  push(block: Block) {
    const behind = this.behind
    this.blocks.push(block)
    // Keep the order. The remaining sound is a few milliseconds away.
    if (behind) return
    this.process(block)
    this.next++
    if (this.blocks.length < this.kept) return
    this.next -= this.blocks.splice(0, this.audible()).length
    this.kept = Math.max(128, this.blocks.length * 2)
  }

  finish() {
    this.finished = true
    if (!this.behind) this.pitch?.finish()
  }

  private process({ timestamp, buffer }: Block) {
    const pitch = adjustable(buffer.numberOfChannels, buffer.sampleRate) ? this.pitch : undefined
    if (!pitch && !this.compression) return this.queue.sound(timestamp, buffer.duration, buffer)
    for (let at = 0; at < buffer.length; at += LIMIT) {
      const block = planar(buffer, timestamp + (at * 1e6) / buffer.sampleRate, at)
      if (pitch) pitch.push(block)
      else this.write(block)
    }
  }

  private write(block: Planar) {
    this.compression?.apply(block)
    const buffer = audioBuffer(block)
    this.queue.sound(block.timestamp, buffer.duration, buffer)
  }

  dispose() {
    clearTimeout(this.timer)
    this.pitch?.dispose()
    this.compression?.dispose()
    this.pitch = this.compression = undefined
  }
}
