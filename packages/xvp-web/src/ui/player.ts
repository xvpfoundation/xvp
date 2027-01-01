/** The ready-made player: `import 'xvp-web/player'` defines `<xvp-player>`. */
import type {
  Chapter,
  ControlLabels,
  Download,
  GatewaySource,
  OpenOptions,
  Playback,
  PlaybackSource,
  PlayerEvents,
  XvpError,
  XvpPlayer,
} from '../sdk.js'
import type { InterfaceWord } from './words.js'
import { REFLECTED, reflect } from './attributes'
import { timeRanges } from './buffer'
import { Interface } from './interface'
import { Level } from './level'
import { Media } from './media'
import { describe } from './sources'
import css from './player.css?inline'

/** One size of a title, or one place that it comes from. */
export interface PlayerChoice {
  /** What to play: an address, a file, a stream of the page or a stored download. */
  source: PlaybackSource | Download | MediaStream | GatewaySource
  /** Lines of the picture, such as 1080. Viewers choose between choices that all have one.
   * Without heights, the next choice plays when one fails. */
  height?: number
  /** How to open this choice. They win over the options of the {@link PlayerItem}. */
  options?: OpenOptions
}

/** A subtitle file beside a title, in any format that XVP reads. */
export interface PlayerText {
  /** The address of the file, or the file itself. */
  source: string | URL | Blob
  /** Name in the menu. Defaults to the name of the language, or of the file. */
  label?: string
  /** A language tag, such as `en`. */
  language?: string
  /** Show it from the start. */
  default?: boolean
}

/** A title for `open()`. */
export interface PlayerItem {
  /** What to play, or several choices of the same title. In a list of titles only the first choice
   * counts. */
  source: PlayerChoice['source'] | readonly PlayerChoice[]
  /** How to open it, for every choice. */
  options?: OpenOptions
  /** Without one, songs show the title from their tags, and files their name. */
  title?: string
  /** Shown with a song and in the controls of the system. Defaults to the artist in the tags. */
  artist?: string
  /** A picture to show until the title plays, or the cover of a song. */
  poster?: string | URL | Blob
  /** Files to offer beside the subtitles in the title itself. */
  subtitles?: readonly PlayerText[]
  /** The address of a WebVTT file, or a list. Without them, the title's own chapters show. */
  chapters?: string | URL | readonly Pick<Chapter, 'start' | 'title'>[]
  /** The address of a WebVTT file that names a picture for each part of the timeline. */
  thumbnails?: string | URL
}

/** A row of the settings menu. */
export interface SettingsItem {
  /** Rows of the player have one of `playlist`, `quality`, `speed`, `sound`, `subtitles`,
   * `chapters` and `more`. */
  id?: string
  /** The text of the row. */
  label: string
  /** The current choice, beside the label. */
  value?: string
  /** An icon, such as an SVG element. */
  icon?(): Node
  /** The rows behind this one. */
  items?(): SettingsItem[]
  /** What a press does. */
  run?(): void
  /** Makes it one of several choices, or a switch with `toggle`. */
  checked?: boolean
  /** With `checked`, makes the row a switch. The menu stays open when it changes. */
  toggle?: boolean
  /** Makes it a value between two buttons. */
  step?(direction: -1 | 1): void
}

/** Words of the interface to replace. */
export type PlayerLabels = Partial<ControlLabels> & Partial<Record<InterfaceWord, string>>

/** The title that plays, once its name is known. */
export interface TitleChange {
  /** Position in the list, from zero. */
  readonly index: number
  /** How many titles the list has. One for a single title. */
  readonly count: number
  /** Empty if no name is known. */
  readonly title: string
  /** Empty if unknown. */
  readonly artist: string
  /** Empty if unknown. */
  readonly album: string
}

type Events = Omit<PlayerEvents, 'error'> & {
  /** A title does not play, from none of its sources. In a list the next one follows. An
   * error of the SDK has a `code`. */
  error: Error & Partial<Pick<XvpError, 'code' | 'status'>>
  titlechange: TitleChange
  /** The viewer pressed the button below an error. Cancel it to do something else than open the
   * title again, and rename the button with the label `retry`. */
  retry: null
}
/** The events of the element. Those of the SDK's player carry the same details. */
export type PlayerElementEventMap = Omit<HTMLElementEventMap, keyof Events> & {
  [Type in keyof Events]: CustomEvent<Events[Type]>
}

// A server can import this file. It has no elements.
const Base = (globalThis.HTMLElement ?? class {}) as typeof HTMLElement
/** All players of a page share one sheet. It works only in the document that made it. */
const sheets = new WeakMap<Document, CSSStyleSheet>()

/** Whether two descriptions of the markup name the same title. */
const same = (a: PlayerItem, b?: PlayerItem) =>
  JSON.stringify([a.source, a.options]) === JSON.stringify([b?.source, b?.options])

/** Attributes that say which title to play. */
const TITLE = ['src', 'protocol', 'start', 'heading', 'poster']

/**
 * A complete player for a page.
 *
 * ```html
 * <xvp-player src="film.mp4" poster="film.jpg" heading="A film">
 *   <track kind="subtitles" src="film.en.vtt" srclang="en" label="English" />
 * </xvp-player>
 * ```
 *
 * Attributes: `src`, `protocol`, `start`, `heading`, `poster`, `autoplay`, `muted`, `loop`,
 * `preload` (`none`, `metadata` or `auto`), `lang`, `keys` (`page` or `none`), `remember` and
 * `nocontrols`. All but `lang` are properties, too, and `null` removes one. Children: `<source>`
 * and `<track>`. Slots: `poster`, `top` and `controls`.
 * Anything else inside shows only without the player, such as a link to the file.
 */
export class XvpPlayerElement extends Base {
  /** Attributes that the element follows when they change. */
  static readonly observedAttributes: readonly string[] = [...REFLECTED, 'lang', 'muted']

  /** The address of a file, a stream or a playlist. Reads as a whole address. */
  declare src: string
  /** What the address is, if its ending does not tell. */
  declare protocol: string
  /** Where to begin, in seconds. */
  declare start: number
  /** The title to show. Without one, songs show the title from their tags, and files their name. */
  declare heading: string
  /** A picture until the first start, or the cover of a song. */
  declare poster: string
  /** Start without a press, and without sound if the browser wants that. */
  declare autoplay: boolean
  /** Play again after the end. A list starts again after its last title. */
  declare loop: boolean
  /** `none`, `metadata` or `auto`. */
  declare preload: string
  /** `page` or `none`. */
  declare keys: string
  /** Keep the volume, subtitle language and subtitle appearance for the next visit. */
  declare remember: boolean
  /** Show only the picture, without controls, keys and gestures. */
  declare nocontrols: boolean

  /** Options for the title that the attributes describe, such as `drm` or `requests`. They
   * count once it opens. */
  declare options?: OpenOptions
  /** Change a source right before it opens, for example to sign its address. Lists open
   * without it. */
  declare prepare?: (
    choice: PlayerChoice,
    signal: AbortSignal,
  ) => PlayerChoice | Promise<PlayerChoice>
  /** Add, change or remove rows of the settings menu, each time before it shows. */
  declare settings?: (items: SettingsItem[]) => SettingsItem[]

  readonly #internals?: ElementInternals
  readonly #level = new Level(0.8)
  readonly #media: Media
  #interface?: Interface
  #labels: PlayerLabels = {}
  /** The title of the markup, and its description. */
  #own?: PlayerItem
  #described = ''
  #pending = false
  #children?: MutationObserver
  #placed!: () => void
  readonly #place = new Promise<void>((resolve) => (this.#placed = resolve))

  constructor() {
    super()
    this.#media = new Media({
      load: () => this.ready,
      unlock: () => this.#interface?.engine.unlock(),
      prepare: (choice, signal) => {
        if (this.#media.item === this.#own)
          choice = { ...choice, options: { ...this.options, ...choice.options } }
        return this.prepare?.(choice, signal) ?? choice
      },
      height: () => this.#interface?.pixels ?? 0,
      hold: async () => this.#interface?.hold(),
      began: () => this.#interface?.began(),
      changed: () => this.#interface?.changed(),
      skipped: (name) => this.#interface?.skippedTitle(name),
      failed: (reason) => this.#interface?.failed(reason),
    })
    this.attachShadow({ mode: 'open' })
    this.#internals = this.attachInternals()
    this.#internals.role = 'region'
    // A page can set these before the element exists.
    for (const name of [
      ...REFLECTED,
      'labels',
      'volume',
      'muted',
      'currentTime',
      'playbackRate',
    ] as const) {
      if (!Object.hasOwn(this, name)) continue
      const value = this[name]
      delete (this as Record<string, unknown>)[name]
      try {
        Object.assign(this, { [name]: value })
      } catch (error) {
        // An error in here would leave the element without its interface.
        reportError(error)
      }
    }
  }

  /** The player of the SDK, for everything that has no control. Open titles with `open()`
   * of this element, so that its controls know them. */
  get player(): XvpPlayer | undefined {
    return this.#interface?.engine.player
  }
  /** The player of the SDK, once it has loaded. Asking for it loads it. */
  get ready(): Promise<XvpPlayer> {
    return this.#interface?.engine.load() ?? this.#place.then(() => this.ready)
  }

  /** Words of the interface to replace. */
  get labels(): PlayerLabels {
    return this.#labels
  }
  /** Replaces all words given before. `null` brings back the built-in ones. */
  set labels(labels: PlayerLabels | null | undefined) {
    this.#labels = labels ?? {}
    this.#interface?.configure()
  }

  /** Open a title, or several that play one after the other. It stays paused until `play()`,
   * which can follow at once. The player shows a failure and dispatches `error`. */
  open(
    source: PlayerChoice['source'] | PlayerItem | readonly PlayerItem[],
    options?: OpenOptions,
  ): void {
    const isItem = (value: object): value is PlayerItem => 'source' in value
    const items = Array.isArray(source)
      ? (source as readonly PlayerItem[])
      : typeof source === 'object' && isItem(source)
        ? [source]
        : [{ source: source as PlayerChoice['source'], options }]
    this.#media.set(items)
    this.#media.open()
  }
  /** Go back to the title of the markup, after `open()`. */
  load(): void {
    this.#described = ''
    this.#read()
  }
  /** Add subtitles to the title that plays, and show them. */
  addSubtitles(text: PlayerText): void {
    void this.#interface?.subtitles.add(text)
  }
  /** Show a short message on the picture. Screen readers read it, too. */
  showMessage(text: string): void {
    this.#interface?.tell(text)
  }
  /** Start or go on. Without a title, the next one plays as soon as it comes. Browsers allow
   * sound only after the viewer has used the page, and Safari only within a press. Before
   * that, a video plays muted beside a button for its sound, and a song waits for a press.
   * The promise resolves once the title plays. It rejects with an `AbortError` after `pause()`
   * or another title, with a `NotAllowedError` for a song that waits, and with the error of a
   * title that does not play. */
  play(): Promise<void> {
    return this.#interface?.start() ?? this.#media.play()
  }
  /** Pause and keep the title open. Also takes back a `play()` that still waits. */
  pause(): void {
    this.#media.pause()
  }
  /** What it does now. A title that opens is `loading` at once, and `idle` waits for a press. */
  get state(): Playback['state'] {
    return this.#media.state
  }
  /** Whether it is paused, or has not started. */
  get paused(): boolean {
    return !this.#media.wanted
  }
  /** Whether it has played to the end. False again once it plays or goes to another place. */
  get ended(): boolean {
    return this.#media.state === 'ended'
  }
  /** Seconds from the start. Assign to seek. */
  get currentTime(): number {
    return this.#media.position
  }
  /** Seek, also before the title is open. */
  set currentTime(seconds: number) {
    this.#media.seek(seconds)
  }
  /** Seconds. Zero while unknown and for a live stream. */
  get duration(): number {
    return this.#media.duration
  }
  /** Whether it is on its way to another place, from `seeking` to `seeked`. */
  get seeking(): boolean {
    return this.#media.seeking
  }
  /** What is ready to play without a wait. For a file that is what XVP has decoded ahead, and not
   * all that has loaded. Empty until the title is open. */
  get buffered(): TimeRanges {
    const { ready, player } = this.#media
    return timeRanges(ready ? player!.buffered : [])
  }
  /** Where `currentTime` can go. Empty until the title is open, and for a live stream that keeps
   * little of its past. */
  get seekable(): TimeRanges {
    const { range } = this.#media
    return timeRanges(range ? [range] : [])
  }
  /** How fast it plays. 1 is the usual speed. */
  get playbackRate(): number {
    return this.#media.rate
  }
  /** From 0.25 to 3, also before the title is open. It stays for the next titles. */
  set playbackRate(rate: number) {
    rate = Number(rate)
    if (!(rate >= 0.25 && rate <= 3)) throw new RangeError('Use a rate between 0.25 and 3.')
    this.#media.speed = rate
    this.#interface?.settings.setSpeed(rate)
  }
  /** From 0 to 1. Unaffected by `muted`. */
  get volume(): number {
    return this.#level.heard
  }
  /** Rounded to whole percent and limited to 0 to 1. Zero is silent until a higher
   * level follows. A level that is set while the player is muted counts once `muted` is false. */
  set volume(volume: number) {
    this.#level.change(volume)
    this.#interface?.applyLevel()
  }
  /** Whether it is silent now, also through a volume of zero. The attribute `muted` sets how it
   * starts. */
  get muted(): boolean {
    return this.#level.muted
  }
  /** Silence the sound, or return to the last volume that could be heard. */
  set muted(muted: boolean) {
    this.#level.silence(muted)
    this.#interface?.applyLevel()
  }

  /** Give the keys to the player. */
  override focus(options?: FocusOptions): void {
    this.#interface?.view.stage.focus(options)
  }

  /** The browser calls this when the element enters a page. It builds the interface. */
  connectedCallback(): void {
    if (this.#interface) return
    if (this.hasAttribute('muted')) this.#level.silence(true)
    this.#interface = new Interface(
      this,
      this.#media,
      this.#level,
      (name) => (this.#internals!.ariaLabel = name),
    )
    this.#dress()
    this.shadowRoot!.replaceChildren(this.#interface.view.stage)
    this.#interface.settings.setRepeat(this.hasAttribute('loop') ? 'all' : 'off')
    // The children of a page that still loads arrive later.
    this.#children = new MutationObserver(() => this.#read())
    this.#children.observe(this, { childList: true, subtree: true, attributes: true })
    this.#read()
    this.#placed()
  }
  /** The browser calls this when the element leaves a page. It stops the title and releases the
   * player, unless the element only moves. */
  disconnectedCallback(): void {
    // An element that only moves within its page plays on.
    setTimeout(() => {
      if (this.isConnected || !this.#interface) return
      this.#children?.disconnect()
      this.#media.close()
      this.#interface.destroy()
      this.#interface = undefined
    })
  }
  /** The browser calls this when the element moves to another window or frame. */
  adoptedCallback(): void {
    this.#dress()
    this.#interface?.enter()
  }
  #dress() {
    const { ownerDocument } = this
    const { defaultView } = ownerDocument
    if (!defaultView) return
    let sheet = sheets.get(ownerDocument)
    if (!sheet) {
      sheet = new defaultView.CSSStyleSheet()
      sheet.replaceSync(css)
      sheets.set(ownerDocument, sheet)
    }
    this.shadowRoot!.adoptedStyleSheets = [sheet]
  }
  /** A browser that moves elements without removing them has nothing to do. */
  connectedMoveCallback(): void {}

  /** The browser calls this when one of the `observedAttributes` changes. */
  attributeChangedCallback(name: string, before: string | null, value: string | null): void {
    if (before === value || !this.#interface) return
    if (TITLE.includes(name)) this.#read()
    else if (name === 'loop') this.#interface.settings.setRepeat(value === null ? 'off' : 'all')
    else if (name === 'muted') this.muted = value !== null
    else if (name === 'autoplay' || name === 'preload') this.#interface.plan()
    else this.#interface.configure()
  }

  /** Listen to an event of {@link PlayerElementEventMap}, with its type known. */
  override addEventListener<Type extends keyof PlayerElementEventMap>(
    type: Type,
    listener: (this: XvpPlayerElement, event: PlayerElementEventMap[Type]) => unknown,
    options?: boolean | AddEventListenerOptions,
  ): void
  /** Listen to any other event. */
  override addEventListener(
    type: string,
    listener: EventListenerOrEventListenerObject,
    options?: boolean | AddEventListenerOptions,
  ): void
  override addEventListener(...details: [string, never, never?]): void {
    super.addEventListener(...details)
  }
  /** Remove a listener of an event of {@link PlayerElementEventMap}. */
  override removeEventListener<Type extends keyof PlayerElementEventMap>(
    type: Type,
    listener: (this: XvpPlayerElement, event: PlayerElementEventMap[Type]) => unknown,
    options?: boolean | EventListenerOptions,
  ): void
  /** Remove a listener of any other event. */
  override removeEventListener(
    type: string,
    listener: EventListenerOrEventListenerObject,
    options?: boolean | EventListenerOptions,
  ): void
  override removeEventListener(...details: [string, never, never?]): void {
    super.removeEventListener(...details)
  }

  /** Follow the markup, once all of its changes are there. */
  #read() {
    if (this.#pending) return
    this.#pending = true
    queueMicrotask(() => {
      this.#pending = false
      const item = describe(this)
      const described = JSON.stringify(item) ?? ''
      if (described === this.#described || !this.#interface) return
      const before = this.#described ? (JSON.parse(this.#described) as PlayerItem) : undefined
      const shown = this.#media.item === this.#own
      this.#described = described
      this.#own = item
      if (item && same(item, before)) {
        // A new poster or another subtitle file does not start the title again.
        if (!shown) return
        this.#media.items = [item]
        this.#interface.furnish()
      } else this.#media.set(item ? [item] : [])
      this.#interface.plan()
    })
  }
}

reflect(XvpPlayerElement.prototype)

declare global {
  interface HTMLElementTagNameMap {
    'xvp-player': XvpPlayerElement
  }
}

// In a browser that is too old for it, the page shows what stands inside the element.
if (globalThis.customElements && 'popover' in HTMLElement.prototype)
  if (!customElements.get('xvp-player')) customElements.define('xvp-player', XvpPlayerElement)
