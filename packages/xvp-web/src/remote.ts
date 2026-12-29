import { ByteRead, request_delay, request_overlap } from '../generated/xvp.js'
import { MediaError, SourceReadError } from './codecs'
import { mediaRequest, type RequestPolicy } from './requests'
import { Silence, anySignal } from './signals'

// What the window keeps and forgets at once.
const BLOCK = 64 * 1024
// Grow the window in 256 KiB steps, but start a seek close to its first sample.
const STEP = 4
// Blocks to keep behind and around the readers for a seek back: 16 MiB.
const BEHIND = 64 * STEP
// Blocks to keep ahead of a reader before the bit rate is known.
const AHEAD = 32 * STEP
// Blocks that a request asks for at least once playback reads the file.
const FLOW = 8 * STEP
// Blocks that hold the first pictures of most files, also where the index is at the end.
const START = 2 * STEP
// A reader waits this many blocks for an answer on its way rather than make a request.
const PATIENCE = 2 * STEP
// A block that takes longer than this comes over a slow link.
const SLOW = 3000 / STEP

type Wait = { readonly until: number; resolve(): void; reject(error: unknown): void }
/** Its first `filled` bytes are here. */
type Block = { readonly bytes: Uint8Array; filled: number; readonly waits: Set<Wait> }
/** One answer on its way. It brings the bytes from `at` to `end`. */
type Flow = {
  at: number
  readonly end: number
  stop(): void
  readonly opening?: boolean
  readonly landing?: boolean
  lead?: number
  /** The server has agreed to send it. */
  granted?: boolean
}
type Cursor = { at: number; run: number; ahead: boolean }

export type RemoteReader = {
  readonly size: number
  read(offset: number, count: number, signal: AbortSignal): Promise<Uint8Array>
  /** Say so if other readers are about to go on from here. */
  close(more?: boolean): void
}

/**
 * The bytes of one remote file, shared by every reader of that file. Video, audio and
 * text readers follow each other through it, so this window downloads a range once and
 * keeps it for the other readers and for the next seek.
 *
 * A request asks for as much as a reader is about to need, and its answer is used while
 * it arrives: a reader goes on as soon as its own bytes are here. Requests for one block
 * after the other would each wait for the server again. The first request was for the
 * start of the file, and its answer is used in the same way.
 */
export class RemoteBytes {
  private readonly blocks = new Map<number, Block>()
  private readonly flows = new Set<Flow>()
  private readonly readers = new Set<Cursor>()
  private readonly count: number
  // How many blocks the media takes. Behind it there can be an index, which nobody plays.
  private media: number
  // Resolves with the first read, which tells what the readers are after.
  private readonly asked = Promise.withResolvers<void>()
  // Until the readers that play the file begin, its start stays wanted, and so
  // does the place where the one that described it ended.
  private opening = true
  private header?: Flow
  private described?: Cursor
  private ahead = AHEAD
  // Smoothed time for one block in milliseconds.
  private pace = 0
  private responseWait = 0
  // Read ahead only while the source answers. A reader that waits for a
  // range makes the first request and the first one after any failure.
  private proven = false
  // A refusal the server will repeat, kept for the reader that arrives at
  // that range. It reports the refusal once without another request.
  private readonly refused = new Map<number, SourceReadError>()
  private failure: unknown

  constructor(
    private readonly address: string,
    readonly size: number,
    private readonly etag?: string,
    private readonly policy?: RequestPolicy,
  ) {
    this.count = this.media = Math.ceil(size / BLOCK)
  }

  /** The last sound or picture ends at this byte. */
  ends(offset: number) {
    this.media = Math.ceil(offset / BLOCK)
  }

  /** Keep about twelve seconds of media ahead, within 1 to 24 MiB. A source
   * that starts refusing requests is then reported within that time. */
  budget(bytesPerSecond: number) {
    if (!(bytesPerSecond > 0)) return
    this.ahead = Math.min(96 * STEP, Math.max(4 * STEP, Math.ceil((12 * bytesPerSecond) / BLOCK)))
  }

  /** Whether all is here that those who play the file still need. Text does not count, for
   * it leaves out most of the file. */
  get loaded() {
    const places = [...this.readers].filter(({ ahead, at }) => ahead && at >= 0)
    if (!places.length) return this.flows.size === 0
    let index = Math.min(...places.map(({ at }) => at))
    while (index < this.media && this.complete(index)) index++
    return index >= this.media
  }

  /** Sparse text gets by without the ranges that follow. */
  reader(ahead = true): RemoteReader {
    const cursor: Cursor = { at: -1, run: 0, ahead }
    this.readers.add(cursor)
    return {
      size: this.size,
      read: (offset, count, signal) => this.read(cursor, offset, count, signal),
      close: (more = false) => {
        if (more) this.described = cursor
        else this.leave(cursor)
      },
    }
  }

  /** Nobody will read the file any more. */
  close() {
    this.readers.clear()
    this.opening = false
    this.asked.resolve()
    this.trim()
  }

  private leave(cursor: Cursor) {
    this.readers.delete(cursor)
    this.opening = false
    this.trim()
  }

  private window({ run }: Cursor) {
    // Like a file system, trust a sequential reader a little more each time.
    return Math.min(this.ahead, (2 * STEP) << Math.min(run, 6))
  }

  private async read(cursor: Cursor, offset: number, count: number, signal: AbortSignal) {
    if (this.failure) throw this.failure
    const first = Math.floor(offset / BLOCK)
    const last = Math.floor((offset + count - 1) / BLOCK)
    const { described } = this
    if (last !== cursor.at) {
      const sequential =
        cursor.at >= 0 && last > cursor.at && last - cursor.at <= this.window(cursor) + 1
      if (!sequential) cursor.run = 0
      else if (Math.floor(cursor.at / STEP) !== Math.floor(last / STEP)) cursor.run++
      cursor.at = last
      if (described && described !== cursor) {
        this.described = undefined
        this.leave(described)
      }
      // The demuxer jumped. Ranges requested for the old position only
      // compete with the one it waits for now.
      if (!sequential) this.trim()
    }
    const parts: Promise<Block>[] = []
    for (let index = first; index <= last; index++) {
      const until = Math.min(BLOCK, offset + count - index * BLOCK)
      parts.push(this.wait(index, until, cursor, signal, first))
    }
    this.asked.resolve()
    this.pump()
    const blocks = await Promise.all(parts)
    const result = new Uint8Array(count)
    let written = 0
    for (const { bytes } of blocks) {
      const from = written ? 0 : offset - first * BLOCK
      const part = bytes.subarray(from, from + count - written)
      result.set(part, written)
      written += part.byteLength
    }
    if (written !== count) throw new SourceReadError('Short media range.')
    return result
  }

  /** The block, once its first `until` bytes are here. */
  private wait(
    index: number,
    until: number,
    cursor: Cursor,
    signal: AbortSignal,
    first: number,
  ): Promise<Block> {
    const block = this.block(index)
    // Move to the recent end.
    this.blocks.delete(index)
    this.blocks.set(index, block)
    if (block.filled >= until) return Promise.resolve(block)
    const refusal = this.refused.get(index)
    if (refusal) {
      this.refused.delete(index)
      return Promise.reject(refusal)
    }
    return new Promise((resolve, reject) => {
      const done = () => {
        block.waits.delete(wait)
        signal.removeEventListener('abort', abort)
      }
      const abort = () => {
        done()
        reject(signal.reason)
        this.trim()
      }
      const wait: Wait = {
        until,
        resolve: () => {
          done()
          resolve(block)
        },
        reject: (error) => {
          done()
          reject(error)
        },
      }
      if (signal.aborted) return reject(signal.reason)
      signal.addEventListener('abort', abort, { once: true })
      block.waits.add(wait)
      // Judge the distance to the start of this read, even for a very large picture.
      if (this.comes(index, PATIENCE + (index - first))) return
      // Sound can start several blocks past the key frame in the same response.
      // Let the picture reader have the connection until it catches up.
      const flow = this.bringer(index)
      if (cursor.ahead && flow && !flow.opening && index * BLOCK <= flow.at + FLOW * BLOCK) {
        const next = Math.floor(flow.at / BLOCK)
        for (const other of this.readers)
          if (other !== cursor && other.ahead && other.at >= next && other.at < index) return
      }
      this.ask(index, index + this.reach(cursor), !cursor.run && cursor.ahead && !this.opening)
    })
  }

  private block(index: number) {
    let block = this.blocks.get(index)
    if (!block) {
      const length = Math.min(BLOCK, this.size - index * BLOCK)
      block = { bytes: new Uint8Array(length), filled: 0, waits: new Set() }
      this.blocks.set(index, block)
    }
    return block
  }

  private complete(index: number) {
    const block = this.blocks.get(index)
    return block !== undefined && block.filled === block.bytes.length
  }

  /** The answer that brings the rest of a block, and of several the one closest to it. */
  private bringer(index: number) {
    const start = index * BLOCK
    const from = start + (this.blocks.get(index)?.filled ?? 0)
    const to = Math.min(start + BLOCK, this.size)
    let closest: Flow | undefined
    for (const flow of this.flows)
      if (flow.at <= from && flow.end >= to && !(closest && closest.at >= flow.at)) closest = flow
    return closest
  }

  /** Whether an answer brings the rest of a block, at most `patience` blocks from now. */
  private comes(index: number, patience = Infinity) {
    const flow = this.bringer(index)
    return flow !== undefined && index * BLOCK <= flow.at + patience * BLOCK
  }

  /** How many blocks behind a reader are worth a request. One that describes the file
   * jumps around in it, and cutting off a long answer costs a connection. */
  private reach(cursor: Cursor) {
    if (!cursor.ahead || (this.opening && !cursor.run)) return STEP - 1
    return this.soon(cursor)
  }

  /** Request what is missing from one block on, up to another one. */
  private ask(index: number, last: number, landing = false) {
    let to = index + 1
    while (to <= last && to < this.count && !this.complete(to) && !this.comes(to, PATIENCE)) to++
    const cancel = new AbortController()
    const flow: Flow = {
      landing,
      at: index * BLOCK + (this.blocks.get(index)?.filled ?? 0),
      end: Math.min(to * BLOCK, this.size),
      stop: () => {
        this.flows.delete(flow)
        cancel.abort()
      },
    }
    this.flows.add(flow)
    void this.run(flow, cancel.signal)
    return flow
  }

  /** Request the bytes of a flow, and what is left of it again after a failure that can pass. */
  private async run(flow: Flow, cancel: AbortSignal) {
    const silence = new Silence(this.policy?.timeoutMs)
    const signal = anySignal([cancel, silence.signal])
    let attempts = 0
    let cache: RequestCache | undefined
    try {
      for (let retries = 0; flow.at < flow.end; retries++) {
        const { at } = flow
        flow.granted = false
        let response: Response | undefined
        try {
          const request = ByteRead.flow(this.size, at, flow.end - at)
          try {
            const send = mediaRequest(
              this.address,
              this.policy,
              { signal, cache },
              request.header(),
            )
            const asked = performance.now()
            response = await send()
            this.responseWait = performance.now() - asked
            request
              .validate(
                response.status,
                response.headers.get('Content-Range'),
                response.headers.get('Content-Length'),
                this.etag,
                response.headers.get('ETag'),
              )
              .free()
          } finally {
            request.free()
          }
          if (!response.body) throw new Error('Missing media range body.')
          flow.granted = true
          // Until now an older answer could be the first to reach a reader, or the only one.
          this.trim()
          await this.receive(flow, response.body.getReader(), silence)
          if (this.complete(Math.floor(flow.at / BLOCK))) break
          // A connection can end early without an error.
          if (flow.at < flow.end) throw new TypeError('The media response ended early.')
        } catch (error) {
          signal.throwIfAborted()
          if (!response?.bodyUsed) void response?.body?.cancel().catch(() => {})
          if (flow.at > at) retries = 0
          const status = error instanceof TypeError ? undefined : response?.status
          // Report the HTTP status so the player can tell a denial from an outage.
          const failure =
            response && !response.ok && error instanceof Error
              ? new MediaError(error.message, response.status)
              : error
          attempts = retries + 1
          if (response?.headers.has('Retry-After')) throw failure
          // A cached range can be older than the opening response. Discard
          // it and ask once over the network, still requiring the original tag.
          if (
            !cache &&
            retries === 0 &&
            response?.status === 206 &&
            this.etag &&
            response.headers.get('ETag') !== this.etag
          ) {
            cache = 'reload'
            continue
          }
          if (status === undefined && !(error instanceof TypeError)) throw failure
          const delay = request_delay(status, retries)
          if (delay === undefined) throw failure
          await new Promise((resolve) => setTimeout(resolve, delay))
          signal.throwIfAborted()
        }
      }
      this.flows.delete(flow)
      // It ends early where another answer was faster, and readers can wait for the rest.
      this.resume()
      this.pump()
    } catch (error) {
      if (this.flows.delete(flow)) this.lose(flow, error, attempts)
    } finally {
      if (this.header === flow) this.header = undefined
      silence.rest()
    }
  }

  /** Take the bytes of an answer as they arrive. */
  private async receive(
    flow: Flow,
    reader: ReadableStreamDefaultReader<Uint8Array>,
    silence: Silence,
  ) {
    try {
      const began = performance.now()
      const first = flow.at
      let started = began
      while (flow.at < flow.end) {
        if (flow.opening && !this.useful(flow)) return
        // Another answer was faster.
        if (this.complete(Math.floor(flow.at / BLOCK))) return
        const { value, done } = await reader.read()
        if (done || !this.flows.has(flow)) return
        silence.heard()
        for (let piece = value; piece.length && flow.at < flow.end;) {
          const index = Math.floor(flow.at / BLOCK)
          const block = this.block(index)
          const place = flow.at - index * BLOCK
          const part = piece.subarray(0, Math.min(block.bytes.length - place, flow.end - flow.at))
          piece = piece.subarray(part.length)
          flow.at += part.length
          if (flow.at - index * BLOCK <= block.filled) continue
          block.bytes.set(part, place)
          block.filled = place + part.length
          this.wake(block)
          // A cold file reader may still be loading. Start the same range
          // it will need for the box after mdat, using only the prefix.
          if (
            flow.opening &&
            index === 0 &&
            place < 1024 &&
            block.filled >= 1024 &&
            !this.readers.size
          ) {
            const next = ByteRead.after_media(block.bytes.subarray(0, 1024), this.size)
            if (next !== undefined) {
              const start = Math.floor(next / BLOCK)
              if (start * BLOCK >= flow.end) this.header = this.ask(start, start + STEP - 1)
            }
          }
          if (block.filled < block.bytes.length) continue
          const now = performance.now()
          this.pace = this.pace ? 0.7 * this.pace + 0.3 * (now - started) : now - started
          started = now
          if (
            (flow.opening || flow.landing) &&
            flow.lead === undefined &&
            flow.end - flow.at <= PATIENCE * BLOCK
          ) {
            const wait = this.responseWait
            const overlap = request_overlap(
              flow.at - first,
              flow.end - first,
              now - began + wait,
              wait,
              false,
            )
            // Progress is observed only at whole blocks. Round the estimate up.
            flow.lead = overlap ? Math.ceil(overlap / BLOCK) * BLOCK : PATIENCE * BLOCK
          }
          this.forget()
          this.pump()
          // WebKit can deliver a whole film in one chunk. Give the readers
          // their turn before the rest of it can evict the opening blocks.
          if (flow.opening && flow.at < flow.end) {
            if (flow.at === START * BLOCK) await this.asked.promise
            if (!this.flows.has(flow) || !this.useful(flow)) return
          }
        }
      }
    } finally {
      void reader.cancel().catch(() => {})
    }
  }

  private wake({ filled, waits }: Block) {
    for (const wait of waits) {
      if (wait.until > filled) continue
      this.proven = true
      wait.resolve()
    }
  }

  /** Tell the readers that wait for a flow why it ended. The player then reconnects. A
   * range that nobody waits for is requested again once a reader needs it. */
  private lose(flow: Flow, error: unknown, attempts: number) {
    this.proven = false
    const failure = explain(error)
    let waiting = false
    for (let index = Math.floor(flow.at / BLOCK); index * BLOCK < flow.end; index++) {
      if (this.comes(index)) continue
      for (const wait of this.blocks.get(index)?.waits ?? []) {
        waiting = true
        wait.reject(failure)
      }
    }
    if (!failure.lost) this.failure = failure
    // The server answered once and the engine allows no second attempt.
    else if (failure.status !== undefined && attempts === 1 && !waiting)
      this.refused.set(Math.floor(flow.at / BLOCK), failure)
  }

  /** Take the start of the file from the answer to the first request. What that does not
   * bring is requested like any other range, also after its connection broke. */
  async follow(body: ReadableStream<Uint8Array<ArrayBuffer>>, length: number) {
    const reader = body.getReader()
    const silence = new Silence(this.policy?.timeoutMs)
    const flow: Flow = {
      at: 0,
      end: Math.min(length, this.size),
      opening: true,
      granted: true,
      stop: () => {
        this.flows.delete(flow)
        this.asked.resolve()
        void reader.cancel().catch(() => {})
      },
    }
    this.flows.add(flow)
    silence.signal.addEventListener('abort', flow.stop, { once: true })
    try {
      await this.receive(flow, reader, silence)
    } catch {
      // What is missing now tells whether the server is gone.
    } finally {
      silence.rest()
      flow.stop()
      this.resume()
      this.pump()
    }
  }

  /** Request what readers wait for and no answer brings any more. */
  private resume() {
    for (const [index, { waits }] of this.blocks)
      if (waits.size && !this.comes(index)) this.ask(index, index + Math.min(this.ahead, FLOW))
  }

  // Whether an answer still brings what a reader waits for or comes to soon. Once the server
  // sends one that starts closer, this one would only slow that down.
  private useful(flow: Flow) {
    const { at, end, opening } = flow
    const next = Math.floor(at / BLOCK)
    if (this.opening && ((opening && next < START) || flow === this.header)) return true
    for (let index = next; index * BLOCK < end && index <= next + this.ahead; index++)
      if (this.blocks.get(index)?.waits.size) {
        const closest = this.bringer(index)
        if (closest === flow || !closest?.granted) return true
      }
    for (const cursor of this.readers) {
      if (cursor.at >= 0 && next >= cursor.at && next <= cursor.at + this.soon(cursor)) return true
      // The old wait can end just before the new reader takes over the same answer.
      if (next < cursor.at && cursor.at - next <= PATIENCE && this.bringer(cursor.at) === flow)
        return true
    }
    return false
  }

  /** How many blocks from a reader on it will need soon. */
  private soon(cursor: Cursor) {
    return Math.max(this.window(cursor), Math.min(this.ahead, FLOW))
  }

  /** Let go of the oldest blocks, but of none that an answer has begun to fill. */
  private forget() {
    const open = new Set([...this.flows].map(({ at }) => Math.floor(at / BLOCK)))
    for (const [index, { waits }] of this.blocks) {
      if (this.blocks.size <= this.ahead + BEHIND) break
      if (!waits.size && !open.has(index)) this.blocks.delete(index)
    }
  }

  // Keep the connection busy with the ranges nearest to each reader. A slow
  // link gets fewer parallel requests, so that none approaches its deadline.
  private pump() {
    if (this.failure || !this.proven) return
    const limit = this.pace > SLOW ? 1 : 2
    for (const cursor of this.readers) {
      if (this.flows.size >= limit) return
      const reach = this.reach(cursor)
      if (reach < STEP || cursor.at < 0 || this.blocks.get(cursor.at)?.waits.size) continue
      const last = Math.min(cursor.at + reach, this.count - 1)
      let next = cursor.at + 1
      while (next <= last && (this.complete(next) || this.comes(next))) next++
      // Wait until a request is worth it. Small ones would each cost a round trip.
      if (next > last || next - cursor.at > Math.ceil(reach / 2)) continue
      // Leave the first answer after opening or jumping alone until it nears its end.
      const prior = this.bringer(next - 1)
      if (
        (prior?.opening || prior?.landing) &&
        prior.end - prior.at > (prior.lead ?? PATIENCE * BLOCK)
      )
        continue
      this.ask(next, last)
    }
  }

  // Cancel requests that no reader waits for and none will reach soon.
  private trim() {
    for (const flow of this.flows) if (!this.useful(flow)) flow.stop()
  }
}

/** A dropped connection, an HTTP error and a timeout can pass. A response that fails
 * validation is a different file. */
function explain(error: unknown) {
  const status = error instanceof MediaError ? error.status : undefined
  const lost =
    error instanceof TypeError ||
    status !== undefined ||
    (error instanceof DOMException && error.name === 'TimeoutError')
  const message = error instanceof Error ? error.message : 'The media request failed.'
  return new SourceReadError(message, status, lost)
}
