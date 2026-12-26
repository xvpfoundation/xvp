import { Second, StreamBreaks, type BreakOrder } from '../generated/xvp.js'
import type { InterstitialBreak, Playback, XvpPlayer } from './sdk'
import { anySignal } from './signals'

const CLASS = 'com.apple.hls.interstitial'
// Look for newly announced breaks this often.
const ASK_MS = 500
// A list of ads that takes longer is worth no more.
const LIST_MS = 8000
/** The stream is where it belongs if it is this close, in seconds. */
const CLOSE = 0.25
/** Before the end of a film whose rest is replaced or seen. It has to get there by itself. */
const LAST = 0.05

type Ad = Extract<BreakOrder, { kind: 'show' }>
/** The second player, over the first. */
type Layer = {
  readonly host: HTMLElement
  readonly player: XvpPlayer
  /** Names the ad in it. */
  number: number
  ready: boolean
}

/** Plays the breaks an HLS stream announces in a second player over the first,
 * then returns to the stream. The engine knows the rules. */
export class Interstitials {
  private breaks = new StreamBreaks()
  private readonly unsubscribe: () => void
  private layer?: Layer
  /** The last picture of a break stays until the stream shows its own. */
  private closing = false
  private shown?: Ad
  /** Whether the viewer wants the break to play. */
  private wanted = true
  /** Where the stream waits. */
  private held?: number
  private list?: AbortController
  private due?: ReturnType<typeof setTimeout>
  private patience?: ReturnType<typeof setTimeout>
  private asked = -Infinity
  private state?: Playback['state']
  private stopped = false

  constructor(
    private readonly main: XvpPlayer,
    private readonly mount: HTMLElement,
    private readonly volume: () => number,
    private readonly host: {
      create(container: HTMLElement): XvpPlayer
      /** Read a list of ads and open one, under the policy of the stream. */
      request(url: string, signal: AbortSignal): Promise<Response>
      open(player: XvpPlayer, url: URL): Promise<void>
      /** What waited for the last break can go on. */
      settled(): void
    },
    private readonly listener?: (current: InterstitialBreak | null) => void,
  ) {
    this.unsubscribe = main.subscribe((playback) => this.observe(playback), { interval: 250 })
  }

  stop() {
    this.stopped = true
    this.unsubscribe()
    this.leave()
  }

  /** Forget the source and remove a break that plays over it. */
  leave() {
    clearTimeout(this.due)
    clearTimeout(this.patience)
    this.list?.abort()
    this.breaks.free()
    this.breaks = new StreamBreaks()
    this.asked = -Infinity
    this.held = undefined
    this.wanted = true
    this.discard()
    this.hide()
  }

  /** The stream is over. True if a break plays before anybody hears of it. */
  end() {
    if (this.stopped) return false
    this.ask()
    const waits = this.breaks.end()
    this.obey()
    return waits
  }

  skip() {
    const left = this.breaks.skip()
    // Whoever leaves a break that stands still wants to see the stream.
    if (left) this.wanted = true
    this.obey()
    return left
  }

  // A fault in the page must not stop the stream or keep a player from closing.
  private changed(current: InterstitialBreak | null) {
    try {
      this.listener?.(current)
    } catch (error) {
      reportError(error)
    }
  }

  // Playback reports several times a second. A stream announces breaks far less often.
  private ask() {
    const now = performance.now()
    if (now - this.asked < ASK_MS) return
    this.asked = now
    for (const { scheme, value, start, data } of this.main.metadataBetween(0, Number.MAX_VALUE))
      if (scheme === 'EXT-X-DATERANGE' && value === CLASS) this.breaks.announce(start, data)
  }

  private observe({ state, currentTime, duration, live }: Playback) {
    clearTimeout(this.due)
    if (state === 'idle') return
    if (this.closing && state !== 'loading' && state !== 'buffering') this.discard()
    // What comes first has to be known before the first picture moves.
    if (state !== this.state) this.asked = -Infinity
    this.state = state
    this.ask()
    if (this.held !== undefined) this.wait(state, currentTime)
    else if (state === 'playing') {
      const end = !live && Number.isFinite(duration) ? duration : undefined
      const rest = this.breaks.look(currentTime, end, live, this.main.playbackRate)
      // The stream has to stop right there.
      if (rest !== undefined && rest < 1)
        this.due = setTimeout(() => this.observe(this.main.playback), rest * 1000)
    }
    if (state === 'ended') this.breaks.end()
    this.obey()
  }

  /** The controls of the page still act on the stream. Apply them to the break. */
  private wait(state: Playback['state'], position: number) {
    const held = this.held!
    // Play means the break, but a stream that is over begins again. A seek only pauses it.
    const starts = state === 'playing' || state === 'buffering'
    const again = this.breaks.is_last() && starts && position < CLOSE
    if (state === 'playing' || again) {
      this.main.pause()
      if (again) this.main.seek(held - LAST)
      if (this.shown) this.wanted = !this.wanted
      this.follow()
    }
    if (again || Math.abs(position - held) < CLOSE) return
    this.held = position
    this.breaks.seek(position)
  }

  /** Whether the stream stands still for a break. */
  get holds() {
    return this.held !== undefined
  }

  /** Carry out what the breaks need. */
  private obey() {
    this.watch()
    let ended = false
    for (let order; (order = this.breaks.poll());) {
      if (order.kind === 'list') void this.load(order.number, order.address)
      else if (order.kind === 'open') void this.open(order.number, order.address)
      else if (order.kind === 'show') this.show(order)
      else if (order.kind === 'return') this.move(order.to)
      else if (order.kind === 'end') ended = true
      else this.close()
    }
    const holds = this.breaks.holds()
    const waits = holds || this.breaks.is_last()
    if (waits && this.held === undefined) {
      if (holds) this.main.pause()
      this.held = this.main.playback.currentTime
    } else if (!waits && this.held !== undefined) {
      this.held = undefined
      // Whoever paused the last break has a stream that is just before its end.
      if (ended && this.main.playback.state === 'ended') this.host.settled()
      else if (this.wanted) play(this.main)
      this.wanted = true
    }
  }

  /** An ad that does not start or stops on its way must not hold the stream. */
  private watch() {
    clearTimeout(this.patience)
    const now = performance.now()
    const limit = this.breaks.watch(now, this.wanted)
    if (limit !== undefined) this.patience = setTimeout(() => this.obey(), limit - now)
  }

  /** The stream goes on somewhere else, because of what the break replaced. */
  private move(to?: number) {
    if (to === undefined) return
    const { currentTime, duration, live, liveWindow } = this.main.playback
    const target = live ? to : Math.min(to, duration - LAST)
    if (Math.abs(currentTime - target) < CLOSE) return
    if (live && target >= (liveWindow?.end ?? 0)) this.main.goLive()
    else this.main.seek(target)
  }

  private async load(number: number, address: string) {
    this.list?.abort()
    const { signal } = (this.list = new AbortController())
    let list: string | undefined
    let base = address
    try {
      const deadline = anySignal([signal, AbortSignal.timeout(LIST_MS)])
      const response = await this.host.request(address, deadline)
      if (response.ok) list = await response.text()
      base = response.url || address
    } catch {
      // The break is passed over.
    }
    if (signal.aborted) return
    this.breaks.listed(number, list, base)
    this.obey()
  }

  private async open(number: number, address: string) {
    if (this.closing) this.discard()
    const layer = (this.layer ??= this.create())
    layer.number = number
    layer.ready = false
    const ready = await this.host.open(layer.player, new URL(address)).then(
      () => true,
      () => false,
    )
    // Another ad or another source took over.
    if (layer !== this.layer || layer.number !== number) return
    layer.ready = ready
    this.breaks.hear(number, ready ? Second.Ready : Second.Failed, 0)
    this.obey()
  }

  private create() {
    const host = document.createElement('div')
    host.style.cssText = 'position:absolute;inset:0;background:#000;visibility:hidden'
    this.mount.append(host)
    const layer: Layer = { host, player: this.host.create(host), number: 0, ready: false }
    layer.player.subscribe((playback) => this.advance(layer, playback))
    return layer
  }

  private advance(layer: Layer, { state, currentTime, duration }: Playback) {
    if (layer !== this.layer || !layer.ready) return
    const over = state === 'ended' || state === 'error'
    if (over) layer.ready = false
    const event = !over ? Second.At : state === 'ended' ? Second.Ended : Second.Failed
    const length = over && Number.isFinite(duration) ? duration : currentTime
    this.breaks.hear(layer.number, event, length)
    this.obey()
    const { shown } = this
    if (over || !shown || layer !== this.layer) return
    layer.player.volume = this.volume()
    const { id, index, count, skippable, offered } = shown
    const playing = state === 'playing'
    this.changed({ id, index, count, currentTime, duration, playing, skippable, offered })
  }

  private show(ad: Ad) {
    const { host, player } = this.layer!
    this.shown = ad
    host.style.visibility = 'visible'
    player.volume = this.volume()
    this.follow()
  }

  private follow() {
    if (!this.shown || !this.layer) return
    if (this.wanted) play(this.layer.player)
    else this.layer.player.pause()
  }

  private hide() {
    if (!this.shown) return
    this.shown = undefined
    this.changed(null)
  }

  private close() {
    this.list?.abort()
    this.layer?.player.pause()
    this.closing = true
    this.hide()
  }

  private discard() {
    const { layer } = this
    this.closing = false
    this.layer = undefined
    layer?.player.destroy()
    layer?.host.remove()
  }
}

/** A player that closed or failed meanwhile says so through its state. */
function play(player: XvpPlayer) {
  player.play().catch(() => {})
}
