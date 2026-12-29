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
  private readonly listeners = new Set<() => void>()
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

  // Services belong to one video angle. A replacement angle or a software
  // fallback must also retire the selections that depend on this decoder.
  listen(lost: () => void) {
    this.listeners.add(lost)
    return () => this.listeners.delete(lost)
  }

  // A seek outside the known interval can miss a line that began before
  // the key frame. Only look back when somebody is reading these captions.
  lookback(seconds: number) {
    if (!this.listeners.size || (seconds >= this.from && seconds <= this.through)) return 0
    return Math.max(0, Math.min(6, seconds))
  }

  read({ origin, subtitles }: Media, wake: () => void) {
    const generation = ++this.generation
    this.decoder.discard_pending()
    let last = -Infinity
    let first = true
    let skip = -Infinity
    const push = ({ timestamp, data }: Packet) => {
      if (generation !== this.generation || data.length > 16 << 20) return
      const time = timestamp / 1e6 - origin
      if (first) {
        first = false
        // Seeking inside the decoded interval keeps captions that started
        // before this key frame. Never apply the same commands twice.
        if (time >= this.from && time <= this.through) skip = this.through
        else {
          this.decoder.seek()
          this.revision++
          this.from = time
          this.through = -Infinity
        }
      }
      if (time <= skip) return
      this.from = Math.min(this.from, time)
      last = Math.max(last, time)
      this.decoder.push(time, data)
    }
    const advance = (timestamp: number) => {
      if (generation !== this.generation) return
      // Only decoded output is in presentation order. An earlier B picture
      // may still follow a reference picture in the packet stream.
      const time = timestamp / 1e6 - origin
      this.through = Math.max(this.through, Math.min(time, last))
      this.from = Math.max(this.from, this.through - 30)
      if (!this.decoder.advance(time)) return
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
    return { push, advance }
  }

  snapshot(id: string) {
    return this.decoder.snapshot(id)
  }

  close() {
    this.generation++
    for (const lost of this.listeners) lost()
    this.listeners.clear()
    this.decoder.free()
  }
}
