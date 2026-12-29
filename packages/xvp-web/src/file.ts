import {
  MediaFile,
  type FileInfo,
  type FilePart,
  type FileTrackInfo,
  type MediaCursor,
  type OutputQueue,
} from '../generated/files.js'
import * as reader from './codecs'
import {
  SourceReadError,
  cleanTag,
  listTrack,
  type Details,
  type Probe,
  type TextPacket,
  type Track,
} from './codecs'
import type { RemoteReader } from './remote'
import type { RandomAccessSource } from './sdk'
import { abortable, anySignal } from './signals'
import type { Source } from './source'

// The engine rejects a larger read.
const BLOCK = 256 * 1024
// Blocks of a local file to keep. Sound and pictures lie side by side, so the
// readers of a file mostly ask for the same ones.
const RETAINED = 8
// Samples to look up in one call into the engine.
const BATCH = 32
const SOURCE_TIMEOUT = 15_000
// The longest header of a subtitle script.
const MAX_SCRIPT = 256 * 1024
const lists = { video: 'videoTracks', audio: 'audioTracks', text: 'subtitles' } as const

type Bytes = { reader(ahead?: boolean): RemoteReader }

type Block = {
  bytes: Promise<Uint8Array>
  abort: AbortController
  /** Readers that wait for it. */
  waiting: number
  settled: boolean
}

/** The bytes of a Blob or of a host's reader, shared by all tracks of a file. */
class LocalBytes implements Bytes {
  private readonly blocks = new Map<number, Block>()

  constructor(private readonly source: Blob | RandomAccessSource) {}

  reader(): RemoteReader {
    return {
      size: this.source.size,
      read: (offset, count, signal) => this.read(offset, count, signal),
      close: () => {},
    }
  }

  private async read(offset: number, count: number, signal: AbortSignal) {
    const result = new Uint8Array(count)
    for (let written = 0; written < count;) {
      const at = offset + written
      const block = await this.block(Math.floor(at / BLOCK), signal)
      const start = at % BLOCK
      const part = block.subarray(start, start + count - written)
      result.set(part, written)
      written += part.byteLength
    }
    return result
  }

  private async block(index: number, signal: AbortSignal) {
    signal.throwIfAborted()
    const block = this.blocks.get(index) ?? this.load(index)
    // Move to the recent end.
    this.blocks.delete(index)
    this.blocks.set(index, block)
    for (const oldest of this.blocks.keys()) {
      if (this.blocks.size <= RETAINED) break
      this.blocks.delete(oldest)
    }
    block.waiting++
    // Stop a read that nobody waits for any more. A closing player promises
    // to do that at once.
    const leave = () => {
      if (--block.waiting || block.settled) return
      this.forget(index, block)
      block.abort.abort(signal.reason)
    }
    signal.addEventListener('abort', leave, { once: true })
    try {
      return await abortable(block.bytes, signal)
    } finally {
      signal.removeEventListener('abort', leave)
      if (!signal.aborted) block.waiting--
    }
  }

  private load(index: number) {
    const abort = new AbortController()
    const bytes = this.fetch(index * BLOCK, abort.signal)
    const block: Block = { bytes, abort, waiting: 0, settled: false }
    bytes.then(
      () => (block.settled = true),
      () => {
        // Whoever waits for a failed read reports it. The next one starts over.
        block.settled = true
        this.forget(index, block)
      },
    )
    return block
  }

  private forget(index: number, block: Block) {
    if (this.blocks.get(index) === block) this.blocks.delete(index)
  }

  /** Read past the blocks, which suits a search that never comes back. */
  async fetch(start: number, signal: AbortSignal, most = BLOCK) {
    const { source } = this
    const count = Math.min(most, source.size - start)
    try {
      const bytes =
        source instanceof Blob
          ? new Uint8Array(await source.slice(start, start + count).arrayBuffer())
          : await ask(source, start, count, signal)
      if (bytes instanceof Uint8Array && bytes.byteLength === count) return bytes
    } catch {
      // Reported below, without details that only the host understands.
    }
    throw new SourceReadError('The media reader failed to supply the requested bytes.')
  }
}

// A deadline tells the host to stop and ends the wait even if it does not. The host
// may use the memory of its answer again for the next one, so copy it at once.
async function ask(source: RandomAccessSource, start: number, count: number, cancel: AbortSignal) {
  const signal = anySignal([cancel, AbortSignal.timeout(SOURCE_TIMEOUT)])
  const answer = source.read(start, count, signal)
  const copy = (bytes: unknown) => (bytes instanceof Uint8Array ? new Uint8Array(bytes) : undefined)
  return copy(answer) ?? abortable((answer as Promise<unknown>).then(copy), signal)
}

type Known = {
  /** Whether this was the only reader, which then lists what it cannot read. */
  alone: boolean
  file: MediaFile
  info: FileInfo
  bytes: Bytes
  cover?: Uint8Array<ArrayBuffer>
}
// A file for the packet reader, if there is one.
type Other = Pick<Known, 'alone'> & { file?: undefined }

// What each open source turned out to be. The engine frees its reader once the
// source that it describes is gone.
const files = new WeakMap<object, Known | Other>()

const load = (input: RemoteReader, [offset, size]: FilePart, signal: AbortSignal) =>
  input.read(offset, size, signal) as Promise<Uint8Array<ArrayBuffer>>

async function open(source: Source, signal: AbortSignal, alone: boolean): Promise<Known | Other> {
  if ('address' in source && !('cache' in source)) return { alone }
  const bytes = 'cache' in source ? source.cache : new LocalBytes(source)
  const file = new MediaFile(source.size)
  const nearby = source instanceof Blob
  if (nearby) file.nearby()
  if (alone) file.alone()
  const input = bytes.reader()
  let info: FileInfo | undefined
  let cover: Uint8Array<ArrayBuffer> | undefined
  let read = false
  try {
    while (file.count) {
      const { offset, count } = file
      const direct = nearby && bytes instanceof LocalBytes
      const part = direct ? bytes.fetch(offset, signal, count) : input.read(offset, count, signal)
      file.provide(await part)
    }
    info = file.describe()
    if (info?.end && 'cache' in source) source.cache.ends(info.end)
    if (info?.cover) cover = await load(input, info.cover, signal)
    read = true
  } finally {
    // The readers that play the file begin where this one ends.
    input.close(read)
    if (!info) file.free()
  }
  return info ? { alone, file, info, bytes, cover } : { alone }
}

/**
 * Describe an ordinary MP4, QuickTime, Matroska, WebM or AVI file without loading a
 * demuxer. Undefined for every other file, which the packet reader opens instead.
 */
export async function describeFile(
  file: Source,
  signal: AbortSignal,
  chosen: Partial<Record<Track, number>> = {},
): Promise<Probe | undefined> {
  let known = files.get(file)
  const alone = !reader.usesFFmpeg()
  if (known?.alone !== alone) files.set(file, (known = await open(file, signal, alone)))
  if (!known?.file) return
  const { format, duration, origin, chapters, tags, tracks } = known.info
  const probe: Probe = {
    format,
    exact: true,
    duration,
    origin,
    fps: 0,
    cover: known.cover,
    chapters: chapters.map(({ start, end, title }, index) => ({
      start: Math.max(0, start - origin),
      end: end - origin,
      title: title || 'Chapter ' + (index + 1),
    })),
    videoTracks: [],
    audioTracks: [],
    subtitles: [],
  }
  for (const [index, track] of tracks.entries()) {
    const { kind } = track
    if (kind === 'other') continue
    listTrack(probe[lists[kind]], { index, ...track })
    if (kind === 'text' || index !== (chosen[kind] ?? usual(known, kind))) continue
    if (probe[lists[kind]].length > 1) probe.preferred = { ...probe.preferred, [kind]: index }
    // This reader brings no decoders of its own.
    probe[kind] = { ...track, supported: false } satisfies Details
    if (kind === 'video') probe.fps = track.fps
  }
  for (const [name, value] of tags) {
    const text = cleanTag(value)
    if (text) probe.tags = { ...probe.tags, [name]: text }
  }
  return probe
}

/** The track that plays unless the viewer chooses: the first one that the author did not
 * turn off, or else the first one. */
function usual({ info: { tracks } }: Known, kind: Track) {
  const on = tracks.findIndex((track) => track.kind === kind && track.enabled)
  return on < 0 ? tracks.findIndex((track) => track.kind === kind) : on
}

type Sample = {
  data: Uint8Array<ArrayBuffer>
  /** Microseconds on the clock of the file. */
  timestamp: number
  duration: number
  key: boolean
}

function join(parts: Uint8Array<ArrayBuffer>[]) {
  const whole = new Uint8Array(parts.reduce((sum, part) => sum + part.length, 0))
  let at = 0
  for (const part of parts) {
    whole.set(part, at)
    at += part.length
  }
  return whole
}

// The bytes of a sample as its decoder wants them.
async function unpack(
  data: Uint8Array<ArrayBuffer>,
  { prefix, zlib }: FileTrackInfo,
): Promise<Uint8Array<ArrayBuffer>> {
  if (prefix) return join([prefix, data])
  if (zlib) {
    const plain = new Blob([data]).stream().pipeThrough(new DecompressionStream('deflate'))
    return new Uint8Array(await new Response(plain).arrayBuffer())
  }
  return data
}

// Samples in decoding order, from the one that decoding needs for `start`. In
// between it reports how far a file without a list of samples has been read.
async function* samples(
  { file, info, bytes }: Known,
  index: number,
  start: number,
  signal: AbortSignal,
  ahead = true,
  queue?: OutputQueue,
): AsyncGenerator<Sample | { reached: number }, void, undefined> {
  const cursor: MediaCursor | undefined = file.seek(index, start)
  if (!cursor) return
  queue?.index_picture(cursor)
  const track = info.tracks[index]!
  const input = bytes.reader(ahead)
  // The start of a sample that the file cut into pieces.
  let pieces: Uint8Array<ArrayBuffer>[] = []
  try {
    for (;;) {
      const rows = cursor.next(BATCH)
      for (let i = 0; i < rows.length; i += 5) {
        const [offset, size, timestamp, duration, flags] = rows.subarray(i) as unknown as number[]
        let data = await load(input, [offset!, size!], signal)
        if (flags! & 2 || pieces.length) {
          pieces.push(data)
          if (flags! & 2) continue
          data = join(pieces)
          pieces = []
        }
        data = await unpack(data, track)
        if (flags! & 4 && !file.decodable(index, data)) continue
        yield { data, timestamp: timestamp!, duration: duration!, key: !!(flags! & 1) }
      }
      if (cursor.count) {
        cursor.provide(await input.read(cursor.offset, cursor.count, signal))
        const { reached } = cursor
        if (reached !== undefined) yield { reached }
      } else if (!rows.length) return
    }
  } finally {
    input.close()
    cursor.free()
  }
}

// A stream that ends with its signal and takes the source down with it.
function streamed<T>(
  signal: AbortSignal,
  source: AsyncGenerator<T, void, undefined>,
  strategy: QueuingStrategy<T> = { highWaterMark: 0 },
) {
  let abort: () => void
  const stop = () => {
    signal.removeEventListener('abort', abort)
    void source.return()
  }
  return new ReadableStream<T>(
    {
      start(controller) {
        abort = () => {
          controller.error(signal.reason)
          stop()
        }
        signal.addEventListener('abort', abort, { once: true })
      },
      async pull(controller) {
        const { done, value } = await source.next()
        if (signal.aborted) return
        if (!done) return controller.enqueue(value)
        controller.close()
        stop()
      },
      cancel: stop,
    },
    strategy,
  )
}

type Chunk<T extends Track> = T extends 'video' ? EncodedVideoChunk : EncodedAudioChunk

/** Encoded samples of one track, starting where decoding for `start` begins. */
export function packets<T extends Track>(
  file: Source,
  track: T,
  start: number,
  signal: AbortSignal,
  fullReader: boolean,
  index?: number,
  queue?: OutputQueue,
  watch?: (packet: reader.Packet) => void,
): ReadableStream<Chunk<T>> {
  signal.throwIfAborted()
  const known = fullReader ? undefined : files.get(file)
  if (!known?.file) return reader.packets(file, track, start, signal, fullReader, index, watch)
  const make = track === 'video' ? EncodedVideoChunk : EncodedAudioChunk
  async function* chunks(source: Known) {
    for await (const sample of samples(
      source,
      index ?? usual(source, track),
      start,
      signal,
      true,
      queue,
    )) {
      if ('reached' in sample) continue
      watch?.(sample)
      const { data, timestamp, key } = sample
      const type = key ? 'key' : 'delta'
      yield new make({ type, timestamp, data, transfer: [data.buffer] }) as Chunk<T>
    }
  }
  return streamed(signal, chunks(known), readAhead(track))
}

// Read on while the decoder is busy, by eight pictures or a little over one
// MiB. Sound is small and follows on demand.
const readAhead = (track: Track) =>
  track === 'video'
    ? {
        highWaterMark: 1024 * 1024,
        size: (packet?: { byteLength: number } | Sample) =>
          Math.max(128 * 1024, (packet && 'data' in packet ? packet.data : packet!).byteLength),
      }
    : undefined

/** Encoded samples as they are stored, starting where decoding for `start` begins. */
export function storedPackets(
  file: Source,
  track: Track,
  start: number,
  signal: AbortSignal,
  fullReader: boolean,
  index?: number,
): ReadableStream<reader.Packet> {
  signal.throwIfAborted()
  const known = fullReader ? undefined : files.get(file)
  if (!known?.file) return reader.storedPackets(file, track, start, signal, fullReader, index)
  async function* stored(source: Known) {
    for await (const sample of samples(source, index ?? usual(source, track), start, signal))
      if ('data' in sample) yield sample
  }
  return streamed(signal, stored(known), readAhead(track))
}

/** Cues of an embedded subtitle track. Those without a duration only tell how
 * far the track has been read. */
export function textPackets(
  file: Source,
  signal: AbortSignal,
  index: number,
  start: number,
  fullReader: boolean,
  embeddedFonts: boolean,
  raw: boolean,
): ReadableStreamDefaultReader<TextPacket> {
  const known = fullReader ? undefined : files.get(file)
  if (!known?.file)
    return reader.textPackets(file, signal, index, start, fullReader, embeddedFonts, raw)
  const { origin, tracks, fonts } = known.info
  async function* cues(source: Known): AsyncGenerator<TextPacket, void, undefined> {
    const { codec, extra, lines } = tracks[index]!
    if (codec === 'ass' && extra && extra.length <= MAX_SCRIPT) {
      // The styles of a script come first, and with them the fonts they name.
      const input = source.bytes.reader()
      const wanted = embeddedFonts ? fonts : []
      try {
        const loaded = await Promise.all(wanted.map((font) => load(input, font, signal)))
        yield { start: 0, duration: 0, data: extra, fonts: loaded }
      } finally {
        input.close()
      }
    }
    for await (const sample of samples(source, index, start + origin, signal, false)) {
      const until = 'reached' in sample ? sample.reached : sample.timestamp
      const at = until / 1e6 - origin
      if ('data' in sample)
        yield {
          start: at,
          duration: sample.duration / 1e6,
          data: sample.data,
          lines,
          cdat: codec === 'eia_608',
        }
      yield { start: at, duration: 0, data: new Uint8Array() }
    }
  }
  return streamed(signal, cues(known)).getReader()
}
