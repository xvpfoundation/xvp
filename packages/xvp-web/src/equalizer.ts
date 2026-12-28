import type { EqualizerPreset } from './sdk'

const presets: Record<EqualizerPreset, readonly number[]> = {
  flat: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
  voice: [-5, -4, -3, -1, 0, 2, 3, 2, 0, -1],
  bass: [4, 4, 3, 1, 0, 0, 0, 0, 0, 0],
  treble: [0, 0, 0, 0, 0, 0, 1, 2, 3, 4],
}

/** The flat path has no filters until the first adjustment. Once active,
 * smooth changes on the audio thread, including returning to flat. */
export class Equalizer {
  private bands?: BiquadFilterNode[]
  private readonly headroom: GainNode
  get active() {
    return Boolean(this.bands)
  }
  constructor(
    private readonly context: AudioContext,
    readonly input: GainNode,
    private readonly output: GainNode,
  ) {
    this.headroom = context.createGain()
    input.connect(output)
  }
  set(value: EqualizerPreset | readonly number[]) {
    const gains = typeof value === 'string' ? presets[value] : value
    if (
      !Array.isArray(gains) ||
      gains.length !== 10 ||
      !Array.from(gains).every((db) => Number.isFinite(db) && Math.abs(db) <= 12)
    )
      throw new RangeError('Use ten equalizer gains from −12 to +12 dB.')
    const ctx = this.context
    if (!this.bands) {
      if (gains.every((db) => db === 0)) return
      this.bands = gains.map(
        (_, i) =>
          new BiquadFilterNode(ctx, {
            type: 'peaking',
            frequency: Math.min(31.25 * 2 ** i, ctx.sampleRate / 2),
            Q: Math.SQRT2,
          }),
      )
      this.input.disconnect(this.output)
      let node: AudioNode = this.input.connect(this.headroom)
      for (const band of this.bands) node = node.connect(band)
      node.connect(this.output)
    }
    const now = ctx.currentTime
    const ramp = (param: AudioParam, target: number) => {
      param.cancelScheduledValues(now)
      param.setTargetAtTime(target, now, 0.015)
    }
    ramp(this.headroom.gain, 10 ** (-Math.max(0, ...gains) / 20))
    this.bands.forEach((band, i) =>
      ramp(band.gain, band.frequency.value < ctx.sampleRate / 2 ? gains[i]! : 0),
    )
  }
}
