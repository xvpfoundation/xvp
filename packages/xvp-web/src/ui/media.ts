import type { Playback, XvpPlayer } from '../sdk'
import { START_OF_FILE } from '../start'
import { Edge } from './edge'
import type { PlayerChoice, PlayerItem } from './player'

/** What some browsers know about the network. */
interface Connection {
  readonly saveData?: boolean
  readonly effectiveType?: string
}

/** What the element does for its media. */
export interface Keeper {
  /** Load the engine and make the player. */
  load(): Promise<XvpPlayer>
  /** Let the sound start while a press is handled. */
  unlock(): void
  /** What the page changes about a source before it opens. */
  prepare(choice: PlayerChoice, signal: AbortSignal): PlayerChoice | Promise<PlayerChoice>
  /** The height that the player covers on the screen, in its pixels. */
  height(): number
  /** Keep the picture on the screen while the title opens again. */
  hold(): Promise<void>
  /** Another title has its turn. */
  began(): void
  changed(): void
  /** A title or a size does not play, so another one has its turn. */
  skipped(name: string): void
  /** A title does not play in any way. */
  failed(reason: Error): void
}

const choices = (item: PlayerItem | undefined) =>
  Array.isArray(item?.source) ? (item.source as readonly PlayerChoice[]) : []

/** The name of a title or of subtitles. A file has one of its own. */
export function nameOf(item: { title?: string; source: unknown } | undefined) {
  if (item?.title) return item.title
  const { source } = item ?? {}
  return source instanceof File ? source.name.replace(/(?<=.)\.[^.]*$/, '') : ''
}

/** The heights of a title that comes in several sizes, the largest first. */
export function heights(item: PlayerItem | undefined): number[] {
  const list = choices(item).map((choice) => choice.height ?? 0)
  return list.length > 1 && list.every(Boolean) ? list.toSorted((a, b) => b - a) : []
}

/** The most lines that a slow connection carries. */
const SLOW: Record<string, number> = { 'slow-2g': 360, '2g': 360, '3g': 480 }

/** The smallest size that fills the player, or the largest there is. */
export function fitting(sizes: readonly number[], pixels: number, connection?: Connection) {
  if (connection?.saveData) return sizes.at(-1)
  pixels = Math.min(pixels, SLOW[connection?.effectiveType ?? ''] ?? Infinity)
  // A picture that is a little small still looks sharp.
  return sizes.findLast((height) => height >= pixels * 0.9) ?? sizes[0]
}

/** Addresses of files. The engine alone knows what any other address holds. */
const FILE = /\.(mp4|m4[abv]|mov|mkv|mka|webm|mp3|flac|og[agv]|opus|wav)$/i
const MANIFEST = /\.(m3u8|mpd)$/i

/** Ask for a file or a manifest at once, so that it loads beside the engine and not after it. */
function early({ source, options = {} }: PlayerChoice, signal: AbortSignal) {
  const { protocol = 'auto', output = 'managed', requests, response } = options
  if (response || requests || output !== 'managed') return response
  if (typeof source !== 'string' && !(source instanceof URL)) return undefined
  const { href, pathname, protocol: scheme } = new URL(source, document.baseURI)
  if (!/^https?:$/.test(scheme)) return undefined
  const request: RequestInit = { referrerPolicy: 'no-referrer', signal }
  if (/^(auto|file)$/.test(protocol) && FILE.test(pathname))
    request.headers = { Range: START_OF_FILE }
  else if (/^(hls|dash)$/.test(protocol) || (protocol === 'auto' && MANIFEST.test(pathname))) {
    // The engine reports its requests for analytics, and refuses redirects of an address that has
    // others beside it. Without Media Source, the browser asks by itself.
    if (options.adaptive?.analytics || options.alternateURLs) return undefined
    if (!('MediaSource' in window || 'ManagedMediaSource' in window)) return undefined
    // Neither may a cache keep a manifest that changes, nor does a stream get cookies.
    Object.assign(request, { cache: 'no-store', credentials: 'omit' })
  } else return undefined
  const answer = fetch(href, request)
  // The engine asks again and says what is wrong.
  answer.catch(() => {})
  return answer
}

/** The titles of a player, the open one among them, and what the viewer asked of it. */
export class Media {
  player?: XvpPlayer
  /** The last snapshot. */
  now?: Playback
  /** A `cold` source waits for the viewer. */
  stage: 'empty' | 'cold' | 'opening' | 'open' | 'failed' = 'empty'
  items: readonly PlayerItem[] = []
  index = 0
  /** Counts the titles that had their turn, also the same one again. */
  turn = 0
  /** Whether the viewer has started one of them. */
  started = false
  failure?: Error
  /** The speed that the viewer or the page chose, for this and the next titles. */
  speed = 1
  /** Whether a seek is on its way. The player says nothing when another title ends it. */
  seeking = false
  /** The size that the viewer chose. Without one, the size of the player decides. */
  height?: number
  /** What the player got to open, after the page prepared it. */
  private given?: PlayerChoice
  /** The size that opens or plays, and the last one that did. */
  playing?: number
  private proven?: number

  private request?: AbortController
  /** Counts what was asked of the player. The answers to earlier requests change nothing. */
  asked = 0
  /** What play() has promised. */
  private starting?: PromiseWithResolvers<void>
  /** Whether to play, until the player has the source and knows it. */
  private wish = false
  private handed = false
  /** Where to begin, and where to go on after a failure. */
  private place = 0
  /** How long the title is, also while it opens in another size. */
  private length = 0
  /** Where a live stream is live, and whether the viewer went to another place. */
  private edge = new Edge()
  private strayed = false
  /** The way through the list, also past a title that does not play. */
  private step: -1 | 1 = 1
  /** Which of several places the title comes from. */
  private attempt = 0

  constructor(private readonly keeper: Keeper) {}

  get item() {
    return this.items[this.index]
  }
  /** The names of all titles, or of the channels in a list that the source holds. */
  get titles(): readonly string[] {
    if (this.items.length > 1) return this.items.map((item, i) => nameOf(item) || String(i + 1))
    const labels = this.player?.queue.labels ?? []
    return labels.length > 1 ? labels : []
  }
  /** The source that plays, with its options. */
  get source(): PlayerChoice | undefined {
    const { item } = this
    if (this.items.length < 2) return this.given
    return item && { source: item.source as PlayerChoice['source'], options: item.options }
  }
  /** Whether the controls can act on it. */
  get ready() {
    const { now } = this
    return this.stage === 'open' && Boolean(now && !now.opening && now.state !== 'idle')
  }
  get state() {
    if (this.stage === 'failed') return 'error'
    if (this.stage === 'empty' || this.stage === 'cold') return 'idle'
    return this.ready ? this.now!.state : 'loading'
  }
  /** Whether it plays, or will once it has opened. */
  get wanted() {
    if (this.stage === 'failed') return false
    return this.handed ? Boolean(this.now?.playing) : this.wish
  }
  get live() {
    return this.ready && this.now!.live
  }
  get audioOnly() {
    return this.ready && this.now!.audioOnly
  }
  get position() {
    return this.ready ? this.player!.currentTime : this.place
  }
  get duration() {
    return this.ready ? this.player!.duration : this.length
  }
  /** The speed now. It differs from the chosen one while the viewer holds the picture. */
  get rate() {
    return this.ready ? this.player!.playbackRate : this.speed
  }
  /** Where the viewer can go. A stream that keeps little of its past has no such place. */
  get range(): { readonly start: number; readonly end: number } | undefined {
    if (this.live) return this.edge.range()
    return this.duration > 0 ? { start: 0, end: this.duration } : undefined
  }
  /** Whether a live stream plays its past. One that waits for its first start will not. */
  get late() {
    return this.live && (this.started || this.strayed) && this.past(this.position)
  }
  /** Whether a place is in the past of a live stream. */
  past(seconds: number) {
    return this.edge.late(seconds)
  }

  /** Take new titles. They open when something asks for them. */
  set(items: readonly PlayerItem[], index = 0) {
    const wish = this.stage === 'empty' && this.wish
    if (!wish) this.giveUp(new DOMException('Another title has its turn.', 'AbortError'))
    this.request?.abort()
    if (this.handed) this.act((player) => player.pause())
    this.items = items
    this.handed = false
    this.started = this.wish = wish
    this.failure = this.height = this.playing = this.proven = undefined
    this.stage = items.length ? 'cold' : 'empty'
    this.step = 1
    this.arrive(index)
    if (wish) this.open()
    this.changed()
  }
  /** Open the title, unless that has happened. */
  open() {
    if (this.stage === 'cold') void this.begin(this.wish)
  }

  /** Without a title, the next one plays as soon as it comes. */
  play() {
    this.keeper.unlock()
    this.wish = true
    this.starting ??= Promise.withResolvers()
    const { promise } = this.starting
    // Most callers only look at the state.
    promise.catch(() => {})
    if (this.stage === 'empty') return promise
    const waited = !this.started && !this.strayed
    this.started = true
    if (this.stage === 'cold' || this.stage === 'failed') void this.begin(true)
    else {
      // A live stream begins with what happens now, however long it has waited. Without a timeline
      // that is also the only place to go on.
      if (this.late && (waited || !this.range)) this.goLive()
      if (this.handed) this.act((player) => this.start(player))
      this.refresh()
    }
    return promise
  }
  private start(player: XvpPlayer) {
    const { asked } = this
    // After a failure the title can still come from another place.
    player.play().catch((error) => {
      if (asked === this.asked) this.giveUp(error)
    })
  }
  private giveUp(reason: Error) {
    this.starting?.reject(reason)
    this.starting = undefined
  }
  pause(reason = new DOMException('Playback was paused.', 'AbortError')) {
    this.giveUp(reason)
    this.wish = false
    if (this.handed) this.act((player) => player.pause())
    this.refresh()
  }
  toggle() {
    if (this.wanted) this.pause()
    else this.play()
  }
  /** Go to a time, also before the source is open. */
  seek(seconds: number) {
    if (!Number.isFinite(seconds)) return
    const { range, live } = this
    if (live && seconds > this.position && !this.past(seconds)) return this.goLive()
    const target = range ? Math.min(range.end, Math.max(range.start, seconds)) : seconds
    if (live) this.strayed = true
    else this.place = Math.max(0, target)
    if (this.handed) this.act((player) => player.seek(target))
    this.refresh()
  }
  /** Go to the present of a live stream. */
  goLive() {
    this.edge = new Edge()
    this.strayed = false
    this.act((player) => player.goLive())
    this.refresh()
  }
  /** Open the title again where it stopped. */
  retry() {
    this.started = true
    this.keeper.unlock()
    void this.begin(true)
  }
  /** Play the title in another size, or in the one that fits. */
  async resize(height?: number) {
    this.height = height
    if (this.stage === 'cold' || this.choice()?.height === this.playing) return this.refresh()
    const { asked } = this
    await this.keeper.hold()
    if (asked === this.asked) await this.begin(this.wanted)
  }

  /** Follow a player that has grown a lot, such as to the whole screen of a computer. Less than
   * twice the lines, as on a phone that turns, is not worth the pause, and a smaller player
   * keeps the better picture. */
  grow() {
    const { height, playing } = this
    if (height || !playing || !this.ready || this.keeper.height() < playing * 2) return
    if (this.choice()!.height! > playing) void this.resize()
  }

  get hasNext() {
    return this.index + 1 < this.titles.length
  }
  get hasPrevious() {
    return this.index > 0
  }
  goTo(index: number, play = true) {
    if (index < 0 || index >= this.titles.length) return
    this.step = index < this.index ? -1 : 1
    this.started ||= play
    const { player } = this
    if (!player || !this.handed) {
      this.arrive(index)
      return void this.begin(play)
    }
    const opening = player.queue.goTo(index, play)
    this.stage = 'open'
    this.failure = undefined
    this.arrive(index)
    void this.follow(opening)
    this.refresh()
  }

  /** Take a new snapshot. */
  observe(now: Playback) {
    this.now = now
    if (this.player && this.handed && this.stage !== 'failed') {
      // The queue also moves on by itself, or by a media key.
      const { index } = this.player.queue
      if (index >= 0 && index !== this.index) this.arrive(index)
      if (now.state === 'error') this.fail(now.error ?? new Error(now.message))
      else if (this.ready) this.note(now)
    }
    this.changed()
  }

  /** Let go of a player that is gone. */
  close() {
    this.request?.abort()
    this.giveUp(new DOMException('The player is gone.', 'AbortError'))
    this.asked++
    this.player = this.now = undefined
    this.handed = this.started = this.wish = this.seeking = false
    this.stage = this.items.length ? 'cold' : 'empty'
  }

  /** Remember what the next snapshots may not say. */
  private note({ live, liveWindow, currentTime, duration }: Playback) {
    if (live) this.edge.note(currentTime, liveWindow)
    else this.place = currentTime
    this.length = live ? 0 : duration
  }

  private arrive(index: number) {
    this.index = index
    this.turn++
    this.asked++
    this.attempt = this.length = 0
    this.edge = new Edge()
    this.strayed = this.seeking = false
    this.place = this.items[index]?.options?.startTime ?? 0
    this.keeper.began()
  }

  /** The source of the title that suits the player. */
  private choice(): PlayerChoice | undefined {
    const { item } = this
    if (!item) return undefined
    const several = choices(item)
    if (!several.length) return { source: item.source as PlayerChoice['source'] }
    const sizes = heights(item)
    if (!sizes.length) return several[this.attempt]
    const { connection } = navigator as Navigator & { connection?: Connection }
    const height = this.height ?? fitting(sizes, this.keeper.height(), connection)
    return several.find((choice) => choice.height === height)
  }

  private async begin(play: boolean) {
    this.request?.abort()
    const request = (this.request = new AbortController())
    const { signal } = request
    this.asked++
    // The picture stays until the next one, but must not run on.
    if (this.handed) this.act((player) => player.pause())
    this.stage = 'opening'
    this.failure = undefined
    this.wish = play
    this.handed = this.seeking = false
    this.changed()
    try {
      // The engine, what the page prepares and the file load side by side.
      const [player, { choice, response }] = await Promise.all([
        this.keeper.load(),
        this.prepared(signal).then((prepared) => ({
          choice: prepared,
          response: prepared && early(prepared, signal),
        })),
      ])
      if (signal.aborted) return
      this.player = player
      this.given = choice
      const startTime = this.place || undefined
      const opening = choice
        ? player.open(choice.source, { ...choice.options, startTime, signal, response })
        : player.queue.replace(this.items.map(queued), this.index)
      this.handed = true
      const answer = this.follow(opening)
      if (player.playback.opening) {
        if (this.wish) this.start(player)
        if (!choice && startTime) player.seek(startTime)
      }
      this.refresh()
      await answer
    } catch (error) {
      if (signal.aborted) return
      request.abort()
      this.fail(error)
      this.changed()
    }
  }
  /** A single title, as the page wants it opened. */
  private async prepared(signal: AbortSignal) {
    if (this.items.length > 1) return undefined
    const choice = this.choice()!
    this.playing = choice.height
    const options = { ...this.item!.options, ...choice.options }
    return this.keeper.prepare({ ...choice, options }, signal)
  }

  private async follow(opening: Promise<void>) {
    const { asked } = this
    try {
      await opening
      if (asked !== this.asked) return
      this.stage = 'open'
      this.proven = this.playing
    } catch (error) {
      if (asked !== this.asked) return
      // The queue moved on by itself meanwhile.
      if ((error as Error).name === 'AbortError') this.stage = 'open'
      else this.fail(error)
    }
    this.refresh()
  }

  private fail(reason: unknown) {
    const { index, step } = this
    // The rejected open() and the snapshot both report it.
    this.asked++
    this.seeking = false
    if (this.fallBack()) return void this.begin(this.wish)
    const failure = reason instanceof Error ? reason : new Error(String(reason))
    if (this.items.length > 1 && this.items[index + step] && this.player) {
      this.keeper.skipped(this.titles[index]!)
      this.goTo(index + step, this.started)
    } else {
      this.failure = failure
      this.stage = 'failed'
      this.wish = false
      this.giveUp(failure)
    }
    // The page can open something else because of this, so it hears about it last.
    this.keeper.failed(failure)
  }
  /** Whether the title can still come from another place, or in another size. */
  private fallBack() {
    const sizes = heights(this.item)
    if (!sizes.length) return choices(this.item).length > ++this.attempt
    const { playing, proven } = this
    const other = proven ?? sizes[sizes.indexOf(playing!) + 1]
    if (!other || other === playing) return false
    this.keeper.skipped(playing + 'p')
    this.height = other
    return true
  }

  /** Do something that a source can refuse, such as a seek on a camera. */
  private act(run: (player: XvpPlayer) => void) {
    if (!this.player) return
    try {
      run(this.player)
    } catch (error) {
      console.warn('XVP:', (error as Error).message)
    }
  }
  private refresh() {
    if (this.player && this.handed) this.now = this.player.playback
    this.changed()
  }
  private changed() {
    this.keeper.changed()
    if (this.state === 'playing') {
      this.starting?.resolve()
      this.starting = undefined
    }
  }
}

/** A title as the queue of the SDK takes it. */
function queued(item: PlayerItem) {
  const { protocol, drm, signal: _, startTime: __, ...options } = item.options ?? {}
  if (drm || protocol === 'playlist')
    throw new TypeError('A list takes neither protected titles nor other lists.')
  const source = (choices(item)[0]?.source ?? item.source) as Blob
  return { source, protocol, options, label: item.title }
}
