import initRust, {
  BroadcastStart,
  ByteRead,
  DamageBudget,
  FileScan,
  MovieProbe,
  RawTimeline,
  RpzaHistory,
  SdrMapper,
  TsFragment,
  initSync,
  request_delay,
} from '../generated/xvp.js'
import {
  MediaError,
  NeedsFFmpeg,
  cleanTag,
  listTrack,
  modulePaths,
  type CodecAssets,
  type Job,
  type Kind,
  type Planar,
  type Probe,
  type Packets,
  type Reply,
  type Warm,
} from './codecs'
import { pictureColors } from './colors'
import type { DecodedPixels } from './sdk'
import { PcmReader } from './pcm'
import {
  broadcastRead,
  continuousResponse,
  mediaRequest,
  receiveAuthorization,
  type RequestPolicy,
} from './requests'
import { discard, readRange } from './response'
import type { WorkerSource } from './source'

type Library = {
  read?: (offset: number, count: number) => Promise<Uint8Array>
  ccall(
    name: string,
    result: 'number',
    types: string[],
    values: number[],
    options: { async: true },
  ): Promise<number>
}
type Factory = (options: Record<string, unknown>) => Promise<Library>
const post = (message: Reply | Packets, transfer: Transferable[] = []) =>
  self.postMessage(message, { transfer })

// The page shares its compiled engine, so a worker instantiates it without a
// request. A browser that cannot clone modules loads the engine by address.
let sharedEngine: WebAssembly.Module | undefined
const loadEngine = (engine?: string) =>
  initRust(
    sharedEngine
      ? { module_or_path: sharedEngine }
      : engine
        ? { module_or_path: engine }
        : undefined,
  )

const loadFactory = (kind: Kind, assets?: CodecAssets) =>
  (
    import(/* @vite-ignore */ modulePaths(kind, assets).script) as Promise<{
      default: Factory
    }>
  ).then((loaded) => loaded.default)

// A spare worker imports its module loader before the first job arrives and
// keeps the code the page compiled for it.
let prepared: { kind: Kind; factory: Promise<Factory>; module?: WebAssembly.Module } | undefined
function prepare({ warm: kind, assets, module, engine }: Warm) {
  sharedEngine ??= engine
  // The compiled code follows once the page has it.
  if (prepared?.kind === kind) {
    prepared.module ??= module
    return
  }
  const factory = loadFactory(kind, assets)
  // The job that uses this worker reports a loader that failed.
  factory.catch(() => {})
  prepared = { kind, factory, module }
}

// A replacement source or seek terminates this worker, including pending fetches.
// Reject ignored or mismatched ranges before copying any data into WASM.
async function openSource(file: WorkerSource | string, engine?: string) {
  if (typeof file === 'string') throw new Error('Expected a finite source.')
  if ('port' in file) {
    const { port, size } = file
    return {
      size,
      read(offset: number, count: number) {
        return new Promise<Uint8Array>((resolve) => {
          port.onmessage = ({ data }: MessageEvent<Uint8Array>) => resolve(data)
          port.postMessage({ offset, count })
        })
      },
    }
  }
  if (file instanceof Blob)
    return {
      size: file.size,
      read: async (offset: number, count: number) =>
        new Uint8Array(await file.slice(offset, offset + count).arrayBuffer()),
    }
  // The host negotiated a single size for this file. Reuse it across
  // both tracks and all seeks. Local file workers skip Rust initialization.
  await loadEngine(engine)
  const { address, size, policy, etag } = file
  return {
    size,
    async read(offset: number, count: number) {
      // FFmpeg can seek around an I/O failure. Never resume with a different
      // representation, even when the demuxer treats a read error as EOF.
      if (readFailure) throw readFailure
      const request = new ByteRead(size, offset, count)
      try {
        const signal = AbortSignal.timeout(policy?.timeoutMs ?? 15000)
        const send = mediaRequest(address, policy, { signal }, request.header())
        const result = new Uint8Array(count)
        for (let retries = 0; ; retries++) {
          signal.throwIfAborted()
          let response: Response | undefined
          try {
            response = await send()
            await readRange(response, request, etag, result)
            return result
          } catch (error) {
            signal.throwIfAborted()
            const status = error instanceof TypeError ? undefined : response?.status
            // Report the HTTP status so the player can tell a denial from an outage.
            const failure =
              response && !response.ok && error instanceof Error
                ? new MediaError(error.message, response.status)
                : error
            // Every range is checked against the negotiated size, and against
            // the validator when the server sent one. A repeated request is
            // held to the same checks as the next one would be.
            if (response?.headers.has('Retry-After')) throw failure
            if (status === undefined && !(error instanceof TypeError)) throw failure
            const delay = request_delay(status, retries)
            if (delay === undefined) throw failure
            await new Promise((resolve) => setTimeout(resolve, delay))
          }
        }
      } catch (error) {
        readFailure = error
        // A dropped connection, an HTTP error and a timeout can pass. A
        // response that fails validation is a different file.
        sourceLost =
          error instanceof TypeError ||
          (error instanceof MediaError && error.status !== undefined) ||
          (error instanceof DOMException && error.name === 'TimeoutError')
        throw error
      } finally {
        request.free()
      }
    },
  }
}

// Live TS is unseekable. Retain at most the unread tail of the last network
// chunk and let FFmpeg consume short reads without waiting for a full block.
async function openBroadcast(address: WorkerSource | string, policy?: RequestPolicy) {
  if (typeof address !== 'string') throw new Error('Expected a stream URL.')
  const response = await continuousResponse(address, policy, { kind: 'ts' })
  if (!response.ok || !response.body) {
    await response.body?.cancel()
    throw new MediaError('Cannot open stream (HTTP ' + response.status + ').', response.status)
  }
  const reader = response.body.getReader()
  let tail = new Uint8Array()
  return {
    size: 0,
    async read(_offset: number, count: number) {
      while (!tail.length) {
        const { done, value } = await broadcastRead(reader, policy)
        if (done) return tail
        tail = value
      }
      const bytes = tail.subarray(0, count)
      tail = tail.subarray(bytes.length)
      return bytes
    },
  }
}

let lib: Library
let engine: string | undefined
let budget: DamageBudget | undefined
let readFailure: unknown
let sourceLost = false
let waitingForKey = false
let readingText = false
let fragmentAudio = false
let fragmentOffset = 0
let canTransmux = false
let burst: VideoFrame[] | undefined
let burstEnded = false
function outputVideo(value: VideoFrame, previous?: number) {
  if (burst) burst.push(value)
  else post({ value, previous }, [value])
}
let fileAudio: PcmReader | undefined
let decodedAudio: Planar | undefined

// A packet reader answers each request with every packet the demuxer can
// supply before it has to wait for the source, instead of one message a
// packet. A seek moves the open reader, so the file is not parsed again.
// The page builds the encoded chunks. One built here would hold its bytes
// until this worker's next garbage collection, long after the page is done.
type Packet = Packets['packets'][number]
const BATCH_PACKETS = 32
const BATCH_BYTES = 512 * 1024
let batching = false
let packetVideo = false
let demuxed: Packet[] = []
let demuxedBytes = 0
// The page is waiting for a batch.
let owed = false
// Bumped by each seek. A request queued behind an earlier one is dropped.
let seeks = 0
let demuxing: Promise<void> | undefined

function deliver() {
  if (!owed || !demuxed.length) return false
  owed = false
  const batch = demuxed
  demuxed = []
  demuxedBytes = 0
  post(
    { packets: batch },
    batch.map((packet) => packet.data.buffer),
  )
  return true
}

async function demux() {
  while (owed) {
    const code = await call('pull')
    if (!code) {
      if (owed && !deliver()) {
        owed = false
        post({ done: true })
      }
      return
    }
    if (code === 2) await damaged()
    else budget?.decoded()
    if (demuxed.length >= BATCH_PACKETS || demuxedBytes >= BATCH_BYTES) deliver()
  }
}

// One demuxer call runs at a time. A batch that left early, because the
// next packet waits for the source, leaves that packet for the next request.
async function pump() {
  owed = true
  demuxing ??= demux().finally(() => {
    demuxing = undefined
  })
  await demuxing
}

// The probe already parsed this file. Its worker goes on to read the video
// packets, so the first picture does not wait for a second open.
let probing = false
// The last block read. The demuxer copies it before it asks for the next.
let copied: Uint8Array | undefined

let selectable = false
async function select(target: number, index: number, id: number) {
  if (!selectable) return post({ sought: id, reopen: true })
  selectable = false
  batching = packetVideo = waitingForKey = true
  demuxed = []
  demuxedBytes = 0
  owed = false
  const code = await lib.ccall(
    'select_track',
    'number',
    ['number', 'number', 'number', 'number', 'number'],
    [1, 0, target, index, 0],
    { async: true },
  )
  if (readFailure) throw readFailure
  if (code < 0) return post({ sought: id, reopen: true })
  post({ sought: id })
  await pump()
}

async function reseek(target: number, id: number) {
  demuxed = []
  demuxedBytes = 0
  owed = false
  const code = await lib.ccall('reseek', 'number', ['number'], [target], { async: true })
  if (readFailure) throw readFailure
  // This container or codec needs a new reader. The page opens one.
  if (code < 0) return post({ sought: id, reopen: true })
  waitingForKey = packetVideo
  post({ sought: id })
  await pump()
}

function postAudio(value: Planar) {
  post({ value }, [value.samples.buffer])
}

async function call(name: string, ...args: number[]) {
  const code = await lib.ccall(
    name,
    'number',
    args.map(() => 'number'),
    args,
    { async: true },
  )
  if (readFailure) throw readFailure
  if (code < 0) throw new Error('FFmpeg ' + name + ' failed (' + code + ').')
  return code
}

async function openJob({
  file,
  track,
  software,
  start: target,
  fullReader,
  assets,
  remuxModule,
  engineModule,
  policy,
  authorization,
  index: streamIndex = -1,
  videoIndex = -1,
  embeddedFonts = false,
  metadata = false,
  toneMapping = false,
  rawPixels = false,
  raw: rawPackets = false,
  kind = software || fullReader ? 'decoder' : 'reader',
  name,
  soundfont,
  ffmpeg = true,
  offset = 0,
}: Job) {
  if (authorization) {
    const owner = typeof file === 'object' && 'address' in file ? file.policy : policy
    if (!owner?.authorized) throw Error('Unexpected authorization channel.')
    receiveAuthorization(owner, authorization)
  }
  fragmentAudio = track === 'fragment-audio'
  fragmentOffset = offset
  fileAudio = track === 'audio' && software ? new PcmReader() : undefined
  batching = packetJob({ track, software })
  packetVideo = track === 'video'
  probing = track === 'probe'
  selectable = false
  sharedEngine ??= engineModule ?? remuxModule
  if (remuxModule) {
    try {
      initSync({ module: remuxModule })
      canTransmux = true
    } catch {
      // Instantiation can fail under a worker-specific content policy.
      canTransmux = false
    }
  }
  if (!ffmpeg && !canTransmux) {
    // The page could not hand the engine over. Nothing else converts here.
    await loadEngine(assets?.engine)
    canTransmux = true
  }
  // Keep the original Blob available for the general demuxer. Try each
  // independent segment, even after a previous one needed FFmpeg.
  if (
    track === 'fragment' &&
    canTransmux &&
    file instanceof Blob &&
    (!ffmpeg || (file.size <= 8 * 1024 * 1024 && file.size % 188 === 0))
  ) {
    const fragment = TsFragment.convert(new Uint8Array(await file.arrayBuffer()), !ffmpeg)
    if (fragment) {
      const origin = fragment.origin
      const bytes = fragment.into_bytes() as Uint8Array<ArrayBuffer>
      return post({ value: { bytes, origin } }, [bytes.buffer])
    }
  }
  if (!ffmpeg) throw new NeedsFFmpeg('stream')
  if ((track === 'fragment' || fragmentAudio) && lib) {
    const source = await openSource(file)
    lib.read = source.read
    return fragmentAudio ? decodeAudioFragment(source.size) : convert(source.size)
  }
  // An absolute URL also keeps Vite from rewriting the worker module as a source import.
  const decode = kind !== 'reader'
  const ready = prepared?.kind === kind ? prepared : undefined
  prepared = undefined
  const compiled = ready?.module
  const { binary } = modulePaths(kind, assets)
  let refuse!: (reason: unknown) => void
  const refused = new Promise<never>((_, reject) => (refuse = reject))
  refused.catch(() => {})
  engine = assets?.engine
  const [create, source] = await Promise.all([
    ready?.factory ?? loadFactory(kind, assets),
    track === 'live' ? openBroadcast(file, policy) : openSource(file, engine),
    // One connection, so the engine loads once. It decides how far to scan
    // for the picture format and when the joined broadcast may start.
    (track === 'live' || toneMapping) && loadEngine(engine),
  ])
  const broadcast = track === 'live' ? new BroadcastStart() : undefined
  let retained: number | undefined
  let previous: number | undefined
  let lastProgress = -Infinity
  let history: RpzaHistory | undefined
  let estimated = false
  let raw: RawTimeline | undefined
  const probe: Probe = {
    format: '',
    duration: 0,
    origin: 0,
    fps: 0,
    chapters: [],
    videoTracks: [],
    audioTracks: [],
    subtitles: [],
  }
  let script: Uint8Array<ArrayBuffer> | undefined
  const fonts: Uint8Array<ArrayBuffer>[] = []
  // Teletext carries pages without a duration. Select the subtitle stream,
  // then use the packet reader so those updates survive demultiplexing.
  readingText = track === 'text' && !rawPackets
  waitingForKey = track === 'video' && !software
  // Keep references only while probing. Use the same bytes FFmpeg needed
  // for inspection, including noncontiguous reads around a large mdat.
  const ranges: [number, Uint8Array][] = []
  let allowance = 2 * 1024 * 1024
  const readProbe = async (at: number, count: number) => {
    const bytes = await source.read(at, count)
    if (ranges.length < 16 && bytes.byteLength <= allowance) {
      ranges.push([at, bytes])
      allowance -= bytes.byteLength
    }
    return bytes
  }
  let mapper: SdrMapper | undefined
  let curve: number | undefined
  const created = create({
    // Instantiate the code the page already compiled. Fetch it here only if
    // that instance cannot be created in this worker.
    ...(compiled && {
      instantiateWasm(
        imports: WebAssembly.Imports,
        receive: (instance: WebAssembly.Instance, module?: WebAssembly.Module) => void,
      ) {
        WebAssembly.instantiate(compiled, imports)
          .then(
            (instance) => receive(instance, compiled),
            async () => {
              const loaded = await WebAssembly.instantiateStreaming(
                fetch(binary, { credentials: 'same-origin' }),
                imports,
              )
              receive(loaded.instance, loaded.module)
            },
          )
          .catch(refuse)
        return {}
      },
    }),
    toneMapping,
    rawPixels,
    name,
    soundfont,
    measured(start: number, end: number) {
      const span = FileScan.span(start, end)
      if (span) Object.assign(probe, { duration: span, origin: start })
    },
    pixels(
      data: Uint8Array<ArrayBuffer>,
      width: number,
      height: number,
      format: DecodedPixels['format'],
      timestamp: number,
      matrix: number,
      range: number,
      primaries: number,
      transfer: number,
    ) {
      const picture = {
        data,
        width,
        height,
        format,
        matrix,
        fullRange: range === 2 ? true : range === 1 ? false : undefined,
        primaries,
        transfer,
      }
      post({ value: { picture, timestamp: Math.round(timestamp) } }, [data.buffer])
    },
    ...(assets && { locateFile: () => binary }),
    async read(at: number, count: number) {
      // Hand over what is demuxed before waiting for more bytes.
      deliver()
      if (copied) discard(copied)
      copied = undefined
      if (probing) return readProbe(at, count)
      return (copied = await source.read(at, count))
    },
    rpza(packet: Uint8Array, width: number, height: number) {
      if (width !== probe.video?.width || height !== probe.video.height) return -1
      return history?.observe(packet) ?? -1
    },
    fragment(bytes: Uint8Array<ArrayBuffer>) {
      post({ value: { bytes, origin: probe.origin } }, [bytes.buffer])
    },
    timeline(duration: number, origin: number, fps: number, format: string, estimate: number) {
      estimated = !!estimate
      Object.assign(probe, { duration, origin, fps, format })
    },
    rawTiming(packets: number, ticks: number, num: number, den: number) {
      const duration = raw?.finish(packets, ticks, num, den)
      if (!duration) return
      probe.duration = duration
      probe.origin = 0
      if (probe.video) probe.fps = packets / duration
    },
    fileTag(key: string, value: string) {
      // Only fixed keys from the worker adapter. Never interpret tag text as markup.
      const text = cleanTag(value)
      if (text) probe.tags = { ...probe.tags, [key]: text }
    },
    cover(data: Uint8Array<ArrayBuffer>) {
      probe.cover = data
    },
    chapter(start: number, end: number, title: string) {
      start = Math.max(0, start - probe.origin)
      end -= probe.origin
      if (Number.isFinite(end) && end > start)
        probe.chapters.push({
          start,
          end,
          title: title || 'Chapter ' + (probe.chapters.length + 1),
        })
    },
    track(
      index: number,
      codec: string,
      language: string,
      title: string,
      flags: number,
      media: number,
    ) {
      if (
        media === 0 &&
        ![
          'hdmv_pgs_subtitle',
          'dvd_subtitle',
          'eia_608',
          'dvb_subtitle',
          'dvb_teletext',
          'subrip',
          'webvtt',
          'ass',
          'ssa',
          'mov_text',
          'text',
        ].includes(codec)
      )
        return
      const list =
        media === 2 ? probe.videoTracks : media === 1 ? probe.audioTracks : probe.subtitles
      const forced = Boolean(flags & 64)
      const description = Boolean(flags & 256)
      listTrack(list, { index, codec, language, title, forced, description })
    },
    scriptData(font: number, bytes: Uint8Array<ArrayBuffer>) {
      if (font) fonts.push(bytes)
      else script = bytes
    },
    bitmap(start: number, duration: number, data: Uint8Array<ArrayBuffer>) {
      post({ value: { bitmap: true, start: start - probe.origin, duration, data } }, [data.buffer])
    },
    cue(start: number, duration: number, data: Uint8Array<ArrayBuffer>) {
      post({ value: { start: start - probe.origin, duration, data } }, [data.buffer])
    },
    describe(
      video: number,
      codec: string,
      width: number,
      height: number,
      profile: number,
      level: number,
      rate: number,
      channels: number,
      supported: number,
      extra: Uint8Array<ArrayBuffer> | undefined,
      rotation: number,
      sarNum: number,
      sarDen: number,
      tickUs: number,
      srgb: number,
      dolby: number,
    ) {
      if (fragmentAudio) return
      probe[video ? 'video' : 'audio'] = {
        codec,
        extra,
        rotation,
        sarNum,
        sarDen,
        tickUs,
        srgb420: Boolean(srgb),
        dolby: Boolean(dolby),
        width,
        height,
        profile,
        level,
        rate,
        channels,
        supported: Boolean(supported),
      }
    },
    audio(
      samples: Float32Array<ArrayBuffer>,
      channels: number,
      rate: number,
      timestamp: number,
      places: number,
    ) {
      const block = { samples, channels, rate, timestamp, places }
      if (fileAudio) decodedAudio = block
      else postAudio(block)
    },
    preroll(timestamp: number) {
      // Discard the pixels, but keep the earlier PTS for backward stepping.
      // A valid decoded frame also ends any consecutive run of damage.
      budget?.decoded()
      const pts = Math.round(timestamp)
      if (retained !== pts) previous = retained
      retained = pts
      const now = performance.now()
      if (now - lastProgress >= 1000) {
        post({ progress: true })
        lastProgress = now
      }
    },
    video(
      bytes: Uint8Array<ArrayBuffer>,
      width: number,
      height: number,
      format: 'RGBA' | 'I420' | 'I420P10' | 'I422P10',
      timestamp: number,
      matrix: number,
      range: number,
      primaries: number,
      transfer: number,
    ) {
      // The packed RGB path is full-range and has no chroma padding.
      if (toneMapping) {
        if (
          format !== 'I420P10' ||
          matrix !== 9 ||
          range !== 1 ||
          primaries !== 9 ||
          (transfer !== 16 && transfer !== 18)
        )
          throw new Error('Expected limited-range BT.2020 I420P10 with PQ or HLG.')
        if (!mapper || curve !== transfer) {
          mapper?.free()
          mapper = new SdrMapper(transfer)
          curve = transfer
        }
        const codedWidth = width + (width & 1)
        const codedHeight = height + (height & 1)
        const pixels = mapper.rgba(codedWidth, codedHeight, bytes)
        const value = new VideoFrame(pixels, {
          format: 'RGBA',
          codedWidth,
          codedHeight,
          visibleRect: { x: 0, y: 0, width, height },
          colorSpace: {
            matrix: 'rgb',
            fullRange: true,
            primaries: 'bt709',
            transfer: 'iec61966-2-1',
          },
          timestamp: Math.round(timestamp),
        })
        outputVideo(value, retained === value.timestamp ? previous : undefined)
        previous = retained = undefined
        return
      }
      const rgb = format === 'RGBA'
      const planar422 = format === 'I422P10'
      const value = new VideoFrame(bytes, {
        // The DOM declaration omits the probed ten-bit formats.
        format: format as VideoPixelFormat,
        // The worker pads 4:2:0 storage to whole chroma samples.
        codedWidth: rgb ? width : width + (width & 1),
        codedHeight: rgb || planar422 ? height : height + (height & 1),
        visibleRect: { x: 0, y: 0, width, height },
        colorSpace: {
          ...pictureColors(
            width,
            height,
            [primaries, transfer, matrix],
            range === 2 ? true : range === 1 ? false : undefined,
          ),
          ...(rgb && { matrix: 'rgb' }),
        },
        timestamp: Math.round(timestamp),
      })
      outputVideo(value, retained === value.timestamp ? previous : undefined)
      previous = retained = undefined
    },
    admit: (video: number, key: number, seconds: number) =>
      Number(broadcast?.admit(Boolean(video), Boolean(key), seconds) ?? true),
    packet(data: Uint8Array<ArrayBuffer>, timestamp: number, key: number) {
      if (track === 'text')
        return post({ value: { start: timestamp / 1e6 - probe.origin, duration: 0, data } }, [
          data.buffer,
        ])
      if (waitingForKey && !key) return
      waitingForKey = false
      const init = {
        data,
        timestamp: Math.round(timestamp),
        type: key || track === 'audio' ? 'key' : 'delta',
      } as const
      if (batching) {
        demuxed.push({ data, timestamp: init.timestamp, key: init.type === 'key' })
        demuxedBytes += data.byteLength
        return
      }
      const make = track === 'audio' ? EncodedAudioChunk : EncodedVideoChunk
      post({ value: new make({ ...init, transfer: [data.buffer] }) })
    },
  })
  lib = await Promise.race([created, refused])
  if (track === 'fragment') return convert(source.size)
  if (fragmentAudio) return decodeAudioFragment(source.size)
  if (broadcast) {
    let pictured = await call(
      'open_broadcast',
      broadcast.bytes(),
      broadcast.micros(),
      BroadcastStart.retain(),
    )
    while (!pictured && broadcast.widen())
      pictured = await call('rescan', broadcast.bytes(), broadcast.micros())
    await call('publish')
  } else {
    const angle = track === 'video' ? streamIndex : videoIndex
    await call('open_input', source.size, angle + 1)
  }
  let elementary = false
  if (!broadcast && decode && (estimated || probe.duration === 0)) {
    await loadEngine(engine)
    if (RawTimeline.applies(probe.format)) {
      probe.duration = 0
      raw = RawTimeline.create(probe.format, source.size)
      if (!raw) throw new Error('Raw stream exceeds the scan budget.')
      try {
        elementary = true
        if (track === 'probe') await call('measure_packets', RawTimeline.max_packets())
      } finally {
        raw.free()
        raw = undefined
      }
    } else if (kind === 'extra' && track === 'probe' && probe.duration <= 0) {
      if (FileScan.allowed(source.size)) await call('measure_file', FileScan.max_packets())
    }
  }
  if (track === 'probe') {
    await call('catalog', streamIndex, Number(metadata && (decode || !!probe.video)))
    if (probe.video && !probe.audio && probe.origin === 0 && probe.format.startsWith('mov,')) {
      await loadEngine(engine)
      const movie = new MovieProbe(source.size)
      try {
        for (const [at, bytes] of ranges) movie.observe(at, bytes)
        probe.duration = movie.end(probe.duration) ?? probe.duration
      } finally {
        movie.free()
      }
    }
    probe.chapters.sort((a, b) => a.start - b.start)
    post({ value: probe }, probe.cover ? [probe.cover.buffer] : [])
    probing = false
    ranges.length = 0
    selectable = !decode && !elementary
    return
  }
  if (track === 'live') {
    if (!probe.video) throw new Error('No video in this broadcast.')
    return post({ configure: probe.video })
  }
  if (track === 'text') {
    await call('select_text', streamIndex, target + probe.origin, Number(embeddedFonts))
    if (script)
      return post({ value: { start: 0, duration: 0, data: script, fonts } }, [
        script.buffer,
        ...fonts.map((b) => b.buffer),
      ])
  } else {
    if (
      track === 'video' &&
      software &&
      probe.video?.codec === 'rpza' &&
      target > probe.origin + 3
    ) {
      await loadEngine(engine)
      history = RpzaHistory.create(probe.video.width, probe.video.height)
    }
    try {
      await call(
        'select_track',
        Number(track === 'video'),
        Number(software),
        target,
        streamIndex,
        Number(elementary),
      )
    } finally {
      history?.free()
      history = undefined
    }
  }
  await next()
}

async function convert(size: number) {
  await call('open_input', size, 0)
  await call('fragment')
  // Drop the Blob and its backing store while the worker is idle.
  lib.read = undefined
}

async function decodeAudioFragment(size: number) {
  await call('start_fragment_audio', fragmentOffset * 1e6)
  await call('open_input', size, 0)
  await call('select_track', 0, 1, 0, -1, 0)
  await next()
}

// The codec reports each damaged packet or frame. The engine decides whether
// to continue. It loads on the first report, so intact files never fetch it.
async function damaged() {
  if (!budget) {
    await loadEngine(engine)
    budget = new DamageBudget()
  }
  if (!budget.skip()) throw new Error('This media is too damaged to play.')
}

async function pullAudio(): Promise<Planar | 'damage' | 'end'> {
  const code = await call('pull')
  if (!code) return 'end'
  if (code === 2) {
    await damaged()
    return 'damage'
  }
  budget?.decoded()
  const block = decodedAudio
  decodedAudio = undefined
  if (!block) throw new Error('Missing decoded audio block.')
  return block
}

async function next() {
  if (batching) return pump()
  if (fileAudio) {
    const block = await fileAudio.read(pullAudio)
    return block ? postAudio(block) : post({ done: true })
  }
  for (;;) {
    const code = await call(readingText ? 'pull_text' : 'pull')
    if (!code) {
      if (fragmentAudio) {
        await call('finish_fragment_audio')
        lib.read = undefined
        budget?.free()
        budget = undefined
      }
      if (burst) {
        burstEnded = true
        return
      }
      return post({ done: true })
    }
    if (code === 2 && !readingText) await damaged()
    else {
      budget?.decoded()
      if (!waitingForKey) return
    }
  }
}
// Join refill is only requested after the initial software pictures and
// their seek history have been consumed. Rust reserves seven slots before
// the request. Split transfers at four to bound dispatch work per message.
async function refill(limit: number) {
  const values: VideoFrame[] = []
  burst = values
  try {
    while (values.length < limit && !burstEnded) {
      const before = values.length
      await next()
      if (burstEnded) break
      if (values.length !== before + 1) throw Error('Missing refill picture.')
      const last = values.at(-1)!
      if (last.codedWidth * last.codedHeight > 1280 * 720) break
    }
    if (!values.length) return post({ done: true })
    if (values.length > 4) {
      const first = values.slice(0, 4)
      post({ value: first[0]!, extra: first.slice(1), more: true }, first)
      values.splice(0, 4)
    }
    post({ value: values[0]!, extra: values.slice(1) }, values)
  } catch (error) {
    for (const frame of values) frame.close()
    throw error
  } finally {
    burst = undefined
  }
}
// Both name their track, as the job that opened the reader did.
type Seek = { seek: number; id: number; track: Job['track'] }
type Select = { select: number; index: number; id: number; track: Job['track'] }
type Command = Job | Warm | Seek | Select | boolean | null | 'refill' | 'refill3' | 'refill4'
const packetJob = (job: Pick<Job, 'track' | 'software'>) =>
  (job.track === 'video' || job.track === 'audio') && !job.software
let pending: 'refill3' | 'refill4' | undefined
async function handle(data: Command) {
  if (burstEnded) return post({ done: true })
  if (data === 'refill') return refill(7)
  if (data === 'refill3' || data === 'refill4') {
    // A second grant can arrive while FFmpeg is waiting on the input
    // port. Never re-enter the decoder or queue more than one such grant.
    if (burst) {
      if (pending) throw Error('Too many refill requests.')
      pending = data
      return
    }
    await refill(data === 'refill3' ? 3 : 4)
    if (pending) {
      const queued = pending
      pending = undefined
      await handle(queued)
    }
    return
  }
  if (typeof data === 'boolean') await call('select_live', Number(data))
  else if (data && 'warm' in data) return prepare(data)
  else if (data && 'seek' in data) return reseek(data.seek, data.id)
  else if (data && 'select' in data) return select(data.select, data.index, data.id)
  else if (data) return openJob(data)
  await next()
}

// Packet readers take their commands in turn: a seek can arrive while the
// demuxer still waits for bytes, and FFmpeg must never be re-entered.
let turn: Promise<unknown> = Promise.resolve()
function inTurn(data: Command) {
  const seek = !!data && typeof data === 'object' && 'seek' in data
  if (seek) {
    // Stop reading for the old position after the call in flight.
    seeks++
    owed = false
  }
  const epoch = seeks
  const task = turn.then(() => (seek || epoch === seeks ? handle(data) : undefined))
  turn = task.catch(() => {})
  return task
}

self.onmessage = ({ data }: MessageEvent<Command | 'shutdown'>) => {
  if (data === 'shutdown') {
    self.onmessage = null
    pending = undefined
    if (burst) {
      for (const frame of burst) frame.close()
      burst.length = 0
    }
    self.postMessage('stopped')
    self.close()
    return
  }
  const serial =
    batching ||
    (!!data &&
      typeof data === 'object' &&
      ('select' in data || 'seek' in data || ('software' in data && packetJob(data))))
  const task = serial ? inTurn(data) : handle(data)
  task.catch((error) =>
    post({
      readFailure: !!readFailure,
      lost: sourceLost,
      status: error instanceof MediaError ? error.status : undefined,
      needsFFmpeg: error instanceof NeedsFFmpeg,
      error: error instanceof Error ? error.message : 'Codec worker failed.',
    }),
  )
}
