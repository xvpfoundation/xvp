import type { FileInfo, PlaybackSource, SoundAnalyser } from '../sdk'
import { address, hide } from './dom'
import type { Media } from './media'
import type { View } from './view'

const BARS = 96
const BINS = 1024

/** A song has no picture. Its cover, its name and the sound itself take that place. */
export class Song {
  title = ''
  artist = ''
  album = ''
  cover?: Blob
  private request = new AbortController()
  private analyser?: SoundAnalyser
  private readonly levels = new Uint8Array(BINS)
  private readonly still = matchMedia('(prefers-reduced-motion: reduce)')
  private drawn = ''
  private due = 0

  constructor(
    private readonly view: View,
    private readonly media: Media,
    private readonly changed: () => void,
  ) {}

  /** Another title has its turn. */
  reset() {
    this.request.abort()
    this.request = new AbortController()
    this.title = this.artist = this.album = ''
    this.cover = undefined
    this.dress()
  }

  /** Read the tags and the cover, which opening a file does not always do. */
  async read() {
    const { media } = this
    const { signal } = this.request
    const { player, now, source, audioOnly } = media
    if (!player || !source || !audioOnly || now!.reader) return
    let details: Pick<FileInfo, 'tags' | 'artwork'> = player.info ?? {}
    try {
      if (!details.tags || !details.artwork)
        details = await player.probe(
          source.source as PlaybackSource,
          signal,
          source.options?.requests,
        )
    } catch {
      // It plays all the same, under the name that the page gave it.
    }
    if (signal.aborted) return
    const { tags, artwork } = details
    this.title = tags?.title ?? ''
    this.artist = tags?.artist ?? ''
    this.album = tags?.album ?? ''
    this.cover = artwork
    this.dress()
    this.changed()
  }

  /** What a radio station says it plays. It sends an empty name after a piece. */
  station() {
    const { player, live, position } = this.media
    if (!live) return ''
    const events = player!.metadataBetween(0, position + 0.001)
    return events.findLast(({ scheme }) => scheme === 'icy')?.title ?? ''
  }

  /** Show it, or make room for a picture. */
  show(on: boolean) {
    hide(this.view.song.stage, !on)
    if (on === Boolean(this.analyser)) return
    if (on) {
      this.analyser = this.media.player!.sound.openAnalyser({ fftSize: BINS * 2 })
      this.levels.fill(0)
      this.paint()
    } else this.close()
  }
  close() {
    this.request.abort()
    this.analyser?.close()
    this.analyser = undefined
    URL.revokeObjectURL(this.drawn)
  }

  tick(now = performance.now()) {
    if (!this.analyser || this.still.matches || now < this.due) return
    this.due = now + 1000 / 30
    this.analyser.node.getByteFrequencyData(this.levels)
    this.paint()
  }

  private paint() {
    const { canvas } = this.view.song
    const { width, height } = canvas
    const context = canvas.getContext('2d')!
    context.clearRect(0, 0, width, height)
    context.fillStyle = getComputedStyle(canvas).color
    context.beginPath()
    // Low notes get as much room as high ones. Each bar shows the loudest of its range.
    let low = 1
    for (let i = 0; i < BARS; i++) {
      const high = Math.ceil(BINS ** ((i + 1) / BARS))
      let peak = this.levels[low] ?? 0
      for (let bin = low + 1; bin < high; bin++) peak = Math.max(peak, this.levels[bin]!)
      low = high
      const size = 6 + (height - 6) * (peak / 255) ** 2
      const pitch = width / BARS
      context.roundRect(i * pitch, (height - size) / 2, pitch * 0.6, size, 4)
    }
    context.fill()
  }

  /** Show the cover, or the poster of the page. */
  private dress() {
    const { cover } = this.view.song
    const art = this.cover ?? this.media.item?.poster
    URL.revokeObjectURL(this.drawn)
    this.drawn = !art ? '' : address(art) ? String(art) : URL.createObjectURL(art)
    hide(cover, true)
    if (!this.drawn) return cover.removeAttribute('src')
    const { drawn } = this
    cover.src = drawn
    cover.decode().then(
      () => hide(cover, drawn !== this.drawn),
      () => {},
    )
  }
}
