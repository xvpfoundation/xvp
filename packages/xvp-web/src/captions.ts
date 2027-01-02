import { CaptionFonts } from './caption-fonts'
import {
  BitmapCaptions,
  bitmapCodec,
  DiscPictures,
  ImscPictures,
  type ImscRegion,
} from './bitmap-captions'
import { decorations, fitCues, renderCues } from './caption-layout'
import { CaptionTimeline, DiscCaptions, FileCaptions } from '../generated/xvp.js'
import { NeedsFFmpeg } from './codecs'
import { textPackets } from './file'
import type { TextMenu, TextReader } from './text-menu'
import type { Player } from './player'
import type { CaptionCue, CaptionStyle, SubtitleTrack } from './sdk'

/** Text stays outside the picture surface so it can also be read by assistive
 * technology. A sidecar can accompany an embedded track for bilingual viewing. */
export class Captions {
  readonly overlay = document.createElement('div')
  private announcements?: HTMLDivElement
  private external?: CaptionTimeline
  private language?: string
  private disc?: DiscPictures
  private embedded?: CaptionTimeline
  private bitmaps?: BitmapCaptions
  private imsc?: ImscPictures
  private images?: ImscRegion[]
  private imageFile = false
  private fonts = new CaptionFonts()
  private authored = false
  private animated = false
  private embeddedFonts = false
  private secondTop?: number
  private relayout = false
  private video?: HTMLVideoElement
  private imageKey = ''
  private prior?: CaptionTimeline
  private other?: Captions
  private track?: SubtitleTrack
  private reader?: TextReader
  private reconnect?: SubtitleTrack
  private lastChecked?: SubtitleTrack
  private segment?: CaptionTimeline
  private fileRevision = -1
  private unlisten?: () => void
  private request?: AbortController
  private resume?: () => void
  private watermark = 0
  private reverseFrom?: number
  private time = 0
  private offset = 0
  private dirty = false
  private layout?: ReturnType<typeof renderCues>
  private cues: CaptionCue[] = []
  error = ''

  constructor(
    private readonly files: Player,
    private readonly wake: () => void,
    private readonly menu: () => TextMenu | undefined = () => undefined,
    private readonly destination?: HTMLElement,
    // Both languages paint in one overlay. An alias lives only as long as its cue.
    private readonly aliases = new WeakMap<CaptionCue, string>(),
  ) {
    this.overlay.dataset.xvpCaptions = ''
    // Keep distinct dialogue boxes separated even when the browser
    // rounds adjacent fractional edges in opposite directions.
    this.overlay.style.cssText =
      'position:absolute;inset:0;pointer-events:none;overflow:hidden;isolation:isolate;display:flex;flex-direction:column;row-gap:1px;justify-content:end;align-items:center;padding-top:var(--xvp-caption-top-inset,0px);padding-bottom:max(var(--xvp-caption-inset,6%),var(--xvp-bitmap-inset,0px));text-align:center;white-space:pre-line;overflow-wrap:anywhere;line-height:1.35'
    this.style({})
  }

  style(options: CaptionStyle) {
    const {
      font = 'sans-serif',
      size = 22,
      color = 'white',
      background = 'rgba(0,0,0,.8)',
      announce = false,
      hidden = false,
      secondTop,
    } = options
    if (typeof size === 'string') {
      if (!CSS.supports('font-size', size)) throw new RangeError('Unknown caption size.')
    } else if (!Number.isFinite(size) || size < 8 || size > 120)
      throw new RangeError('Caption size must be 8–120 pixels.')
    if (secondTop !== undefined && (!Number.isFinite(secondTop) || secondTop < 0 || secondTop > 1))
      throw new RangeError('Second subtitle position must be 0–1.')
    this.overlay.style.fontFamily = font
    this.overlay.style.fontSize = typeof size === 'string' ? size : size + 'px'
    this.overlay.style.color = color
    this.overlay.style.setProperty('--caption-color', options.color ?? null)
    this.overlay.style.textShadow =
      options.edge === 'outline'
        ? '-.06em 0 #000, .06em 0 #000, 0 -.06em #000, 0 .06em #000, 0 0 .12em #000'
        : options.edge === 'shadow'
          ? '.08em .08em .12em #000'
          : 'none'
    this.overlay.dataset.edge = options.edge ?? 'off'
    this.overlay.style.setProperty('--caption-background', background)
    this.overlay.style.setProperty(
      '--caption-outlined-background',
      options.background ?? 'transparent',
    )
    const switching = Boolean(this.announcements) !== announce
    if (switching) {
      this.overlay.setAttribute('aria-live', 'off')
      if (announce) {
        this.announcements = this.overlay.appendChild(document.createElement('div'))
        this.announcements.dataset.xvpAnnouncements = ''
        this.announcements.style.cssText =
          'position:absolute;inline-size:1px;block-size:1px;overflow:hidden;clip-path:inset(50%)'
      } else {
        this.announcements?.remove()
        this.announcements = undefined
      }
      for (const child of this.overlay.children) {
        if (child === this.announcements) continue
        if (announce && !child.hasAttribute('aria-hidden')) {
          child.setAttribute('aria-hidden', 'true')
          child.setAttribute('data-xvp-visual', '')
        } else if (!announce && child.hasAttribute('data-xvp-visual')) {
          child.removeAttribute('aria-hidden')
          child.removeAttribute('data-xvp-visual')
        }
      }
    }
    this.overlay.setAttribute('aria-live', announce ? 'polite' : 'off')
    this.overlay.setAttribute('aria-relevant', 'additions')
    this.overlay.style.display = hidden && !announce ? 'none' : 'flex'
    this.overlay.style.clipPath = hidden && announce ? 'inset(50%)' : ''
    if (switching) this.updateAnnouncements()
    const authored = options.authored === true
    const fonts = authored && options.embeddedFonts === true
    const restyled = this.authored !== authored || this.embeddedFonts !== fonts
    const moved = this.secondTop !== secondTop
    const hadTop = this.secondTop !== undefined
    const hasSecond = this.cues.some((cue) => cue.secondary)
    this.secondTop = secondTop
    const place = () =>
      hadTop && secondTop !== undefined && this.layout
        ? this.layout.place(secondTop)
        : this.render()
    if (!restyled) {
      if ((moved || secondTop !== undefined) && hasSecond) {
        place()
        this.wake()
      }
      return
    }
    this.other?.style({ authored, embeddedFonts: fonts })
    this.authored = authored
    const reload =
      !this.embeddedFonts && fonts && this.track && ['ass', 'ssa'].includes(this.track.codec)
    this.embeddedFonts = fonts
    if (!fonts) this.fonts.clear()
    if (reload) this.restart(this.time + this.offset)
    this.dirty = true
    if (moved) this.relayout = true
    // Remove an opted-out alias from both the DOM and active cue snapshot
    // before returning. The script itself is independent of the font data.
    if (!fonts && !this.reader) this.update(this.time + this.offset, this.video)
    else if (moved && hasSecond) place()
    this.wake()
  }

  private updateAnnouncements() {
    const target = this.announcements
    if (!target) return
    const pending = new Map<string, CaptionCue>()
    for (const cue of this.cues)
      if (!cue.secondary && cue.text.trim()) pending.set((cue.language ?? '') + ' ' + cue.text, cue)
    for (const node of Array.from(target.children))
      if (!pending.delete((node.getAttribute('lang') ?? '') + ' ' + node.textContent)) node.remove()
    for (const { text, language } of pending.values()) {
      const phrase = document.createElement('div')
      phrase.dir = 'auto'
      if (language) phrase.lang = language
      phrase.textContent = text
      target.append(phrase)
    }
  }

  get active() {
    return this.cues
  }
  /** Where the texts change next, as of the last update. */
  get next(): number {
    const texts = [this.external, this.segment].map((timeline) => timeline?.next() ?? Infinity)
    const next = Math.min(...texts, this.disc?.next ?? Infinity, this.reader?.next ?? Infinity)
    return Math.min(
      next + this.offset,
      this.other?.next ?? Infinity,
      this.animated ? this.time + this.offset + 1 / 60 : Infinity,
    )
  }
  get selected() {
    return this.track?.index ?? null
  }
  get second() {
    return this.other?.selected ?? null
  }
  get hasStyles(): boolean {
    return !!(this.external?.has_styles() || this.embedded?.has_styles() || this.other?.hasStyles)
  }
  get canLoadSecond() {
    return this.track ? !this.external && !this.disc : !!(this.external || this.disc)
  }
  get availableSecond() {
    if (!this.canLoadSecond) return []
    return this.tracks.filter((track) => track.index !== this.selected)
  }
  get subtitleError() {
    return this.error || this.other?.error || ''
  }

  selectSecond(index: number | null, position: number) {
    if (index === null) {
      if (this.other) this.replaceSecond()
      return
    }
    if (index === this.second) return
    if (!this.availableSecond.some((track) => track.index === index))
      throw new RangeError('Choose a different subtitle track from this film.')
    // Closing a stream reader also cancels the rendition in the engine.
    // Reuse the slot so the old one closes before the next one opens.
    if (this.other?.track) return this.other.select(index, position)
    const next = this.secondTrack()
    next.select(index, position)
    this.replaceSecond(next)
  }

  loadSecond(document: string | Uint8Array, language?: string) {
    if (!this.canLoadSecond) throw new RangeError('Choose a subtitle first.')
    const next = this.secondTrack()
    next.load(document, language)
    this.replaceSecond(next)
  }

  private secondTrack() {
    const next = new Captions(this.files, this.wake, this.menu, this.overlay, this.aliases)
    next.offset = this.offset
    next.authored = this.authored
    next.embeddedFonts = this.embeddedFonts
    return next
  }

  private replaceSecond(next?: Captions) {
    this.other?.reset()
    this.other = next
    this.dirty = true
    this.wake()
  }

  private get secondary() {
    return !!this.destination
  }
  get hasPictures(): boolean {
    return Boolean(
      this.bitmaps || this.disc || this.imageFile || this.images || this.other?.hasPictures,
    )
  }
  get tracks(): readonly SubtitleTrack[] {
    return this.menu()?.tracks ?? this.files.media?.subtitles ?? []
  }

  load(text: string | Uint8Array | null, language?: string) {
    let next: CaptionTimeline | undefined
    let disc: DiscPictures | undefined
    if (text instanceof Uint8Array) {
      if (text.byteLength > 32 << 20) throw new RangeError('Blu-ray subtitles exceed 32 MiB.')
      const track = DiscCaptions.parse(text)
      if (!track) throw new Error('XVP cannot read these Blu-ray subtitles.')
      disc = new DiscPictures(track, this.secondary)
    } else if (text !== null) {
      if (text.length > 2 * 1024 * 1024) throw new RangeError('Subtitles exceed 2 MiB.')
      // Some old formats count frames of the video.
      next = CaptionTimeline.for_media(
        text,
        this.files.media?.fps || undefined,
        this.files.duration,
      )
      if (!next)
        throw new Error(
          'XVP cannot read this as SRT, WebVTT, ASS, TTML or another subtitle format.',
        )
    }
    if (text !== null || !this.track) this.selectSecond(null, 0)
    this.external?.free()
    this.disc?.close()
    this.external = next
    this.imageFile = next?.has_pictures() ?? false
    this.language = captionLanguage(language)
    this.disc = disc
    this.dirty = true
    this.wake()
  }

  delay(seconds: number, position: number) {
    if (!Number.isFinite(seconds) || Math.abs(seconds) > 600)
      throw new RangeError('Subtitle delay must be within ten minutes.')
    if (this.other) {
      this.other.offset = seconds
      this.other.reader?.delay(seconds)
      this.other.dirty = true
    }
    this.offset = seconds
    this.reader?.delay(seconds)
    this.dirty = true
    this.seek(position)
    this.wake()
  }

  select(index: number | null, position: number) {
    const track = this.tracks.find((t) => t.index === index)
    if (index !== null && !track) throw new RangeError('Unknown subtitle track.')
    if (index === null || index === this.second || this.external || this.disc)
      this.selectSecond(null, position)
    if (this.track !== track) this.fonts.clear()
    this.track = track
    this.restart(position)
    this.wake()
  }

  seek(position: number) {
    this.other?.seek(position)
    // A reader follows the playhead by itself.
    if (this.track && !this.reader) this.restart(position)
  }

  private stop(reason?: DOMException) {
    this.reconnect = undefined
    this.lastChecked = undefined
    this.reader?.close()
    this.reader = undefined
    this.segment = undefined
    this.fileRevision = -1
    this.unlisten?.()
    this.unlisten = undefined
    this.request?.abort(reason)
    this.request = undefined
    this.resume?.()
    this.resume = undefined
    this.bitmaps?.close()
    this.bitmaps = undefined
    this.prior?.free()
    this.prior = undefined
    this.embedded?.free()
    this.embedded = undefined
    this.reverseFrom = undefined
    this.dirty = true
    this.error = ''
  }

  private restart(position: number, continuous = false) {
    // When the same track changes direction, retain its timed cues until
    // the replacement reader reaches the playhead. Never reuse them across
    // a source, track or explicit position change.
    const prior = continuous ? (this.prior ?? this.embedded) : undefined
    if (prior === this.prior) this.prior = undefined
    if (prior === this.embedded) this.embedded = undefined
    this.stop()
    const { source, media } = this.files
    const track = this.track
    const menu = this.menu()
    if (!track || !source || !media || menu || track.instreamId) prior?.free()
    if (track && menu) {
      this.time = position - this.offset
      this.reader = menu.open(track.index, this.offset, this.secondary)
      return
    }
    if (track?.instreamId)
      this.unlisten = media?.services?.listen(() => this.select(null, position))
    if (!track || !source || !media || track.instreamId) return
    this.time = position - this.offset
    this.prior = prior
    const caughtUp = () => {
      if (!this.prior || signal.aborted) return
      this.prior.free()
      this.prior = undefined
      this.dirty = true
      this.wake()
    }
    const { signal } = (this.request = new AbortController())
    // A forward decoder must read earlier cues before the first backward
    // step. Keep a bounded lookbehind instead of reopening it every frame.
    this.reverseFrom = this.files.reversing ? this.time - 10 : undefined
    let timeline = (this.embedded = CaptionTimeline.embedded())
    let closed: FileCaptions | undefined
    let changed = false
    const publish = (until: number) => {
      if (!closed) return
      changed = closed.advance(until) || changed
      if (!changed || until < (this.reverseFrom ?? this.time)) return
      changed = false
      timeline.free()
      this.embedded = timeline = closed.snapshot('CC1')!
      this.wake()
    }
    const bitmaps = bitmapCodec(track.codec)
      ? (this.bitmaps = new BitmapCaptions(this.secondary))
      : undefined
    const reader = textPackets(
      source,
      signal,
      track.index,
      // CC1 commands can leave a screen up across arbitrarily long padding.
      track.codec === 'eia_608' ? 0 : Math.max(0, (this.reverseFrom ?? this.time) - 15),
      media.fullReader || Boolean(bitmaps),
      this.embeddedFonts && !this.fonts.requested,
      track.codec === 'dvb_teletext',
    )
    const read = async () => {
      try {
        while (!signal.aborted) {
          const { value, done } = await reader.read()
          if (signal.aborted) return
          if (done) {
            publish(Infinity)
            return caughtUp()
          }
          const { start, duration, data } = value
          if (value.fonts) {
            timeline.script_header(data)
            if (this.embeddedFonts)
              this.fonts.load(value.fonts, () => {
                this.dirty = true
                this.wake()
              })
          } else if (value.bitmap && bitmaps) {
            bitmaps.push(value, (this.reverseFrom ?? this.time) - 1)
            this.wake()
          } else if (data.length && track.codec === 'eia_608') {
            closed ??= new FileCaptions(value.cdat ? 'c608' : 'a53_608', [])
            closed.push(start, data)
            publish(start + duration)
          } else if (duration > 0) {
            if (
              start + duration > (this.reverseFrom ?? this.time) &&
              timeline.push(start, duration, track.codec, data, value.lines ?? 0)
            )
              this.wake()
          } else {
            if (
              data.length &&
              data.length <= 65535 &&
              track.codec === 'dvb_teletext' &&
              timeline.push(start, 0, track.codec, data, 0)
            )
              this.wake()
            publish(start)
            timeline.discard_before((this.reverseFrom ?? this.time) - 1)
            this.watermark = start
            if (start > this.time + 0.5) caughtUp()
            if (start > this.time + 6)
              await new Promise<void>((resolve) => {
                this.resume = resolve
              })
          }
        }
      } catch (error) {
        if (!signal.aborted) {
          caughtUp()
          this.error =
            error instanceof NeedsFFmpeg ? error.message : 'Could not read the subtitle track.'
          this.wake()
        }
      } finally {
        closed?.free()
        await reader.cancel().catch(() => {})
      }
    }
    void read()
  }

  update(position: number, video?: HTMLVideoElement) {
    const { secondary, destination = this.overlay } = this
    if (!secondary) this.video = video
    if (this.other) {
      const { active, images } = this.other
      this.other.update(position, video)
      if (active !== this.other.active || images !== this.other.images) this.dirty = true
    }
    if (this.layout) fitCues(this.layout.plane, video ?? this.files.canvas)
    if (this.reader?.signal.aborted) {
      this.stop()
      this.reconnect = this.track
      this.track = undefined
    }
    const menu = this.reconnect && this.menu()
    if (this.reconnect && menu?.ready && menu.tracks.at(-1) !== this.lastChecked) {
      // Tracks are append-only for each connection. A live MPD can publish
      // the selected language later, or move it to a different index.
      this.lastChecked = menu.tracks.at(-1)
      const old = this.reconnect
      this.track = menu.tracks.find(
        (t) =>
          t.label === old.label &&
          t.language.toLowerCase() === old.language.toLowerCase() &&
          t.codec === old.codec &&
          t.instreamId === old.instreamId &&
          t.forced === old.forced &&
          t.machineGenerated === old.machineGenerated &&
          t.translation === old.translation,
      )
      if (this.track) this.restart(position)
    }
    const services = this.files.media?.services
    if (
      this.track?.instreamId &&
      !this.reader &&
      services &&
      this.fileRevision !== services.revision
    ) {
      this.fileRevision = services.revision
      this.embedded?.free()
      this.embedded = services.snapshot(this.track.instreamId)
      this.dirty = true
    }
    if (!this.dirty && !this.external && !this.disc && !this.embedded && !this.reader) return
    if (this.track && !this.track.instreamId) {
      const earlier = position - this.offset < (this.reverseFrom ?? this.time - 0.01)
      const changedDirection =
        this.embedded && Boolean(this.files.reversing) !== (this.reverseFrom !== undefined)
      const prefetch =
        this.reverseFrom !== undefined &&
        this.reverseFrom > 0 &&
        position - this.offset < this.reverseFrom + 2
      if (changedDirection || prefetch) this.restart(position, true)
      else if (earlier) this.seek(position)
    }
    const moved = this.time !== position - this.offset
    this.time = position - this.offset
    if (this.reader) {
      const next = this.reader.update(this.time)
      if (next !== this.segment) this.dirty = true
      this.segment = next
      this.error = this.reader.error
    }
    if (this.resume && this.watermark <= this.time + 6) {
      this.resume()
      this.resume = undefined
    }
    if (this.bitmaps) {
      try {
        this.bitmaps.update(
          this.time,
          (this.reverseFrom ?? this.time) - 1,
          destination,
          this.files.canvas,
        )
      } catch {
        this.stop()
        this.error = 'Could not render the subtitle image.'
      }
    }
    this.disc?.update(this.time, destination, video ?? this.files.canvas)
    this.imsc?.attach(destination, video ?? this.files.canvas)
    this.syncImages(secondary)
    const changed = this.external?.update(this.time)
    const selected = this.segment ?? this.prior ?? this.embedded
    const packets = selected?.update(this.time)
    if (!changed && !packets && !this.dirty && !(moved && this.animated)) return
    this.animated = !!(this.authored && (selected?.animated() || this.external?.animated()))
    this.dirty = false
    const cues: CaptionCue[] = []
    const images: ImscRegion[] = []
    // Limit the whole display to the same pixel budget as a bitmap subtitle.
    let pixels = 2048 * 2048
    for (const timeline of [selected, this.external]) {
      if (!timeline) continue
      const language = timeline === selected ? captionLanguage(this.track?.language) : this.language
      const count = timeline.count()
      for (let i = 0; i < count; i++) {
        const [start, end, x, y, anchorX, anchorY, size, align, direction, index, lines, scroll] =
          timeline.layout(i)!
        const text = timeline.text(i)!
        if (!text) {
          const place = timeline.picture_place(i)
          if (place && place[4]! * place[5]! <= pixels) {
            const png = timeline.picture(i)
            if (png) {
              images.push({ png, place })
              pixels -= place[4]! * place[5]!
            }
          }
          continue
        }
        const mirror = (align === 4 || align === 5) && rightToLeft(text)
        const appearance = timeline.appearance(i)
        const style = this.authored ? appearance : undefined
        const colors = appearance && !style ? undefined : timeline.colors(i)
        const family = style ? timeline.family(i) : undefined
        const alias = timeline === selected ? this.fonts.family(family) : undefined
        const cue: CaptionCue = {
          ...(secondary && { secondary: true }),
          start: start! + this.offset,
          end: end! + this.offset,
          text,
          ...(language && { language }),
          runs: decorations(timeline.styles(i), colors, style?.[0], style?.[14]),
          size: size || undefined,
          align: align === undefined ? undefined : alignment.get(align),
          line: lines === undefined ? index : undefined,
          region:
            lines === undefined ? undefined : { index: index!, lines, scrollUp: scroll === 1 },
          vertical: direction === 1 ? 'lr' : direction === -1 ? 'rl' : undefined,
          x,
          y,
          anchorX: mirror && !direction ? 1 - anchorX! : anchorX,
          anchorY: mirror && direction ? 1 - anchorY! : anchorY,
          ...(style ? authoredCue(style, family, alias !== undefined) : {}),
        }
        if (alias) this.aliases.set(cue, alias)
        cues.push(cue)
      }
    }
    if (this.other) cues.push(...this.other.active)
    if (images.length || this.images) {
      this.images = images.length ? images : undefined
      this.imsc ??= new ImscPictures(this.wake, secondary)
      this.imsc.update(images, destination, video ?? this.files.canvas)
      this.syncImages(secondary)
    }
    if (
      !this.relayout &&
      this.cues.length === cues.length &&
      cues.every((cue, i) => {
        const old = this.cues[i]!
        return (
          !cue.appearance &&
          !old.appearance &&
          cue.secondary === old.secondary &&
          cue.text === old.text &&
          cue.language === old.language &&
          cue.size === old.size &&
          cue.align === old.align &&
          cue.vertical === old.vertical &&
          cue.line === old.line &&
          cue.region?.index === old.region?.index &&
          cue.region?.lines === old.region?.lines &&
          cue.region?.scrollUp === old.region?.scrollUp &&
          cue.runs?.length === old.runs?.length &&
          (!cue.runs ||
            cue.runs.every((run, j) => {
              const previous = old.runs![j]!
              return (
                run.start === previous.start &&
                run.end === previous.end &&
                run.color === previous.color &&
                run.bold === previous.bold &&
                run.italic === previous.italic &&
                run.underline === previous.underline &&
                run.strike === previous.strike
              )
            })) &&
          cue.start === old.start &&
          cue.end === old.end &&
          cue.x === old.x &&
          cue.y === old.y &&
          cue.anchorX === old.anchorX &&
          cue.anchorY === old.anchorY
        )
      })
    )
      return
    this.relayout = false
    this.cues = cues
    if (secondary) return
    this.render()
  }

  private render() {
    this.layout?.observer.disconnect()
    this.layout = renderCues(
      this.overlay,
      this.cues,
      this.aliases,
      this.announcements,
      this.secondTop,
    )
    this.updateAnnouncements()
    const picture = this.video ?? this.files.canvas
    for (const language of [this, this.other]) {
      language?.bitmaps?.attach(this.overlay, this.files.canvas)
      language?.disc?.attach(this.overlay, picture)
      language?.imsc?.attach(this.overlay, picture)
    }
    if (this.layout) fitCues(this.layout.plane, picture)
    this.syncImages(false, false)
  }

  private syncImages(secondary: boolean, place = true) {
    if (secondary || this.secondTop === undefined || !this.layout) return
    let key = (this.video ?? this.files.canvas).style.transform
    if (this.bitmaps || this.disc || this.imsc)
      for (const c of this.overlay.querySelectorAll<HTMLElement>(
        '[data-xvp-image-layer="0"] canvas',
      ))
        key += '|' + c.style.cssText
    if (key === this.imageKey) return
    this.imageKey = key
    if (place) this.layout.place()
  }

  reset(reason?: DOMException) {
    this.other?.reset(reason)
    this.other = undefined
    this.stop(reason)
    this.fonts.clear()
    this.track = undefined
    this.external?.free()
    this.external = undefined
    this.imageFile = false
    this.imsc?.close()
    this.imsc = this.images = undefined
    this.disc?.close()
    this.disc = undefined
    this.offset = 0
    this.update(0)
  }
}

const alignment = new Map<number, CaptionCue['align']>([
  [0, 'start'],
  [0.5, 'center'],
  [1, 'end'],
  [2, 'left'],
  [3, 'right'],
  [4, 'start'],
  [5, 'end'],
])

// Use the browser's Unicode direction algorithm on plain text. An explicit
// line-left/line-right/center anchor never follows the reading direction.
function rightToLeft(text: string) {
  if (!CSS.supports('selector(:dir(rtl))')) return false
  const probe = document.createElement('span')
  probe.dir = 'auto'
  probe.textContent = text
  return probe.matches(':dir(rtl)')
}

// ASS anchors use the numeric keypad. Keep unpositioned dialogue inset
// from the picture edges. The existing collision pass stacks shared anchors.
function authoredCue(
  style: Float64Array,
  family: string | undefined,
  embedded: boolean,
): Partial<CaptionCue> {
  const [
    rgba,
    size,
    keypad,
    flags,
    radius,
    stroke,
    offset,
    back,
    x,
    y,
    opacity,
    scaleX,
    scaleY,
    rotation,
  ] = style
  const color = (value: number) => '#' + value.toString(16).padStart(8, '0')
  const anchorX = ((keypad! - 1) % 3) / 2
  const anchorY = 1 - Math.floor((keypad! - 1) / 3) / 2
  const edge = (anchor: number) => 0.05 + anchor * 0.9
  const syllables = []
  for (let i = 15; i < style.length; i += 5) {
    syllables.push({
      start: style[i]!,
      end: style[i + 1]!,
      progress: style[i + 2]!,
      secondary: color(style[i + 3]!),
      outline: !!style[i + 4],
    })
  }
  return {
    x: x !== undefined && Number.isFinite(x) ? x : edge(anchorX),
    y: y !== undefined && Number.isFinite(y) ? y : edge(anchorY),
    anchorX,
    anchorY,
    align: anchorX === 0 ? 'left' : anchorX === 1 ? 'right' : 'center',
    appearance: {
      color: color(rgba!),
      ...(opacity !== undefined && { opacity, scale: [scaleX!, scaleY!] as const, rotation }),
      ...(syllables.length && { syllables }),
      ...(radius! >= 0 && { outline: { radius: radius!, color: color(stroke!) } }),
      ...(offset! >= 0 && { shadow: { offset: offset!, color: color(back!) } }),
      size: size!,
      family,
      embedded,
      bold: Boolean(flags! & 1),
      italic: Boolean(flags! & 2),
      underline: Boolean(flags! & 4),
      strike: Boolean(flags! & 8),
    },
  }
}

// Canonicalize three-letter container tags for browser speech engines.
// Missing, unspecified and malformed metadata inherits the host language.
function captionLanguage(tag?: string) {
  if (!tag || tag.length > 128) return
  try {
    const locale = new Intl.Locale(tag)
    return locale.language === 'und' ? undefined : locale.baseName
  } catch {
    return
  }
}
