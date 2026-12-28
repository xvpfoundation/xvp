import type { Chapter } from '../sdk'
import { bufferTrack } from './buffer'
import { clock } from './clock'
import { hide, write } from './dom'
import type { Media } from './media'
import { type Picture, Pictures } from './pictures'
import type { View } from './view'
import type { Words } from './words'

type Range = { readonly start: number; readonly end: number }
type Grip = { pointer: number; x: number; y: number; from: number; speed: number; moved: boolean }

/** A finger that moves away from the timeline moves through the video in finer steps. */
const speed = (distance: number) => (distance < 70 ? 1 : distance < 140 ? 0.5 : 0.25)

/** The place in the video, what is loaded, the chapters, and a preview under the pointer. */
export class Timeline {
  readonly pictures: Pictures
  chapters: readonly Pick<Chapter, 'start' | 'title'>[] = []
  /** Where the viewer drags to. The video follows when they let go. */
  private target?: number
  private grip?: Grip
  /** The native slider answers a pointer too. Only its keys count. */
  private pointed = false
  private range?: Range
  private width = 0
  private half = 0
  private painted?: Picture
  private x = 0
  private fraction = -1
  private ranges = ''
  private due = 0

  constructor(
    private readonly view: View,
    private readonly media: Media,
    private readonly words: () => Words,
    private readonly changed: () => void,
  ) {
    const { timeline, seek, peek } = view
    this.pictures = new Pictures(media, (picture) => this.paint(picture))
    timeline.addEventListener('pointerdown', (event) => this.take(event))
    timeline.addEventListener('pointermove', (event) => this.move(event))
    timeline.addEventListener('pointerup', (event) => this.drop(event, true))
    timeline.addEventListener('pointercancel', (event) => this.drop(event, false))
    timeline.addEventListener('pointerleave', () => {
      if (!this.grip) this.leave()
    })
    seek.addEventListener('change', () => {
      if (!this.pointed) media.seek(seek.valueAsNumber)
    })
    const sizes = new ResizeObserver((entries) => {
      for (const { target, contentRect } of entries)
        if (target === timeline) this.width = contentRect.width
        else this.half = contentRect.width / 2
      if (!peek.box.hidden) this.place()
      this.fraction = -1
      this.update()
    })
    sizes.observe(timeline)
    sizes.observe(peek.box)
  }

  /** Whether the viewer uses it, so that the controls have to stay. */
  get busy() {
    return Boolean(this.grip) || !this.view.peek.box.hidden
  }
  get dragging() {
    return Boolean(this.grip)
  }
  /** What the clock shows: the place in the video, or where a drag would go. */
  get position() {
    return this.target ?? this.media.position
  }
  chapterAt(seconds: number) {
    return this.chapters.findLast((chapter) => chapter.start <= seconds + 0.001)
  }

  /** Another title is open, or its chapters are known now. */
  reset(chapters: Timeline['chapters'], board?: string) {
    this.chapters = chapters
    this.painted = undefined
    this.pictures.reset(board)
    this.release()
    this.leave()
    const { duration } = this.media
    this.view.marks.replaceChildren(
      ...chapters
        .filter(({ start }) => start > 0 && start < duration)
        .map(({ start }) => {
          const mark = document.createElement('i')
          mark.style.setProperty('--at', String(start / duration))
          return mark
        }),
    )
  }

  /** Follow the video. This can run for each picture, so only a visible change costs anything. */
  update() {
    const { view, media } = this
    const { seek } = view
    const { range } = media
    if (range?.start !== this.range?.start || range?.end !== this.range?.end) {
      this.range = range
      seek.disabled = !range
      seek.min = String(range?.start ?? 0)
      seek.max = String(range?.end ?? 1)
      this.fraction = -1
    }
    const { position } = this
    const span = range ? range.end - range.start : 0
    // The present is the end of a live stream, although the stream keeps some distance to it.
    const present = media.live && !media.late && !this.grip
    const place = span > 0 ? (position - range!.start) / span : 0
    const fraction = present ? 1 : Math.min(1, Math.max(0, place))
    // A quarter of a pixel is less than anyone can see.
    if (Math.abs(fraction - this.fraction) * this.width < 0.25 && this.fraction >= 0) return
    this.fraction = fraction
    view.played.style.transform = `translateX(${(fraction * 100 - 100).toFixed(3)}%)`
    view.rail.style.transform = `translateX(${(fraction * 100).toFixed(3)}%)`
  }

  /** The parts that change more slowly: what is loaded, and what a screen reader says. */
  updateSlowly(now = performance.now()) {
    const { media, view } = this
    const { seek, loaded } = view
    if (now < this.due) return
    this.due = now + 250
    const { range, position } = this
    if (!this.grip && range) {
      seek.valueAsNumber = position
      const text = this.describe(position)
      if (seek.getAttribute('aria-valuetext') !== text) seek.setAttribute('aria-valuetext', text)
    }
    const ranges =
      range && media.ready && media.state !== 'reconnecting'
        ? bufferTrack(media.player!.buffered, range.start, range.end)
        : 'none'
    if (ranges === this.ranges) return
    this.ranges = ranges
    loaded.style.backgroundImage = ranges
  }
  /** Show the next slow parts at once. */
  refresh() {
    this.due = 0
    this.fraction = -1
  }

  /** A time as people read it. On a live stream, how far behind it is. */
  time(seconds: number) {
    const { media } = this
    if (!media.live) return clock(seconds)
    if (!media.past(seconds)) return this.words().transport.live
    return '−' + clock((media.range?.end ?? seconds) - seconds)
  }
  private describe(seconds: number) {
    const { transport } = this.words()
    const time = this.time(seconds)
    if (this.media.live) return time === transport.live ? time : transport.fromLive(time)
    const chapter = this.chapterAt(seconds)?.title
    const text = transport.position(time, clock(this.media.duration))
    return chapter ? text + ', ' + chapter : text
  }

  private at(x: number) {
    const { left, width } = this.view.timeline.getBoundingClientRect()
    const { start, end } = this.range!
    return start + Math.min(1, Math.max(0, (x - left) / width)) * (end - start)
  }

  private take(event: PointerEvent) {
    if (event.button || this.grip || !this.range || !(this.range.end > this.range.start)) return
    const { timeline, stage } = this.view
    this.pointed = true
    timeline.setPointerCapture(event.pointerId)
    this.target = this.at(event.clientX)
    const { pointerId: pointer, clientX: x } = event
    const { top, height } = timeline.getBoundingClientRect()
    this.grip = { pointer, x, y: top + height / 2, from: this.target, speed: 1, moved: false }
    stage.classList.add('scrubbing')
    this.preview(this.target)
  }

  private move(event: PointerEvent) {
    const { grip, range } = this
    if (!range) return
    if (!grip) {
      if (event.pointerType !== 'touch') this.preview(this.at(event.clientX))
      return
    }
    if (event.pointerId !== grip.pointer) return
    const mouse = event.pointerType === 'mouse'
    const now = mouse ? 1 : speed(Math.abs(event.clientY - grip.y))
    if (now !== grip.speed)
      Object.assign(grip, { speed: now, x: event.clientX, from: this.target, moved: true })
    const across = (event.clientX - grip.x) / this.width
    const target = grip.moved
      ? grip.from + across * grip.speed * (range.end - range.start)
      : this.at(event.clientX)
    this.target = Math.min(range.end, Math.max(range.start, target))
    this.preview(this.target)
  }

  private drop(event: PointerEvent, chosen: boolean) {
    if (event.pointerId !== this.grip?.pointer) return
    const { target } = this
    this.release()
    // The native slider reports its own idea of the place right after this.
    setTimeout(() => (this.pointed = false), 50)
    if (chosen && target !== undefined) this.media.seek(target)
    if (event.pointerType === 'touch' || !this.view.timeline.matches(':hover')) this.leave()
    this.changed()
  }
  private release() {
    this.grip = this.target = undefined
    this.view.stage.classList.remove('scrubbing')
  }

  private preview(seconds: number) {
    const { peek } = this.view
    const { start, end } = this.range!
    this.x = ((seconds - start) / (end - start)) * this.width
    write(peek.time, this.time(seconds))
    write(peek.title, this.media.live ? '' : (this.chapterAt(seconds)?.title ?? ''))
    const picture = this.pictures.at(seconds)
    if (picture) this.paint(picture)
    else if (!this.pictures.available || this.pictures.none) hide(peek.canvas, true)
    hide(peek.box, false)
    this.place()
    this.changed()
  }
  /** Keep the whole preview inside the player. */
  private place() {
    const x = Math.min(this.width - this.half, Math.max(this.half, this.x)) - this.half
    this.view.peek.box.style.transform = `translateX(${x.toFixed(1)}px)`
  }
  private paint(picture: Picture) {
    const { canvas } = this.view.peek
    if (picture !== this.painted) {
      const { image, x, y, width, height } = picture
      if (canvas.width !== width) canvas.width = width
      if (canvas.height !== height) canvas.height = height
      const context = canvas.getContext('2d')!
      context.globalCompositeOperation = 'copy'
      context.drawImage(image, x, y, width, height, 0, 0, width, height)
      this.painted = picture
    }
    hide(canvas, false)
  }
  private leave() {
    this.pictures.forget()
    hide(this.view.peek.box, true)
  }
}
