import type { Planar } from './codecs'

// Each input owns its planes. Bound both retained bytes and the number of
// decoder calls per pull, even for streams delivering a single sample at once.
const maxBytes = 64 * 1024
const maxBlocks = 64
const frames = (block: Planar) => block.samples.length / block.channels

function join(blocks: Planar[], length: number): Planar {
  const first = blocks[0]!
  if (blocks.length === 1) return first
  const samples = new Float32Array(length * first.channels)
  let offset = 0
  for (const block of blocks) {
    const count = frames(block)
    for (let channel = 0; channel < first.channels; channel++) {
      const start = channel * count
      samples.set(block.samples.subarray(start, start + count), channel * length + offset)
    }
    offset += count
  }
  return { ...first, samples }
}

/** One result per host pull. Keep at most one lookahead block across a cut.
 * The worker and this reader belong to one file track and seek generation. */
export class PcmReader {
  private held?: Planar
  private ended = false

  async read(pull: () => Promise<Planar | 'damage' | 'end'>): Promise<Planar | undefined> {
    if (this.ended) return
    let first = this.held ?? (await pull())
    this.held = undefined
    while (first === 'damage') first = await pull()
    if (first === 'end') {
      this.ended = true
      return
    }
    const target = first.rate / 100
    let length = frames(first)
    if (length >= target || first.samples.byteLength >= maxBytes) return first

    const blocks = [first]
    while (length < target && blocks.length < maxBlocks) {
      const block = await pull()
      if (block === 'end') {
        this.ended = true
        break
      }
      if (block === 'damage') break
      const count = frames(block)
      // Compare against the original anchor, never a sum of rounded block
      // durations. Allow only the rounding of the two microsecond timestamps.
      const expected = first.timestamp + (length * 1e6) / first.rate
      if (
        block.rate !== first.rate ||
        block.channels !== first.channels ||
        !(Math.abs(block.timestamp - expected) <= 1) ||
        count >= target ||
        (length + count) * first.channels * Float32Array.BYTES_PER_ELEMENT > maxBytes
      ) {
        this.held = block
        break
      }
      blocks.push(block)
      length += count
    }
    return join(blocks, length)
  }
}
