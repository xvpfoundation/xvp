import { FileCaptions } from '../generated/xvp.js'
import type { Packet } from './codecs'
import type { Media } from './media'

type History = (from: number) => ReadableStream<Packet>

/** One decoder shared by every service carried in the same picture track. */
export class FileServices {
  private readonly decoder: FileCaptions
  private from = Infinity
  private through = -Infinity
  private generation = 0
  private scanning = false
  private deferred?: () => void
  private readonly listeners = new Set<() => void>()
  revision = 0

  constructor(video: NonNullable<Media['video']>) {
    this.decoder = new FileCaptions(video.codec, video.extra ?? [])
  }

  static watch(media: Media, wake: () => void, history?: History) {
    const { video } = media
    if (
      !video ||
      !['h264', 'avc1', 'avc3', 'hevc', 'hvc1', 'hev1', 'mpeg2video'].includes(video.codec)
    )
      return
    const services = (media.services ??= new FileServices(video))
    return services.read(media, wake, history)
  }

  // Services belong to one video angle. A replacement angle or a software
  // fallback must also retire the selections that depend on this decoder.
  listen(lost: () => void) {
    this.listeners.add(lost)
    this.deferred?.()
    return () => this.listeners.delete(lost)
  }

  // A seek outside the known interval can miss a line that began before
  // the key frame. Only look back when somebody is reading these captions.
  lookback(seconds: number) {
    if (!this.listeners.size || (seconds >= this.from && seconds <= this.through)) return 0
    return Math.max(0, Math.min(6, seconds))
  }

  read({ origin, subtitles }: Media, wake: () => void, history?: History) {
    const generation = ++this.generation
    if (this.scanning || this.deferred) {
      this.deferred = undefined
      this.scanning = false
      this.through = -Infinity
    }
    this.decoder.discard_pending()
    let clock = -Infinity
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
          this.revision++
          const recover = history && this.listeners.size && time > 0
          if (recover && time > this.through && this.through >= 0) skip = this.through
          else {
            this.decoder.seek()
            this.from = time
            this.through = -Infinity
          }
          if (recover) void scan(history, time)
          else if (history && time > 0) defer(history, time)
        }
      }
      if (time <= skip) return
      this.from = Math.min(this.from, time)
      last = Math.max(last, time)
      this.decoder.push(time, data)
    }
    const advance = (timestamp: number, recovered = false) => {
      if (generation !== this.generation) return
      clock = timestamp
      if (this.scanning) return
      // Only decoded output is in presentation order. An earlier B picture
      // may still follow a reference picture in the packet stream.
      const time = timestamp / 1e6 - origin
      this.through = Math.max(this.through, Math.min(time, last))
      this.from = Math.max(this.from, this.through - 30)
      if (!this.decoder.advance(time) && !recovered) return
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
    // Commands read after an unwatched seek can still reveal new services.
    // On selection, replay through the last shown picture. Keep the unshown
    // packets from the active reader in the decoder's queue.
    const defer = (source: History, start: number) => {
      this.deferred = () => {
        this.deferred = undefined
        this.revision++
        const shown = this.through
        this.decoder.skip_gap(shown)
        this.through = skip = -Infinity
        void scan(source, Math.max(start, shown), shown >= start)
      }
    }
    // Playback continues at the target while a second reader looks for
    // earlier commands. Never retain or decode those compressed pictures.
    const scan = async (source: History, until: number, inclusive = false) => {
      this.scanning = true
      let reader: ReadableStreamDefaultReader<Packet> | undefined
      try {
        reader = source(origin + Math.max(0, skip)).getReader()
        let previousKey = -Infinity
        let reached = false
        for (;;) {
          const { value, done } = await reader.read()
          if (generation !== this.generation) return
          if (done && reached) break
          if (done || !this.listeners.size) throw new Error('Unfinished caption scan.')
          const time = value.timestamp / 1e6 - origin
          if (time >= until) reached = true
          if (time > until || (time === until && !inclusive)) {
            if (value.key) break
            continue
          }
          if (time <= skip || value.data.length > 16 << 20) continue
          if (value.key) {
            // Bound queued data without committing an open GOP's B frames early.
            this.decoder.advance(previousKey)
            previousKey = time
          }
          this.from = Math.min(this.from, time)
          this.decoder.push(time, value.data)
        }
      } catch {
        if (generation !== this.generation) return
        this.decoder.skip_gap(until)
        this.from = until
        if (!this.listeners.size) defer(source, until)
      } finally {
        void reader?.cancel().catch(() => {})
      }
      this.scanning = false
      advance(clock, true)
    }
    return { push, advance }
  }

  snapshot(id: string) {
    if (this.scanning) return
    return this.decoder.snapshot(id)
  }

  close() {
    this.generation++
    this.deferred = undefined
    for (const lost of this.listeners) lost()
    this.listeners.clear()
    this.decoder.free()
  }
}
