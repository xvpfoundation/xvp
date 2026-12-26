import { LinkedCompressor } from '../generated/xvp.js'
import type { Planar } from './codecs'
import type { DynamicRange } from './sdk'

function detector({ thresholdDb, ratio, releaseMs }: DynamicRange) {
  return new LinkedCompressor(thresholdDb, ratio, releaseMs)
}

export function checkedCurve({ thresholdDb, ratio, releaseMs }: DynamicRange) {
  const values = { thresholdDb, ratio, releaseMs }
  if (![thresholdDb, ratio, releaseMs].every(Number.isFinite))
    throw new RangeError('Expected finite compression settings.')
  try {
    detector(values).free()
  } catch {
    throw new RangeError('Invalid dynamic range settings.')
  }
  return values
}

// One detector spans adjacent decoder packets. A seek replaces the whole
// segment. A gap or format change cannot inherit the last loud peak.
export class FileCompression {
  private stage?: LinkedCompressor
  private next = 0
  private channels = 0
  private rate = 0

  constructor(
    private readonly curve: DynamicRange,
    private readonly tickUs: number,
  ) {}

  apply({ samples, channels, rate, timestamp }: Planar) {
    if (
      !Number.isFinite(timestamp) ||
      channels < 1 ||
      channels > 8 ||
      samples.length > channels * 65536
    )
      throw new Error('Invalid compression input.')
    if (
      !this.stage ||
      channels !== this.channels ||
      rate !== this.rate ||
      Math.abs(timestamp - this.next) > Math.max(2, Math.min(1000, this.tickUs))
    ) {
      this.dispose()
      this.stage = detector(this.curve)
      this.rate = rate
      this.channels = channels
    }
    if (!this.stage.process(samples, channels, rate)) throw new Error('Invalid compression input.')
    this.next = timestamp + ((samples.length / channels) * 1e6) / rate
  }

  dispose() {
    this.stage?.free()
    this.stage = undefined
  }
}
