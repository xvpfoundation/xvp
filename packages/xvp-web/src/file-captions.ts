import { FileCaptions } from '../generated/xvp.js'
import type { Packet } from './codecs'
import type { Media } from './media'

/** One decoder shared by every service carried in the same picture track.
 * Inspect only the packets that are already on their way to WebCodecs. */
export class FileServices {
  private readonly decoder: FileCaptions
  private from = Infinity
  private through = -Infinity
  private generation = 0
  revision = 0

  constructor(video: NonNullable<Media['video']>) {
    this.decoder = new FileCaptions(video.codec, video.extra ?? [])
  }

  static watch(media: Media, wake: () => void) {
    const { video } = media
    if (
      !video ||
      !['h264', 'avc1', 'avc3', 'hevc', 'hvc1', 'hev1', 'mpeg2video'].includes(video.codec)
    )
      return
    const services = (media.services ??= new FileServices(video))
    return services.read(media, wake)
  }

  read({ origin, subtitles }: Media, wake: () => void) {
    const generation = ++this.generation
    let first = true
    let skip = -Infinity
    return ({ timestamp, data }: Packet) => {
      if (generation !== this.generation || data.length > 16 << 20) return
      const time = timestamp / 1e6 - origin
      if (first) {
        first = false
        // Seeking inside the decoded interval keeps captions that started
        // before this key frame. Never apply the same commands twice.
        if (time >= this.from && time <= this.through) skip = this.through
        else {
          // A short forward seek can jump to the next key frame before
          // video read-ahead reaches it. Keep a still-visible screen then.
          if (time < this.from || time > this.through + 2) this.decoder.seek()
          this.revision++
          this.from = this.through = time
        }
      }
      if (time <= skip) return
      this.through = Math.max(this.through, time)
      this.from = Math.max(this.from, this.through - 30)
      if (!this.decoder.push(time, data)) return
      for (const id of this.decoder.services()) {
        if (subtitles.some((track) => track.instreamId === id)) continue
        const index = subtitles.reduce((next, track) => Math.max(next, track.index + 1), 0)
        subtitles.push({
          index,
          instreamId: id,
          label: id,
          language: '',
          codec: id.startsWith('CC') ? 'cea608' : 'cea708',
          forced: false,
          description: false,
        })
      }
      this.revision++
      wake()
    }
  }

  snapshot(id: string) {
    return this.decoder.snapshot(id)
  }

  close() {
    this.generation++
    this.decoder.free()
  }
}
