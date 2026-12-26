import { mediaSource } from './media-source'
import type { AudioOutputQuery, DecodeHints, VideoOutputQuery, VideoOutputReport } from './sdk'

function media(feature: string, value: string, baseline: string): boolean | undefined {
  if (typeof matchMedia !== 'function') return
  const matches = (target: string) => matchMedia('(' + feature + ': ' + target + ')').matches
  if (matches(value)) return true
  return matches(baseline) ? false : undefined
}

function planes(prefix: '' | 'video-') {
  return {
    highDynamicRange: media(prefix + 'dynamic-range', 'high', 'standard'),
    p3: media(prefix + 'color-gamut', 'p3', 'srgb'),
    rec2020: media(prefix + 'color-gamut', 'rec2020', 'srgb'),
  }
}

type Route = 'file' | 'media-source'

function mp4(kind: 'video' | 'audio', codec: string, type: Route) {
  if (
    typeof codec !== 'string' ||
    !/^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$/.test(codec) ||
    !['file', 'media-source'].includes(type)
  )
    throw new TypeError('Expected one MP4 codec and a file or media-source route.')
  return kind + '/mp4; codecs="' + codec + '"'
}

function positive(value: number) {
  return Number.isSafeInteger(value) && value > 0 && value <= 0xffffffff
}

export async function inspectAudio(
  query: AudioOutputQuery,
  signal?: AbortSignal,
): Promise<DecodeHints> {
  signal?.throwIfAborted()
  const { codec, channels, bitrate, sampleRate, spatialRendering, type = 'file' } = query
  const contentType = mp4('audio', codec, type)
  if (
    !positive(bitrate) ||
    !positive(sampleRate) ||
    (channels !== undefined && (!positive(channels) || channels > 255))
  )
    throw new RangeError('Invalid audio bitrate, sample rate or channel count.')
  if (spatialRendering !== undefined && typeof spatialRendering !== 'boolean')
    throw new TypeError('Invalid spatial rendering preference.')
  return predict(
    {
      type,
      audio: {
        contentType,
        bitrate,
        samplerate: sampleRate,
        channels: channels?.toString(),
        spatialRendering,
      },
    },
    {},
    signal,
  )
}

export async function inspectVideo(
  query: VideoOutputQuery,
  signal?: AbortSignal,
): Promise<VideoOutputReport> {
  signal?.throwIfAborted()
  const {
    codec,
    width,
    height,
    bitrate,
    framerate,
    transferFunction,
    hdrMetadataType,
    colorGamut,
    type = 'file',
  } = query
  const contentType = mp4('video', codec, type)
  if (
    ![width, height, bitrate].every(positive) ||
    !Number.isFinite(framerate) ||
    framerate <= 0 ||
    framerate > 1000
  )
    throw new RangeError('Invalid video dimensions, bitrate or frame rate.')
  if (
    (transferFunction !== undefined && !['pq', 'hlg', 'srgb'].includes(transferFunction)) ||
    (colorGamut !== undefined && !['srgb', 'p3', 'rec2020'].includes(colorGamut)) ||
    (hdrMetadataType !== undefined &&
      !['smpteSt2086', 'smpteSt2094-10', 'smpteSt2094-40'].includes(hdrMetadataType))
  )
    throw new TypeError('Invalid video color or metadata preference.')
  return predict(
    {
      type,
      video: {
        contentType,
        width,
        height,
        bitrate,
        framerate,
        transferFunction,
        hdrMetadataType,
        colorGamut,
      },
    },
    { graphics: planes(''), video: planes('video-') },
    signal,
  )
}

// Keep a slot for a pending native prediction even if the caller goes away.
// There is no API for cancelling the native operation.
let pending = 0
async function predict<T extends object>(
  config: MediaDecodingConfiguration,
  extras: T,
  signal?: AbortSignal,
): Promise<T & DecodeHints> {
  const contentType = (config.audio ?? config.video!).contentType
  const result = {
    ...extras,
    container:
      config.type === 'file'
        ? Boolean(document.createElement(config.audio ? 'audio' : 'video').canPlayType(contentType))
        : mediaSource()?.isTypeSupported(contentType),
  }
  signal?.throwIfAborted()
  if (!navigator.mediaCapabilities?.decodingInfo) return result
  if (pending >= 4) throw new DOMException('Too many pending output queries.', 'QuotaExceededError')
  let cleanup: (() => void) | undefined
  const request = new Promise<T & DecodeHints>((resolve, reject) => {
    const cancel = () => reject(signal?.reason)
    signal?.addEventListener('abort', cancel, { once: true })
    const timer = setTimeout(() => resolve(result), 3000)
    cleanup = () => {
      clearTimeout(timer)
      signal?.removeEventListener('abort', cancel)
    }
    async function requestHints() {
      try {
        const { supported, smooth, powerEfficient } =
          await navigator.mediaCapabilities.decodingInfo(config)
        resolve({ ...result, prediction: { supported, smooth, powerEfficient } })
      } catch {
        resolve(result)
      } finally {
        pending--
      }
    }
    pending++
    void requestHints()
  })
  return request.finally(() => cleanup?.())
}
