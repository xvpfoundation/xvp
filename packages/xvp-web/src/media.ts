import { XvpError } from './errors'
import type { FileServices } from './file-captions'
import {
  extensionOf,
  NeedsFFmpeg,
  probeFile,
  SourceReadError,
  useModule,
  usesFFmpeg,
  WorkerFailure,
  type Details,
  type Kind,
  type Track,
  type Probe,
} from './codecs'
import {
  artwork_mime,
  audio_codec,
  audio_description,
  bundled_audio,
  misread_container,
  DecoderPlan,
  media_duration,
  display_geometry,
  standard_definition,
  video_codec,
  video_description,
  needs_decoders,
  own_pictures,
  packet_timestamps_usable,
} from '../generated/files.js'
import { describeFile, storedPackets } from './file'
import { prepareFiles } from './files'
import { preparePictures } from './pictures'
import { decodesSound, prepareSound } from './sound'
import type { Source } from './source'

export type Media = {
  chapters: Probe['chapters']
  tags?: Probe['tags']
  artwork?: Blob
  videoTracks: Probe['videoTracks']
  videoIndex?: number
  audioTracks: Probe['audioTracks']
  subtitles: Probe['subtitles']
  services?: FileServices
  audioIndex?: number
  duration: number
  origin: number
  video?: Details
  audio?: Details
  fps: number
  toneMapping?: boolean
  videoDecoder?: VideoDecoderConfig | 'own' | 'software'
  audioDecoder: AudioDecoderConfig | 'own' | 'software' | undefined
  geometry: ReturnType<typeof geometryFor>
  fullReader: boolean
  plan: DecoderPlan
}

// A transport stream carries codec headers in-band. Passing the Annex B
// headers as a configuration record makes WebCodecs expect length prefixes.
export function videoConfig(video: Details, transport: boolean): VideoDecoderConfig | undefined {
  const { width, height, profile, level } = video
  const extra = transport ? undefined : video_description(video.codec, video.extra ?? [])
  const description = extra && new Uint8Array(extra)
  const codec = video_codec(video.codec, profile, level, description ?? [])
  if (!codec) return
  // The container can still name the high-definition colors. Safari already
  // assumes the right ones.
  const known = video.srgb420 || navigator.vendor === 'Apple Computer, Inc.'
  const fullRange = known
    ? undefined
    : standard_definition(video.codec, width, height, video.extra ?? [])
  const colorSpace: VideoColorSpaceInit | undefined =
    fullRange === undefined
      ? undefined
      : { matrix: 'smpte170m', primaries: 'bt709', transfer: 'bt709', fullRange }
  return { codec, codedWidth: width, codedHeight: height, description, colorSpace }
}

function audioConfig(audio: Details, transport: boolean): AudioDecoderConfig | undefined {
  const { rate, channels, profile } = audio
  if (!(rate > 0 && channels > 0)) return
  const extra = transport ? [] : (audio.extra ?? [])
  const codec = audio_codec(audio.codec, profile, extra)
  if (!codec) return
  const data = audio_description(audio.codec, extra)
  return {
    codec,
    sampleRate: rate,
    numberOfChannels: channels,
    description: data && new Uint8Array(data),
  }
}

// Unpack the Rust display transform once. Keep the usual square-pixel
// path responsive to mid-stream resolution changes.
function geometryFor({ width, height, rotation, sarNum, sarDen }: Details) {
  const values = display_geometry(width, height, rotation, sarNum, sarDen)
  if (!values)
    throw new Error(
      'Missing or oversized video dimensions. Managed video supports up to 4096 × 2304 pixels in total.',
    )
  const [canvasWidth, canvasHeight, drawWidth, drawHeight, a, b, c, d, e, f] = values
  if (drawWidth === width && a === 1) return
  return {
    width: canvasWidth!,
    height: canvasHeight!,
    drawWidth: drawWidth!,
    drawHeight: drawHeight!,
    transform: { a, b, c, d, e, f },
  }
}

// Some canvas backends apply the wrong matrix even with all four
// color tags present. Test a synthetic constant, never content pixels.
// Keep the result local to this realm. If readback is unavailable, leave
// decoder selection alone. No probe runs on untagged or HDR sources.
let preferRgb: boolean | undefined
function needsRgbConversion() {
  if (preferRgb !== undefined) return preferRgb
  let frame: VideoFrame | undefined
  try {
    const canvas = document.createElement('canvas')
    canvas.width = canvas.height = 8
    const ctx = canvas.getContext('2d')
    if (!ctx) return false
    const bytes = new Uint8Array(96)
    bytes.fill(100, 0, 64)
    bytes.fill(200, 64, 80)
    bytes.fill(80, 80)
    frame = new VideoFrame(bytes, {
      format: 'I420',
      codedWidth: 8,
      codedHeight: 8,
      timestamp: 0,
      colorSpace: {
        matrix: 'bt709',
        primaries: 'bt709',
        transfer: 'iec61966-2-1',
        fullRange: false,
      },
    })
    ctx.drawImage(frame, 0, 0)
    const rgb = ctx.getImageData(4, 4, 1, 1).data
    // Limited-range BT.709 for Y=100 Cb=200 Cr=80, rounded to 8 bits.
    preferRgb = rgb[3] === 255 && [12, 108, 250].some((value, i) => Math.abs(value - rgb[i]!) > 5)
  } catch {
    preferRgb = false
  } finally {
    frame?.close()
  }
  return preferRgb
}

// Whether a header describes something that can play.
function usable(probe?: Probe) {
  if (!probe || (!probe.video && !probe.audio)) return false
  const { video, format, duration, origin } = probe
  return (
    !!media_duration(format, duration, origin) &&
    (!video ||
      !!display_geometry(video.width, video.height, video.rotation, video.sarNum, video.sarDen))
  )
}

// What describes the pictures and the shape of a sample, if XVP itself can decode
// them. Without a description in the header, the first packet has one.
async function ownPictures(
  file: Source,
  { video, format, origin, exact }: Probe,
  signal: AbortSignal,
  index?: number,
): Promise<Pick<Details, 'sarNum' | 'sarDen' | 'extra'> | undefined> {
  if (!video || !(exact || packet_timestamps_usable(format, video.codec))) return
  let { extra } = video
  let shape = own_pictures(video.codec, extra ?? [])
  if (shape && !shape.length) {
    const reader = storedPackets(file, 'video', origin, signal, false, index).getReader()
    try {
      extra = (await reader.read()).value?.data
      shape = extra && own_pictures(video.codec, extra)
    } finally {
      await reader.cancel().catch(() => {})
    }
  }
  if (!shape?.length) return
  const [sarNum = 0, sarDen = 0] = shape
  return { sarNum, sarDen, extra }
}

export async function inspect(
  file: Source,
  signal: AbortSignal,
  {
    audioIndex,
    forceSoftware = false,
    videoIndex,
    metadata = false,
  }: {
    audioIndex?: number
    forceSoftware?: boolean
    videoIndex?: number
    metadata?: boolean
  } = {},
): Promise<Media> {
  await prepareFiles()
  signal.throwIfAborted()
  // Some inputs need a decoder to discover track dimensions and sample
  // rates. A header-only reader cannot supply these for every format.
  const readHeader = (kind: Kind, required = false) =>
    probeFile(file, signal, kind, audioIndex, videoIndex, metadata).catch((error: unknown) => {
      signal.throwIfAborted()
      const final = error instanceof WorkerFailure || error instanceof NeedsFFmpeg
      if (error instanceof SourceReadError || (required && final)) throw error
      return undefined
    })
  // Forced software needs the decoder registry on every path. Do not
  // launch a second worker to read the same header without the registry.
  let probe = forceSoftware
    ? undefined
    : ((await describeFile(file, signal, { audio: audioIndex, video: videoIndex })) ??
      (await readHeader('reader')))
  signal.throwIfAborted()
  // Every module has to take the same tracks, and the others take the first ones.
  videoIndex ??= probe?.preferred?.video
  audioIndex ??= probe?.preferred?.audio
  const ffmpeg = usesFFmpeg()
  let full =
    ffmpeg &&
    (!probe?.video ||
      (!probe.exact &&
        needs_decoders(probe.format, probe.origin, probe.video.width, probe.video.height)))
  // Both modules read the same containers. One the packet reader cannot open
  // goes straight to the module for rare formats.
  if (full && (probe || forceSoftware)) probe = await readHeader('decoder', true)
  signal.throwIfAborted()
  // A rare container can also resemble a common one, which then has no
  // usable tracks. Trust the module that knows it only if it finds some.
  let rare: Probe | undefined
  if (!usable(probe) || misread_container(probe!.format, extensionOf(file) ?? '')) {
    rare = await readHeader('extra', !probe)
    signal.throwIfAborted()
    // Another module that reads the container the same way adds nothing.
    if (!probe || (usable(rare) && rare?.format !== probe.format) || !usable(probe))
      probe = rare ?? probe
    if (probe && probe === rare) {
      useModule('extra', file)
      full = true
    }
  }
  if (!probe)
    throw new Error('Cannot read the media header. Check for an incomplete or unsupported file.')
  const { audio, origin, fps, format } = probe
  let { video } = probe
  const duration = media_duration(format, probe.duration, origin)
  if (!duration || (!video && !audio))
    throw ffmpeg ? new Error('Choose media with a known duration.') : new NeedsFFmpeg()
  if (video && !window.VideoFrame)
    throw new XvpError(
      'unsupported',
      'Video frames are unavailable. Try Chrome on localhost or HTTPS.',
    )
  const transport = format === 'mpegts'
  const picture =
    video && (probe.exact || packet_timestamps_usable(format, video.codec))
      ? videoConfig(video, transport)
      : undefined
  const sound = audio && audioConfig(audio, transport)
  const [nativeVideo, nativeAudio] = await Promise.all([
    forceSoftware || video?.dolby
      ? null
      : picture && window.VideoDecoder && VideoDecoder.isConfigSupported(picture).catch(() => null),
    forceSoftware
      ? null
      : sound && window.AudioDecoder && AudioDecoder.isConfigSupported(sound).catch(() => null),
  ])
  signal.throwIfAborted()
  // Keep the initial hardware video path lazy. An explicit track switch
  // would discard working audio, so verify a software-only choice first.
  const rgb =
    nativeVideo?.supported &&
    video?.srgb420 &&
    video.width * video.height <= 8 * 1024 * 1024 &&
    needsRgbConversion()
  const softwareSound = audio && !nativeAudio?.supported
  // XVP decodes some codecs by itself and needs no other module for them.
  const ownSound = !forceSoftware && !!audio && decodesSound(audio.codec)
  if (ownSound && softwareSound) prepareSound()
  const own =
    forceSoftware || full || nativeVideo?.supported
      ? undefined
      : await ownPictures(file, probe, signal, videoIndex)
  if (own) preparePictures()
  const rareSound = softwareSound && !ownSound && !bundled_audio(audio.codec)
  const checkAudio = audioIndex !== undefined && softwareSound && !ownSound && !rareSound
  let registry = full ? probe : undefined
  // No other module decodes AV2, so don't load one just to find that out.
  const av2 = video?.codec === 'av2' && !nativeVideo?.supported
  if (!full && ffmpeg) {
    if ((!nativeVideo?.supported && !own && !av2) || checkAudio) {
      registry = await probeFile(file, signal, 'decoder', audioIndex, videoIndex)
    } else if (rgb) {
      // An unavailable optional module must not block native playback.
      registry = await readHeader('decoder')
    }
  }
  signal.throwIfAborted()
  // Some files leave the shape of a sample to the stream, which only a decoder reads.
  if (video && !video.sarNum) {
    const { sarNum, sarDen } = own ?? registry?.video ?? video
    video = { ...video, sarNum, sarDen }
  }
  // After a seek, no packet may have the description again.
  if (video && own) video = { ...video, extra: own.extra }
  const geometry = video && geometryFor(video)
  // A common container can hold a track in a rare codec. Only that track
  // decodes in another module, and only if both read the file alike.
  const decodes = (track: Track, by?: Probe) =>
    !!by?.[track]?.supported && by[track].codec === probe[track]?.codec
  const extra = new Set<Track>()
  // Tracks that no module decodes. The video still plays without its sound.
  const absent = new Set<Track>()
  if (!rare) {
    const missing = (['video', 'audio'] as const).filter((track) => {
      if (!probe[track] || (track === 'video' ? nativeVideo : nativeAudio)?.supported) return
      if (track === 'video' ? own : ownSound) return
      return registry ? !decodes(track, registry) : track === 'audio' ? rareSound : av2
    })
    for (const track of missing) {
      const kind = track === 'video' && av2 ? 'av2' : 'extra'
      const header = kind === 'av2' ? await readHeader(kind) : (rare ??= await readHeader(kind))
      signal.throwIfAborted()
      if (header?.format !== format || !decodes(track, header)) {
        absent.add(track)
        continue
      }
      const index = track === 'video' ? videoIndex : audioIndex
      const [first] = track === 'video' ? probe.videoTracks : probe.audioTracks
      useModule(kind, file, track, index ?? first?.index)
      if (index === undefined) useModule(kind, file, track)
      extra.add(track)
    }
  }
  const type = probe.cover && artwork_mime(probe.cover)
  const artwork = type && probe.cover ? new Blob([probe.cover], { type }) : undefined
  const software = (track: Track) =>
    ffmpeg &&
    !!probe[track] &&
    !absent.has(track) &&
    (extra.has(track) || !registry || decodes(track, registry))
  const softwareVideo = software('video')
  const plan = new DecoderPlan(
    !!nativeVideo?.supported && !(rgb && softwareVideo && registry?.video?.srgb420),
    !!own,
    softwareVideo,
    !!nativeAudio?.supported,
    ownSound,
    software('audio'),
  )
  if (!video && plan.silent()) {
    plan.free()
    throw ffmpeg ? new Error('Unsupported audio codec: ' + audio?.codec) : new NeedsFFmpeg()
  }
  if (video && !plan.playable()) {
    plan.free()
    throw ffmpeg ? new Error('Unsupported video codec: ' + video.codec) : new NeedsFFmpeg()
  }
  return {
    tags: probe.tags,
    artwork,
    videoTracks: probe.videoTracks,
    videoIndex: videoIndex ?? probe.videoTracks[0]?.index,
    audioTracks: probe.audioTracks,
    audioIndex: audioIndex ?? probe.audioTracks[0]?.index,
    subtitles: probe.subtitles,
    chapters: probe.chapters
      .filter((c) => c.start < duration)
      .map((c) => ({ ...c, end: Math.min(duration, c.end) })),
    duration,
    origin,
    video,
    audio,
    fps,
    geometry,
    fullReader: full,
    plan,
    videoDecoder: pictureDecoder(plan, picture),
    audioDecoder: soundDecoder(plan, sound),
  }
}

const pictureDecoder = (plan: DecoderPlan, config?: VideoDecoderConfig) =>
  plan.own_video() ? 'own' : plan.software_video() ? 'software' : config

const soundDecoder = (plan: DecoderPlan, config?: AudioDecoderConfig) =>
  plan.silent() ? undefined : plan.own_audio() ? 'own' : plan.software_audio() ? 'software' : config

/** Whether a track could not go on without its decoder. */
export function lastDecoder(media: Media, track: Track) {
  if (!usesFFmpeg()) media.plan.leave_software()
  return media.plan.last(track === 'video')
}

export function nextDecoder(media: Media, track: Track): Media | undefined {
  if (!usesFFmpeg()) media.plan.leave_software()
  if (!media.plan.reject(track === 'video')) return
  if (track === 'video') return { ...media, videoDecoder: pictureDecoder(media.plan) }
  if (!media.video && media.plan.silent()) return
  return { ...media, audioDecoder: soundDecoder(media.plan) }
}

export function decoderName(media?: Media, audio = media?.audioDecoder) {
  const name = (track: Track, decoder: Media['videoDecoder'] | Media['audioDecoder']) =>
    decoder === 'own' ? 'XVP ' + track : decoder === 'software' ? 'WASM ' + track : 'WebCodecs'
  const names = new Set<string>()
  if (!media || media.video) names.add(name('video', media?.videoDecoder))
  if (audio) names.add(name('audio', audio))
  const all = [...names]
  return all.every((one) => one.startsWith('WASM')) ? 'FFmpeg · WASM' : all.join(' + ')
}
