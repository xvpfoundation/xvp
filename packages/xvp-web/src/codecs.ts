import { XvpError } from './errors'
import type { Chapter, DecodedPixels, FileTags, RandomAccessSource } from './sdk'
import { serveAuthorization, type RequestPolicy } from './requests'
import { stopWorker, superseded } from './shutdown'
import type { Source, WorkerSource } from './source'
import type { RemoteReader } from './remote'
import { Worker } from './worker'
import { ByteRead, TsFragment } from '../generated/xvp.js'

export type Track = 'video' | 'audio'
export type Details = {
  extra?: Uint8Array<ArrayBuffer>
  rotation: number
  sarNum: number
  sarDen: number
  tickUs: number
  srgb420: boolean
  /** Primaries, transfer and matrix in the numbers of H.273, and 1 for a full range. */
  color?: Uint16Array
  /** Dolby Vision colors that only the bundled decoder converts. */
  dolby: boolean
  codec: string
  supported: boolean
  width: number
  height: number
  profile: number
  level: number
  rate: number
  channels: number
}
export type FileTrack = {
  instreamId?: string
  index: number
  label: string
  language: string
  codec: string
  forced: boolean
  description: boolean
}

/** Add a track that a menu can offer, named after what it says about itself. */
export function listTrack(list: FileTrack[], track: Omit<FileTrack, 'label'> & { title: string }) {
  const { index, codec, language, title, forced, description } = track
  const name = title || language || 'Track ' + (list.length + 1)
  // A track that nobody can read has no codec to name.
  const label = name + (codec && ' · ' + codec.toUpperCase())
  list.push({ index, label, codec, language, forced, description })
}

/** Tag text can come from anywhere. It must not control what surrounds it. */
export const cleanTag = (value: string) => value.replace(/[\p{Cc}\p{Bidi_Control}]/gu, ' ').trim()

export type TextPacket = {
  /** Lines before the text, including the settings of WebVTT in WebM. */
  lines?: number
  fonts?: Uint8Array<ArrayBuffer>[]
  /** Raw QuickTime cdat atoms. The general demuxer unpacks A/53 triplets. */
  cdat?: boolean
  bitmap?: true
  start: number
  duration: number
  data: Uint8Array<ArrayBuffer>
}
export type Probe = Partial<Record<Track, Details>> & {
  chapters: Chapter[]
  tags?: FileTags
  cover?: Uint8Array<ArrayBuffer>
  videoTracks: FileTrack[]
  audioTracks: FileTrack[]
  subtitles: FileTrack[]
  /** The tracks that play without a choice, if the author named others than the first. */
  preferred?: Partial<Record<Track, number>>
  format: string
  /** Whether the times come from the media itself and not from an estimate. */
  exact?: true
  duration: number
  origin: number
  fps: number
}
export type Planar = {
  samples: Float32Array<ArrayBuffer>
  channels: number
  rate: number
  timestamp: number
  /** Where the channels play, as one bit each. Zero if nobody knows. */
  places?: number
}
// The standalone package bundles URLs relative to its entry module. The
// reference site serves the same worker assets under its public root.
export type CodecAssets = {
  engine: string
  reader: string
  readerWasm: string
  decoder: string
  decoderWasm: string
  extra: string
  extraWasm: string
  av2: string
  av2Wasm: string
  /** The decoders of XVP itself. */
  own: string
}
let assets: CodecAssets | undefined
export const ownDecoders = () => assets?.own
export function setCodecAssets(urls: CodecAssets) {
  assets = urls
}

// The light edition of XVP is this package without FFmpeg.
let ffmpeg = true
export const usesFFmpeg = () => ffmpeg

/** Allow or forbid FFmpeg for everything that starts from now on. */
export function setFFmpeg(enabled: boolean) {
  if (typeof enabled !== 'boolean')
    throw new TypeError('Turn FFmpeg on with true or off with false.')
  ffmpeg = enabled
  // Workers that wait for the next file or seek hold its modules already.
  if (!enabled) releaseCodecs()
}

/** Only FFmpeg could do this, and the application has turned it off. */
export class NeedsFFmpeg extends XvpError {
  constructor(what = 'file', cause?: unknown) {
    super('unsupported', `This ${what} needs FFmpeg, which is turned off.`, { cause })
  }
}

let soundfont: Blob | undefined
const MAX_SOUNDFONT = 96 * 1024 * 1024

/** Choose the instruments for MIDI files. Files already open keep theirs. */
export async function setSoundFont(font?: Blob | URL | string) {
  if (font === undefined) {
    soundfont = undefined
    return
  }
  let blob = font
  if (!(blob instanceof Blob)) {
    const response = await fetch(blob)
    const { ok, status } = response
    if (!ok) throw new XvpError('http', `Cannot load the SoundFont (HTTP ${status}).`, { status })
    blob = await response.blob()
  }
  if (blob.size > MAX_SOUNDFONT) throw new RangeError('Choose a SoundFont of at most 96 MB.')
  const start = await blob.slice(0, 12).arrayBuffer()
  if (!/^RIFF[^]{4}sfbk$/.test(new TextDecoder('latin1').decode(start)))
    throw new TypeError('Choose a SoundFont 2 (.sf2) file.')
  // The decoder would fall back to its own instruments without a word.
  if (new DataView(start).getUint32(4, true) + 8 > blob.size)
    throw new Error('This SoundFont is incomplete.')
  soundfont = blob
}

// Every track, seek and probe runs in its own worker. Compile each module
// once for the page and hand the compiled code to those workers, so a seek
// instantiates in milliseconds instead of fetching and compiling megabytes.
// The extra module holds the readers and decoders of rare formats. Only a file
// or track that the other two cannot open or decode loads it.
// AV2 has a module of its own, which only AV2 video loads.
export type Kind = 'reader' | 'decoder' | 'extra' | 'av2'
const compiled: Partial<Record<Kind, Promise<WebAssembly.Module | undefined>>> = {}
let cloneable: boolean | undefined

// Some engines cannot post a compiled module. Each worker then loads its own.
function shareable(module: WebAssembly.Module) {
  if (cloneable === undefined) {
    const { port1, port2 } = new MessageChannel()
    try {
      port1.postMessage(module)
      cloneable = true
    } catch {
      cloneable = false
    }
    port1.close()
    port2.close()
  }
  return cloneable
}

export function modulePaths(kind: Kind, hosted?: CodecAssets) {
  if (hosted)
    return {
      reader: { script: hosted.reader, binary: hosted.readerWasm },
      decoder: { script: hosted.decoder, binary: hosted.decoderWasm },
      extra: { script: hosted.extra, binary: hosted.extraWasm },
      av2: { script: hosted.av2, binary: hosted.av2Wasm },
    }[kind]
  const path = location.origin + '/codecs/' + (kind === 'decoder' ? 'ffmpeg' : kind)
  return { script: path + '.mjs', binary: path + '.wasm' }
}

const binary = (kind: Kind) => modulePaths(kind, assets).binary

// What only one of the modules loaded on demand can handle, for each open
// source: the whole container, or single tracks named by kind and index.
const special = new WeakMap<object, Map<string, Kind>>()
export function useModule(kind: Kind, file: Source, track?: Track, index?: number) {
  const needs = special.get(file) ?? new Map<string, Kind>()
  special.set(file, needs.set(track ? track + ':' + (index ?? '') : 'container', kind))
}

function kindOf({ file, track, index, software: decode, fullReader, kind }: Job<Source>): Kind {
  if (kind) return kind
  const needs = typeof file === 'object' ? special.get(file) : undefined
  return (
    needs?.get('container') ??
    (decode ? needs?.get(track + ':' + (index ?? '')) : undefined) ??
    (decode || fullReader ? 'decoder' : 'reader')
  )
}

// Raw formats without a signature are recognized by extension alone. Pass on
// just that, on a fixed stem, so no file name or address reaches the reader.
export function extensionOf(file: Source | string) {
  const address = typeof file === 'string' ? file : 'address' in file ? file.address : undefined
  const name =
    address !== undefined
      ? new URL(address, location.href).pathname
      : file instanceof File
        ? file.name
        : ''
  return /\.([a-z0-9]{1,8})$/i.exec(name)?.[1]?.toLowerCase()
}

async function compile(url: string) {
  try {
    const module = await WebAssembly.compileStreaming(fetch(url, { credentials: 'same-origin' }))
    return shareable(module) ? module : undefined
  } catch {
    // A server without the WebAssembly media type cannot stream. The worker
    // falls back to its own loader, which also reports a missing module.
    return undefined
  }
}

// Every download of a module for the page and every worker that prepares for one
// passes here or through stream(). Nothing else may start FFmpeg.
function moduleFor(kind: Kind) {
  if (!ffmpeg) throw new NeedsFFmpeg()
  return (compiled[kind] ??= compile(binary(kind)))
}

function engineModule() {
  try {
    const module = TsFragment.engine()
    return shareable(module) ? module : undefined
  } catch {
    return undefined
  }
}

type Spare = { worker: Worker; ready: Promise<void> }
const spares: Record<Kind, Spare[]> = { reader: [], decoder: [], extra: [], av2: [] }
// Software decoders are only kept after their first use.
// A file takes two packet readers: the probe, which stays on as the video
// reader, and the audio reader. Both keep their worker across seeks.
const reserve: Record<Kind, number> = { reader: 2, decoder: 0, extra: 0, av2: 0 }
let refill: number | undefined
let retire: number | undefined
// The runtime opts in. Until then every job starts its own worker, which
// loads and compiles its own module.
let pooled = false

function launch(kind: Kind): Spare {
  // Before the worker imports its loader.
  const compiling = moduleFor(kind)
  const worker = new Worker(new URL('./codec-worker.ts', import.meta.url), { type: 'module' })
  // The worker imports its loader while the page compiles the module. A
  // worker terminated meanwhile ignores the second message.
  worker.postMessage({ warm: kind, assets } satisfies Warm)
  const ready = compiling.then((module) => {
    worker.postMessage({ warm: kind, assets, module, engine: engineModule() } satisfies Warm)
  })
  return { worker, ready }
}

function replenish() {
  refill = undefined
  let kind: Kind
  for (kind in spares) while (spares[kind].length < reserve[kind]) spares[kind].push(launch(kind))
}

/** Stop idle workers at once, for example after playback failed. */
export function releaseCodecs() {
  for (const reader of keeping) reader.discard()
  clearTimeout(retire)
  releaseSpares()
}

function releaseSpares() {
  retire = undefined
  clearTimeout(refill)
  refill = undefined
  let kind: Kind
  for (kind in spares) for (const { worker } of spares[kind].splice(0)) worker.terminate()
  reserve.decoder = reserve.extra = reserve.av2 = 0
}

// Players that exist now. Idle workers only wait for a player that may still
// open something, so they go soon after the last one does. The short delay
// lets a page replace its player without starting over.
let players = 0

/** Keep workers between seeks while a player exists. Call the result when it
 * ends. */
export function holdCodecs() {
  players++
  pooled = typeof Worker !== 'undefined'
  return () => {
    if (--players) return
    clearTimeout(refill)
    refill = undefined
    clearTimeout(retire)
    retire = window.setTimeout(releaseSpares, 1000)
  }
}

// Files that the engine usually reads by itself.
const own = new Set(['mp4', 'm4v', 'm4a', 'm4b', 'mov', '3gp', 'mkv', 'mka', 'webm', 'avi', 'divx'])

/** Download the packet reader beside the header of a file whose name says that
 * it will be needed. Streams, MP4, Matroska and AVI files play without it. */
export function prepareCodecs(file: Source | string) {
  const extension = extensionOf(file)
  if (!ffmpeg || !pooled || !extension || own.has(extension)) return
  void moduleFor('reader')
  schedule()
}

function schedule(restock = true, idle = 90000) {
  if (restock) refill ??= window.setTimeout(replenish, 0)
  // Idle workers hold their module instances. Let them go once playback has
  // stopped opening readers. The compiled modules stay for the next seek.
  clearTimeout(retire)
  retire = window.setTimeout(releaseSpares, idle)
}

// Packet readers stay with their file, so their spares are stocked once,
// when the runtime prepares. A decoding reader is replaced at every seek and
// keeps one ready, as does a container whose reader cannot move in place.
function take(kind: Kind, restock = kind !== 'reader'): Spare {
  if (kind !== 'reader') reserve[kind] = Math.min(2, reserve[kind] + 1)
  const spare = spares[kind].shift() ?? launch(kind)
  // Without a player, only a batch of decodeFile() calls uses them again.
  schedule(restock, players ? 90000 : 3000)
  return spare
}

export type Warm = {
  warm: Kind
  assets?: CodecAssets
  module?: WebAssembly.Module
  engine?: WebAssembly.Module
}
export type Job<T = WorkerSource> = {
  assets?: CodecAssets
  engineModule?: WebAssembly.Module
  authorization?: MessagePort
  remuxModule?: WebAssembly.Module
  policy?: RequestPolicy
  file: T | string
  track: Track | 'probe' | 'live' | 'fragment' | 'fragment-audio' | 'text'
  index?: number
  videoIndex?: number
  embeddedFonts?: boolean
  metadata?: boolean
  toneMapping?: boolean
  rawPixels?: boolean
  software: boolean
  fullReader?: boolean
  /** Hand packets over as they are, for a decoder that is not the browser's. */
  raw?: boolean
  // The module to use, when the source does not decide it.
  kind?: Kind
  name?: string
  soundfont?: Blob
  /** Whether a segment that XVP cannot convert may go to FFmpeg. */
  ffmpeg?: boolean
  start: number
  // Where an audio fragment belongs, relative to its own timestamps.
  offset?: number
}
type Fragment = { bytes: Uint8Array<ArrayBuffer>; origin: number }
type Chunk = Packet | EncodedAudioChunk | EncodedVideoChunk
type NativePicture = { timestamp: number; picture: DecodedPixels }
type Output = NativePicture | TextPacket | Fragment | Probe | Planar | VideoFrame | Chunk
export type Reply =
  | { configure: Details }
  | { progress: true }
  | { value: Output; previous?: number; extra?: (VideoFrame | Chunk)[]; more?: true }
  | { sought: number; reopen?: true }
  | {
      error: string
      status?: number
      readFailure?: boolean
      lost?: boolean
      needsFFmpeg?: boolean
    }
  | { done: true }

// Software seeks can omit the picture preceding the first transferred frame.
// Keep its absolute timestamp without extending the lifetime of either frame.
export const previousTimestamps = new WeakMap<VideoFrame, number>()

export class MediaError extends Error {
  constructor(
    message: string,
    readonly status?: number,
    /** Seconds until the server wants to hear from us again. */
    readonly retryAfter?: number,
  ) {
    super(message)
  }
}

/**
 * The source failed to supply bytes. `lost` marks a transport failure, an
 * HTTP error or a timeout, which a new connection may cure. Without it the
 * source answered with something other than the negotiated file.
 */
export class SourceReadError extends MediaError {
  constructor(
    message: string,
    status?: number,
    readonly lost = false,
  ) {
    super(message, status)
  }
}

// A process failure gives no evidence that the selected codec is unsupported.
export class WorkerFailure extends Error {}

// Each worker has its own sequential cursor. Transfer only the requested
// window, so a subarray cannot expose or detach the host's backing store.
// A shared remote window applies the request deadline of its own policy and
// reports why a range failed, so the player can reconnect.
function serveBytes(
  source: RandomAccessSource,
  failed: (error?: unknown) => void,
  remote?: RemoteReader,
) {
  // A reader kept across a seek reports to the stream that holds it now.
  let fail = failed
  const { port1, port2 } = new MessageChannel()
  const lifetime = new AbortController()
  const { signal } = lifetime
  let deadline: number | undefined
  let first: Promise<Uint8Array<ArrayBuffer> | undefined> | undefined
  async function read(offset: number, requested?: number) {
    if (signal.aborted) return
    try {
      const count = requested ?? ByteRead.first_window(source.size)
      new ByteRead(source.size, offset, count).free()
      if (remote) return (await remote.read(offset, count, signal)) as Uint8Array<ArrayBuffer>
      deadline = window.setTimeout(() => fail(), 15000)
      const view = await source.read(offset, count, signal)
      if (signal.aborted) return
      if (!(view instanceof Uint8Array) || view.byteLength !== count) throw Error('Short read')
      return new Uint8Array(view)
    } catch (error) {
      if (!signal.aborted) fail(remote ? error : undefined)
      return undefined
    } finally {
      clearTimeout(deadline)
    }
  }
  port1.onmessage = async ({ data }: MessageEvent<{ offset: number; count: number }>) => {
    if (signal.aborted) return
    const { offset, count } = data
    const initial = first
    first = undefined
    let copy = await initial
    if (signal.aborted) return
    if (!copy || offset !== 0 || count !== copy.byteLength) copy = await read(offset, count)
    if (!copy || signal.aborted) return
    try {
      port1.postMessage(copy, [copy.buffer])
    } catch {
      fail()
    }
  }
  return {
    file: { size: source.size, port: port2 },
    rebind(next: (error?: unknown) => void) {
      fail = next
    },
    // The file decoder begins with read_bytes at offset zero. Overlap
    // this single window with worker startup, only after an actual pull.
    start() {
      if (!signal.aborted) first = Promise.resolve().then(() => read(0))
    },
    close() {
      first = undefined
      clearTimeout(deadline)
      port1.close()
      lifetime.abort()
      remote?.close()
    },
  }
}

// A reader owns the worker. Ordinary pulls are serial. A synchronized
// video join can overlap two requests within the same surface budget.
// A seek aborts the streams of the old position and opens new ones in the
// same task. Keep each packet reader for that moment: it moves its open
// input instead of a new worker parsing the file again.
// A packet reader sends bytes. The chunks are built here, where they are
// decoded, so no second handle keeps them alive in the worker.
export type Packet = {
  data: Uint8Array<ArrayBuffer>
  timestamp: number
  /** Microseconds, if the reader knows them. */
  duration?: number
  key: boolean
}
export type Packets = { packets: Packet[] }
function chunks({ track, raw }: Job<Source>, batch: Packet[]): Reply {
  const make = ({ data, timestamp, key }: Packet) => {
    const Chunk = track === 'audio' ? EncodedAudioChunk : EncodedVideoChunk
    return new Chunk({ type: key ? 'key' : 'delta', timestamp, data, transfer: [data.buffer] })
  }
  const all: Chunk[] = raw ? batch : batch.map(make)
  const [value, ...extra] = all
  return extra.length ? { value: value!, extra } : { value: value! }
}

type Kept = {
  worker: Worker
  input?: ReturnType<typeof serveBytes>
  shared?: RemoteReader
  // Seek commands sent so far. A reply to an earlier one is stale.
  seeks: number
  discard: () => void
}
const kept = new WeakMap<object, Map<string, Kept>>()
const keeping = new Set<Kept>()
const readerKey = (job: Job<Source>) =>
  job.track + ':' + (job.index ?? -1) + ':' + (job.fullReader ? 1 : 0)
function keep(home: object, key: string, reader: Omit<Kept, 'discard'>) {
  let readers = kept.get(home)
  if (!readers) kept.set(home, (readers = new Map()))
  readers.get(key)?.discard()
  const timer = window.setTimeout(() => entry.discard(), 2000)
  const entry: Kept = {
    ...reader,
    discard() {
      clearTimeout(timer)
      if (readers.get(key) === entry) readers.delete(key)
      if (!keeping.delete(entry)) return
      stopWorker(entry.worker, undefined)
      entry.input?.close()
      entry.shared?.close()
    },
  }
  const { worker } = entry
  worker.onmessage = ({ data }: MessageEvent<Reply>) => {
    if ('error' in data) entry.discard()
  }
  worker.onerror = worker.onmessageerror = () => entry.discard()
  entry.input?.rebind(() => entry.discard())
  readers.set(key, entry)
  keeping.add(entry)
}
function reclaim(home: object, key: string) {
  const readers = kept.get(home)
  const entry = readers?.get(key)
  if (!entry || !readers) return
  readers.delete(key)
  // The timer and the set no longer own it. Its new stream does.
  keeping.delete(entry)
  entry.discard()
  return entry
}

/** What a job that needs FFmpeg gives while that is turned off. */
function refusal<T>({ track }: Job<Source>) {
  const live = track === 'live' || track === 'fragment-audio'
  const what = live ? 'stream' : track === 'text' ? 'subtitle track' : 'file'
  return new ReadableStream<T>({
    start: (controller) => controller.error(new NeedsFFmpeg(what)),
  })
}

function stream<T extends Output>(
  job: Job<Source>,
  signal: AbortSignal,
  configure?: (video: Details) => Promise<boolean>,
  cache?: IdleWorker,
  joining?: () => boolean,
  watch?: (packet: Packet) => void,
) {
  signal.throwIfAborted()
  // XVP converts most segments by itself, in the same worker. That tells when it
  // cannot. Everything else here is work for FFmpeg.
  if (!ffmpeg && job.track !== 'fragment') return refusal<T>(job)
  const idle = cache?.take()
  // A transport fragment usually needs no FFmpeg module at all. Every other
  // job takes a worker that already instantiated the module it will use.
  const kind = kindOf(job)
  job = { ...job, kind, ffmpeg }
  if (kind === 'extra') {
    const extension = extensionOf(job.file)
    if (extension) job.name = 'input.' + extension
    job.soundfont = soundfont
  }
  const spawn = () => new Worker(new URL('./codec-worker.ts', import.meta.url), { type: 'module' })
  // After a seek, the packet reader that already has this source open.
  const home =
    !idle &&
    (job.track === 'video' || job.track === 'audio') &&
    !job.software &&
    typeof job.file === 'object'
      ? job.file
      : undefined
  const key = readerKey(job)
  // The first video stream of a file continues in the worker that probed it.
  const probe = home && job.track === 'video' && !job.fullReader && !kept.get(home)?.has(key)
  let held = home && reclaim(home, probe ? 'probe' : key)
  // Stream audio keeps its own decoder. A pool refill would also start file readers.
  let spare =
    idle || held || !pooled || job.track === 'fragment'
      ? undefined
      : job.track === 'fragment-audio'
        ? launch(kind)
        : take(kind)
  let worker = idle ?? held?.worker ?? spare?.worker ?? spawn()
  // Seek commands this worker has been sent, and the one not yet answered.
  let sent = held?.seeks ?? 0
  let awaiting: number | undefined
  const send = (message: unknown, transfer: Transferable[] = []) => {
    if (!spare) return worker.postMessage(message, transfer)
    const post = () => {
      if (!stopped) worker.postMessage(message, transfer)
    }
    void spare.ready.then(post, post)
  }
  // Prepare local compressed video while WebCodecs is busy. Charge at
  // least one of eight slots per packet. The last packet may cross 1 MiB.
  // Never prefetch from a host reader, or retain decoded surfaces. A remote
  // file read through its shared window costs no request of its own.
  const remote =
    typeof job.file === 'object' && 'address' in job.file && 'cache' in job.file
      ? job.file.cache
      : undefined
  let shared = held ? held.shared : remote?.reader()
  const prefetch = job.track === 'video' && !job.software && (job.file instanceof Blob || !!remote)
  let queued: (VideoFrame | Chunk)[] | undefined
  // Only for software video. The first request establishes that the
  // pictures fit. Later pulls can overlap a four- and three-picture batch.
  const grants: number[] = []
  let overlap = false
  let drained = false
  let reusable = false
  let release: (() => void) | undefined
  let started = false
  let stopped = false
  // A packet-reader probe that answered. Its worker can read the video next.
  let probed = false
  let watchdog: number | undefined
  let requestedAt = 0
  let input = held?.input
  let access: ReturnType<typeof serveAuthorization> | undefined
  function stop() {
    if (stopped) return
    stopped = true
    queued?.forEach((frame) => 'close' in frame && frame.close())
    queued = undefined
    clearTimeout(watchdog)
    signal.removeEventListener('abort', abort)
    if (reusable && cache && !signal.aborted) {
      worker.onmessage = worker.onerror = worker.onmessageerror = null
      cache.keep(worker)
    } else if (home && started && !access && superseded(signal.reason)) {
      // The next position opens in this same task and takes the reader over.
      keep(home, key, { worker, input, shared, seeks: sent })
      release?.()
      return
    } else if (probed && !access && !signal.aborted && typeof job.file === 'object') {
      keep(job.file, 'probe', { worker, input, shared, seeks: sent })
      release?.()
      return
    } else {
      const pictures = job.software && (job.track === 'video' || job.track === 'live')
      stopWorker(
        worker,
        signal.reason,
        Boolean((release || grants.length) && pictures && job.track === 'video'),
        pictures,
      )
    }
    input?.close()
    shared?.close()
    access?.close()
    release?.()
  }
  let controller: ReadableStreamDefaultController<T>
  function failed(message: string) {
    controller.error(new WorkerFailure(message))
    stop()
  }
  // Arm at most one timer for the reader, even at high frame rates. Backpressure
  // and a paused player have no pending pull and consume no timeout budget.
  function checkProgress() {
    watchdog = undefined
    if (!release || stopped) return
    const remaining = requestedAt + 20000 - performance.now()
    if (remaining <= 0) return failed('The codec worker stopped responding.')
    watchdog = window.setTimeout(checkProgress, remaining)
  }
  function abort() {
    controller.error(signal.reason)
    stop()
  }
  function sourceFailed(error?: unknown) {
    controller.error(
      error instanceof SourceReadError
        ? error
        : new SourceReadError('The media reader failed to supply the requested bytes.'),
    )
    stop()
  }
  function begin() {
    if (job.track === 'fragment' && !idle) {
      // Share the already compiled code once. If this browser cannot
      // clone the module, the same worker can still remux with FFmpeg.
      try {
        return worker.postMessage({ ...job, assets, remuxModule: TsFragment.engine() })
      } catch (error) {
        if (!(error instanceof DOMException && error.name === 'DataCloneError')) throw error
      }
    }
    const common = { ...job, assets, ...(spare && { engineModule: engineModule() }) }
    const source =
      shared ?? (typeof job.file === 'object' && 'read' in job.file ? job.file : undefined)
    if (source) {
      input = serveBytes(source, sourceFailed, shared)
      send({ ...common, file: input.file }, [input.file.port])
      if (job.software && (job.track === 'video' || job.track === 'audio')) input.start()
    } else {
      const policy =
        typeof job.file === 'object' && 'address' in job.file ? job.file.policy : job.policy
      if (policy?.authorized) {
        access = serveAuthorization(policy)
        send({ ...common, authorization: access.port }, [access.port])
      } else send(common)
    }
  }
  // The kept reader cannot move in place for this container. Open a new one.
  function reopen() {
    stopWorker(worker, undefined)
    input?.close()
    shared?.close()
    held = input = undefined
    if (!ffmpeg) {
      shared = undefined
      controller.error(new NeedsFFmpeg())
      return stop()
    }
    shared = remote?.reader()
    sent = 0
    spare = pooled ? take(kind, true) : undefined
    worker = spare?.worker ?? spawn()
    bind()
    begin()
  }
  function bind() {
    worker.onerror = (event) => {
      event.preventDefault()
      failed('The codec worker stopped unexpectedly.')
    }
    worker.onmessageerror = () => failed('The codec worker returned an unreadable message.')
    worker.onmessage = ({ data: reply }: MessageEvent<Reply | Packets>) => {
      if (watch && awaiting === undefined && !signal.aborted && 'packets' in reply)
        for (const packet of reply.packets) watch(packet)
      const data = 'packets' in reply ? chunks(job, reply.packets) : reply
      if (awaiting !== undefined) {
        if ('sought' in data) {
          if (data.sought !== awaiting) return
          awaiting = undefined
          if (data.reopen) reopen()
          return
        }
        // A reply for the old position. An error still ends this reader.
        if (!('error' in data)) return
      } else if ('sought' in data) return
      if ('progress' in data) {
        // A decoded preroll picture proves liveness. Keep this pull
        // outstanding until the worker has a frame we can present.
        if (release) requestedAt = performance.now()
      } else if ('configure' in data) {
        // Complete the pending pull after choosing a decoder. The worker
        // holds the original response while the browser checks support.
        const native = configure?.(data.configure) ?? Promise.resolve(false)
        void native
          .catch(() => false)
          .then((usePlatform) => {
            if (!stopped) worker.postMessage(usePlatform)
          })
      } else if ('error' in data) {
        controller.error(
          data.needsFFmpeg
            ? new NeedsFFmpeg('stream')
            : data.readFailure
              ? new SourceReadError(data.error, data.status, data.lost)
              : new MediaError(data.error, data.status),
        )
        stop()
      } else if ('done' in data) {
        if (grants.length && queued?.length) {
          // The second request found EOF before the first drained.
          drained = true
          grants.length = 0
          return
        }
        // Audio has many outputs. Only the final reply acknowledges that
        // the decoder drained and released the previous input.
        reusable = job.track === 'fragment-audio'
        controller.close()
        stop()
      } else {
        reusable = job.track === 'fragment'
        probed = job.track === 'probe' && kind === 'reader'
        if (data.previous !== undefined && data.value instanceof VideoFrame)
          previousTimestamps.set(data.value, data.previous)
        // The second reply can arrive while a read is pending or
        // while the first reply is still queued. Keep decode order.
        if (grants.length) {
          grants.shift()
          if (data.more) {
            grants.unshift(3)
            overlap = true
          }
          if (!release) {
            queued ??= []
            queued.push(data.value as VideoFrame, ...(data.extra ?? []))
            return
          }
        }
        queued = data.extra?.slice()
        controller.enqueue(data.value as T)
        release?.()
        release = undefined
      }
    }
  }
  return new ReadableStream<T>(
    {
      start(target) {
        controller = target
        signal.addEventListener('abort', abort, { once: true })
        bind()
      },
      pull() {
        const frame = queued?.shift()
        if (frame) {
          controller.enqueue(frame as T)
          return Promise.resolve()
        }
        if (drained) {
          controller.close()
          stop()
          return Promise.resolve()
        }
        return new Promise<void>((resolve) => {
          release = resolve
          if (job.track !== 'live') {
            requestedAt = performance.now()
            if (watchdog === undefined) checkProgress()
          }
          if (started) {
            if (joining?.()) {
              if (!overlap) {
                grants.push(7)
                return worker.postMessage('refill')
              }
              // At this point no transfer is queued locally. Each pending
              // reply owns its full grant until it arrives. Rust verified
              // that the presenter retains at most two pictures.
              if (!grants.length) {
                grants.push(4)
                worker.postMessage('refill4')
              }
              if (grants.length === 1) {
                const count = 7 - grants[0]!
                grants.push(count)
                worker.postMessage(count === 3 ? 'refill3' : 'refill4')
              }
            } else if (!grants.length) worker.postMessage(null)
            return
          }
          started = true
          if (held) {
            // Move the open reader. Its first batch follows the acknowledgement.
            awaiting = ++sent
            input?.rebind(sourceFailed)
            return worker.postMessage(
              probe
                ? { select: job.start, index: job.index ?? -1, id: awaiting, track: job.track }
                : { seek: job.start, id: awaiting, track: job.track },
            )
          }
          begin()
        })
      },
      cancel: stop,
    },
    prefetch
      ? {
          highWaterMark: 1024 * 1024,
          size: (packet) => {
            const { byteLength } = job.raw ? (packet as Packet).data : (packet as EncodedVideoChunk)
            return Math.max(128 * 1024, byteLength)
          },
        }
      : { highWaterMark: 0 },
  )
}

export function broadcast(
  address: string,
  signal: AbortSignal,
  configure?: (video: Details) => Promise<boolean>,
  policy?: RequestPolicy,
) {
  return stream<Planar | VideoFrame | EncodedVideoChunk>(
    { file: address, policy, track: 'live', software: true, start: 0 },
    signal,
    configure,
  ).getReader()
}

/** One idle codec worker per task and connection. Failed and interrupted
 * jobs discard the worker and all of its native state. */
class IdleWorker {
  private idle?: Worker
  private timer?: number

  constructor(private readonly signal: AbortSignal) {
    signal.addEventListener('abort', this.release, { once: true })
  }

  take() {
    clearTimeout(this.timer)
    const worker = this.idle
    this.idle = undefined
    return worker
  }

  private release = () => {
    const worker = this.take()
    if (worker) stopWorker(worker, this.signal.reason)
  }

  keep(worker: Worker) {
    this.release()
    if (this.signal.aborted) return worker.terminate()
    this.idle = worker
    this.timer = window.setTimeout(this.release, 15000)
  }
}

export class FragmentAudio extends IdleWorker {
  private busy = false

  /** Decode one fragment that starts `offset` seconds later than it says. */
  async decode(file: File, offset: number, signal: AbortSignal, output: (block: Planar) => void) {
    if (this.busy) throw new Error('Overlapping audio fragments.')
    const reader = stream<Planar>(
      { file, track: 'fragment-audio', software: true, start: 0, offset },
      signal,
      undefined,
      this,
    ).getReader()
    this.busy = true
    try {
      for (;;) {
        const { done, value } = await reader.read()
        signal.throwIfAborted()
        if (done) return
        output(value)
      }
    } finally {
      await reader.cancel().catch(() => {})
      this.busy = false
    }
  }
}

export class Remuxer extends IdleWorker {
  async convert(file: File, signal: AbortSignal) {
    const reader = stream<Fragment>(
      { file, track: 'fragment', software: true, start: 0 },
      signal,
      undefined,
      this,
    ).getReader()
    try {
      const { value } = await reader.read()
      if (!value) throw new Error('Empty media fragment.')
      return value
    } finally {
      await reader.cancel().catch(() => {})
    }
  }
}

export function textPackets(
  file: Source,
  signal: AbortSignal,
  index: number,
  start: number,
  fullReader: boolean,
  embeddedFonts: boolean,
  raw: boolean,
) {
  return stream<TextPacket>(
    { file, track: 'text', software: false, fullReader, index, start, embeddedFonts, raw },
    signal,
  ).getReader()
}

export async function probeFile(
  file: Source,
  signal: AbortSignal,
  kind: Kind,
  index?: number,
  videoIndex?: number,
  metadata = false,
) {
  const reader = stream<Probe>(
    {
      file,
      track: 'probe',
      index,
      videoIndex,
      metadata,
      software: kind !== 'reader',
      kind,
      start: 0,
    },
    signal,
  ).getReader()
  try {
    const { value } = await reader.read()
    if (!value) throw new Error('No media metadata.')
    return value
  } finally {
    await reader.cancel().catch(() => {})
  }
}

export function packets<T extends Track>(
  file: Source,
  track: T,
  start: number,
  signal: AbortSignal,
  fullReader: boolean,
  index?: number,
  watch?: (packet: Packet) => void,
) {
  return stream<T extends 'video' ? EncodedVideoChunk : EncodedAudioChunk>(
    { file, track, start, software: false, fullReader, index },
    signal,
    undefined,
    undefined,
    undefined,
    watch,
  )
}

/** Encoded sound or pictures of a file as they are stored. */
export function storedPackets(
  file: Source,
  track: Track,
  start: number,
  signal: AbortSignal,
  fullReader: boolean,
  index?: number,
) {
  return stream<Packet>(
    { file, track, start, software: false, fullReader, index, raw: true },
    signal,
  )
}

export function pixelReader(file: Source, start: number, signal: AbortSignal) {
  return stream<NativePicture>(
    { file, track: 'video', start, software: true, rawPixels: true },
    signal,
  ).getReader()
}

export function decoded<T extends Track>(
  file: Source,
  track: T,
  start: number,
  signal: AbortSignal,
  index?: number,
  toneMapping?: boolean,
  joining?: () => boolean,
) {
  return stream<T extends 'video' ? VideoFrame : Planar>(
    { file, track, start, software: true, index, toneMapping },
    signal,
    undefined,
    undefined,
    track === 'video' ? joining : undefined,
  ).getReader()
}

/** Hand on what a decoder returns while there is room for it. */
export async function deliver<T extends VideoFrame | Planar>(
  reader: ReadableStreamDefaultReader<T>,
  signal: AbortSignal,
  room: () => boolean,
  wait: () => Promise<void>,
  output: (data: T) => void,
) {
  try {
    while (!signal.aborted) {
      if (!room()) {
        await wait()
        continue
      }
      const { done, value } = await reader.read()
      if (done) return
      output(value)
    }
  } finally {
    await reader.cancel().catch(() => {})
  }
}
