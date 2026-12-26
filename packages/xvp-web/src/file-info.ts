import { track_label } from '../generated/xvp.js'
import { decoderName, type Media } from './media'
import type { FileInfo } from './sdk'

/** What an application may know about an open or probed file. */
export function fileInfo(media: Media): FileInfo {
  const { video, audio } = media
  const heard = media.audioDecoder && audio
  return {
    duration: media.duration,
    audioOnly: !video,
    width: video?.width ?? 0,
    height: video?.height ?? 0,
    fps: media.fps,
    codec: video?.codec ?? audio!.codec,
    decoder: decoderName(media),
    sampleRate: heard ? heard.rate : undefined,
    channels: heard ? heard.channels : undefined,
    tags: media.tags,
    artwork: media.artwork,
    video: media.videoTracks,
    audio: media.audioTracks,
    subtitles: media.subtitles,
    chapters: media.chapters,
  }
}

/** One line about the format, for people. */
export function formatLine({ video, audio, fps }: Media) {
  if (video) return track_label(video.width, video.height, fps, video.codec, audio?.codec)
  if (!audio) return ''
  return `${audio.codec.toUpperCase()} · ${audio.rate / 1000} kHz · ${audio.channels} ch`
}
