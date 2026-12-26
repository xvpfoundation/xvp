// Seconds the audio device may already have rendered past its clock, and the
// length of the crossfade between two voices.
const LEAD = 0.02
const FADE = 0.01

// The transport crosses a nanosecond Duration boundary. A rounding error
// of just 0.000016 samples can trigger fractional-delay interpolation in
// Web Audio. Snap only an integral sample time within that conversion error.
function sampleTime(seconds: number, rate: number) {
  const aligned = Math.round(seconds * rate) / rate
  return Math.abs(seconds - aligned) <= 1e-9 ? aligned : seconds
}

/** Plays scheduled sound. A new speed or clock needs another take of the same
 * recording, and two takes never line up. Let the first fade as the second
 * comes in, so that nobody hears the seam. */
export class Voices {
  private voice?: GainNode
  // When the outgoing voice falls silent, set while another takes over.
  private until = 0

  constructor(
    private readonly context: AudioContext,
    private readonly output: () => AudioNode,
  ) {}

  /** Run a task that stops the scheduled sounds and starts their successors. */
  replace(task: () => void) {
    if (!this.voice) return task()
    const start = this.context.currentTime + LEAD
    this.voice.gain.setTargetAtTime(0, start, FADE / 5)
    this.voice = undefined
    this.until = start + FADE
    try {
      task()
    } finally {
      this.until = 0
    }
  }

  private current() {
    if (this.voice) return this.voice
    const voice = (this.voice = this.context.createGain())
    voice.connect(this.output())
    if (this.until) {
      voice.gain.setValueAtTime(0, 0)
      voice.gain.setTargetAtTime(1, this.until - FADE, FADE / 5)
    }
    return voice
  }

  /** Start sound at a time on the context's clock, skipping `trim` seconds of
   * the buffer, and end it at `end` if that comes first. */
  start(buffer: AudioBuffer, when: number, trim: number, rate: number, end?: number) {
    const source = this.context.createBufferSource()
    source.buffer = buffer
    source.playbackRate.value = rate
    source.connect(this.current())
    // A sound that starts late pushes into the next one. Join a running clock
    // a moment ahead instead, while the outgoing voice still plays.
    const late = this.until ? Math.max(0, this.until - FADE - when) : 0
    when += late
    trim += late * rate
    const started = trim < buffer.duration
    if (started) {
      const { sampleRate } = this.context
      source.start(sampleTime(when, sampleRate), sampleTime(trim, buffer.sampleRate))
      if (end !== undefined && when + (buffer.duration - trim) / rate > end)
        source.stop(sampleTime(end, sampleRate))
    }
    return {
      source,
      stop: () => {
        if (started) source.stop(this.until)
      },
    }
  }
}
