import { box_size, CmafChunks } from '../generated/xvp.js'

/** What arrived is not what was asked for. */
export class Damage extends Error {}

/** Finds the boxes of media that arrives in blocks. */
class Boxes {
  private readonly header = new Uint8Array(16)
  private filled = 0
  /** How much of the current box is still to come. */
  private left = 0
  /** Whether a box began. Until then this can be something else than media. */
  begun = false

  /** Asks for the size of a box when its header is here. */
  constructor(private readonly size: (header: Uint8Array, first: boolean) => number) {}

  /** Whether all of the last box is here. */
  get between() {
    return !this.left && !this.filled
  }

  get whole() {
    return this.begun && (this.between || this.left === Infinity)
  }

  accept(block: Uint8Array) {
    for (let at = 0; at < block.length;) at += this.step(block, at)
  }

  /** Read on in the current box. Returns how many bytes that took. */
  private step(block: Uint8Array, at: number) {
    if (this.left) {
      const count = Math.min(this.left, block.length - at)
      this.left -= count
      return count
    }
    const view = new DataView(this.header.buffer)
    const long = this.filled >= 8 && view.getUint32(0) === 1
    const part = block.subarray(at, at + (long ? 16 : 8) - this.filled)
    this.header.set(part, this.filled)
    this.filled += part.length
    if (this.filled === 16 || (this.filled === 8 && view.getUint32(0) !== 1)) {
      this.left = this.size(this.header.slice(0, this.filled), !this.begun) - this.filled
      this.begun = true
      this.filled = 0
    }
    return part.length
  }
}

const media = (header: Uint8Array, first: boolean) => {
  try {
    return box_size(header, first) ?? Infinity
  } catch (cause) {
    throw new Damage('This is not a media segment.', { cause })
  }
}

/** Follows one attempt to load something. */
export type Watch = {
  /** Ask the server itself, because a cache can have a bad copy. */
  fresh?: boolean
  signal: AbortSignal
  expect: (length: string | null, started?: number, answered?: number) => void
  arrived: (count: number) => void
}

/** Times a segment that arrives while it is recorded. The wait between two of
 * its pieces belongs to the encoder, not to the network. */
export class PieceClock {
  private readonly chunks = new CmafChunks()
  private readonly boxes = new Boxes((header) => this.chunks.header(header))
  private idle = true
  private seen = performance.now()
  private elapsed = 0
  /** Whether its boxes make sense so far. */
  private clear = true

  accept(block: Uint8Array) {
    const now = performance.now()
    if (!this.idle) this.elapsed += now - this.seen
    this.seen = now
    try {
      if (this.clear) this.boxes.accept(block)
      this.idle = this.clear && this.boxes.between && this.chunks.boundary()
    } catch {
      // There are no pauses to leave out then.
      this.clear = this.idle = false
    }
  }

  /** Milliseconds that the pieces took. A server that gives up in the middle of
   * one ends its response like any other, so that is an error here. */
  finish() {
    this.free()
    if (this.clear && !this.idle) throw new Error('A live segment is incomplete.')
    return this.elapsed || 1
  }

  free() {
    this.chunks.free()
  }
}

/** The beginning of a fragment that an output has from a download that broke off. Its
 * parser waits for the rest. */
export class Beginning {
  length = 0
  /** Nothing goes on from here, because the output was sent somewhere else. */
  void = false
  private readonly blocks: Uint8Array[] = []

  constructor(
    readonly offset: number,
    /** Where the media ended that played before it. */
    readonly from: number,
  ) {}

  add(block: Uint8Array) {
    this.blocks.push(block)
    this.length += block.length
  }

  /** Whether a fragment has the same beginning. */
  fits(whole: Uint8Array) {
    if (whole.length < this.length) return false
    let at = 0
    // A plain loop, because this can be many megabytes.
    for (const block of this.blocks)
      for (let i = 0; i < block.length; i++) if (block[i] !== whole[at++]) return false
    return true
  }
}

// A clear media fragment that reaches Media Source while it downloads, so
// a picture can appear before the last byte. The request keeps its retries:
// a new attempt starts the fragment again from its first byte.
export class Fragment {
  private pending: Uint8Array<ArrayBuffer>[] = []
  private readonly prefix = new Uint8Array(65536)
  private filled = 0
  private attempt = 0
  private bytes?: Uint8Array<ArrayBuffer>
  private failure?: { error: unknown }
  private changed?: () => void
  private boxes = new Boxes(media)
  private pace?: PieceClock
  /** Milliseconds that the pieces of a growing segment took. */
  elapsed?: number

  constructor(
    private readonly progressive: (
      track: number,
      mime: string,
      offset: number,
      fragment: Fragment,
    ) => Promise<Uint8Array<ArrayBuffer>>,
    private readonly growing = false,
  ) {
    if (growing) this.pace = new PieceClock()
  }

  accept(block: Uint8Array<ArrayBuffer>) {
    this.boxes.accept(block)
    this.pace?.accept(block)
    this.pending.push(block)
    const room = this.prefix.length - this.filled
    if (room) {
      this.prefix.set(block.length > room ? block.subarray(0, room) : block, this.filled)
      this.filled += Math.min(room, block.length)
    }
    this.notify()
  }

  restart() {
    this.boxes = new Boxes(media)
    this.pace?.free()
    this.pace = this.growing ? new PieceClock() : undefined
    this.pending = []
    this.filled = 0
    this.attempt++
    this.notify()
  }

  settle(response: Promise<{ bytes: Uint8Array<ArrayBuffer> }>) {
    const done = response.then(({ bytes }) => {
      const { pace } = this
      this.pace = undefined
      this.elapsed = pace?.finish()
      if (!this.boxes.whole) throw new Damage('A media segment is incomplete.')
      this.bytes = bytes
    })
    done
      .catch((error: unknown) => {
        this.failure = { error }
      })
      .finally(() => {
        this.pace?.free()
        this.pace = undefined
        this.notify()
      })
  }

  private notify() {
    this.changed?.()
    this.changed = undefined
  }

  private change() {
    return new Promise<void>((resolve) => {
      const earlier = this.changed
      this.changed = () => {
        earlier?.()
        resolve()
      }
    })
  }

  // The header of the first movie fragment says when it starts. The engine
  // looks no further than this prefix.
  private described() {
    if (this.filled === this.prefix.length) return true
    const view = new DataView(this.prefix.buffer, 0, this.filled)
    for (let at = 0; at + 8 <= this.filled;) {
      const size = view.getUint32(at)
      if (size < 8) return false
      if (view.getUint32(at + 4) === 0x6d6f6f66) return at + size <= this.filled
      at += size
    }
    return false
  }

  /** The start of the fragment, as soon as its timing can be read. */
  async head() {
    while (!this.bytes && !this.failure && !this.described()) await this.change()
    if (this.failure) throw this.failure.error
    return this.bytes ?? this.prefix.slice(0, this.filled)
  }

  /** All of it, once it is here. */
  async whole() {
    while (!this.bytes && !this.failure) await this.change()
    if (this.failure) throw this.failure.error
    return this.bytes!
  }

  get complete() {
    return this.bytes
  }

  get error() {
    return this.failure
  }

  get revision() {
    return this.attempt
  }

  /** Blocks that arrived since the last call. */
  take() {
    if (!this.boxes.begun) return []
    const blocks = this.pending
    this.pending = []
    return blocks
  }

  next() {
    return this.change()
  }

  /** Append the rest as it arrives. Resolves with the complete fragment. */
  finish(track: number, mime: string, offset: number) {
    return this.progressive(track, mime, offset, this)
  }
}
