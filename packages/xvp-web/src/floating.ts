import type { Captions } from './captions'
import type { Display } from './display'
import { canFeed, DrawnVideo } from './drawn-video'
import type { CaptionCue, VideoStyle } from './sdk'
import type { Stage } from './stage'

/** What the window needs from the player. */
export interface Floor extends Stage {
  readonly mount: HTMLElement
  readonly captions: Captions
  readonly display: Display
  readonly audioOnly: boolean
  readonly look: VideoStyle
  play(): void
  pause(): void
  /** The window opened or closed. */
  floated(open: boolean): void
}

const texts = new WeakMap<HTMLVideoElement, TextTrack>()

/** Safari and Firefox show the subtitles of a native track in the window. */
function mirrorText(video: HTMLVideoElement, cues: readonly CaptionCue[]) {
  let track = texts.get(video)
  if (!track) {
    if (!cues.length) return
    texts.set(video, (track = video.addTextTrack('subtitles', 'XVP')))
  }
  track.mode = 'showing'
  clear(track)
  // XVP takes each one away when its time is over.
  for (const { text } of cues) if (text.trim()) track.addCue(new VTTCue(0, 1e9, text))
}
function hideText(video: HTMLVideoElement) {
  const track = texts.get(video)
  if (!track) return
  clear(track)
  track.mode = 'disabled'
}
function clear(track: TextTrack) {
  while (track.cues?.length) track.removeCue(track.cues[0]!)
}

/**
 * The system's floating window, the one that people know from other videos.
 *
 * It shows a video element and no page. A stream that the browser plays has one. What XVP
 * draws itself goes into an element for as long as the window is open. That element lies
 * over the canvas, where the browser says in the viewer's language where the picture went.
 */
export class FloatingWindow {
  private drawn?: DrawnVideo
  private returned?: () => void
  private retire?: () => void
  private opening?: AbortController
  private presenting?: AbortSignal
  /** Whether the element of the drawn picture is in the window. */
  private out = false
  /** What XVP last asked of that element. Anything else came from the window's button. */
  private running = true
  /** The page closes the window. Safari can pause a silent element then. */
  private leaving = false
  private nudged = 0
  private idle?: number
  /** The stream's element while it is in the window, and the subtitles that it shows. */
  private streamed?: HTMLVideoElement
  private shown?: readonly CaptionCue[]

  constructor(private readonly floor: Floor) {}

  supports(video?: HTMLVideoElement) {
    if (!document.pictureInPictureEnabled) return false
    if (typeof HTMLVideoElement.prototype.requestPictureInPicture !== 'function') return false
    return video ? !video.disablePictureInPicture : canFeed()
  }

  get open() {
    return this.out || Boolean(this.streamed)
  }

  /** Dia can send a media session Play command before the window has opened. */
  get presentingPaused() {
    return this.presenting !== undefined && !this.presenting.aborted
  }

  private async present(video: HTMLVideoElement, signal: AbortSignal) {
    if (!this.floor.active?.playing) this.presenting = signal
    try {
      return await video.requestPictureInPicture()
    } finally {
      if (this.presenting === signal) this.presenting = undefined
    }
  }

  async enter() {
    if (this.open) return
    this.retire?.()
    const { video } = this.floor
    if (!this.supports(video)) throw new Error('Picture in Picture is unavailable.')
    this.opening?.abort()
    const { signal } = (this.opening = new AbortController())
    try {
      if (video) {
        await this.present(video, signal)
        if (signal.aborted) await leave(video)
        else this.follow(video)
      } else await this.enterDrawn(signal)
    } finally {
      if (this.opening?.signal === signal) this.opening = undefined
    }
    signal.throwIfAborted()
    // The page is not worth a whole screen without its picture.
    const { fullscreenElement } = document
    if (fullscreenElement && contains(fullscreenElement, this.floor.mount))
      await document.exitFullscreen().catch(() => {})
    this.floor.wake()
  }

  private async enterDrawn(signal: AbortSignal) {
    const { files, mount, captions } = this.floor
    // The window opens in the shape of the picture, and a new title has none at first.
    const deadline = performance.now() + 2000
    while (!files.pictured && performance.now() < deadline) {
      await new Promise((resolve) => setTimeout(resolve, 25))
      signal.throwIfAborted()
    }
    const { look } = this.floor
    const drawn = new DrawnVideo(files.canvas, captions.overlay, () => captions.active, look)
    files.elsewhere = true
    files.plane.hide()
    const { element } = drawn
    element.style.cssText =
      'position:absolute;inset:0;width:100%;height:100%;object-fit:contain;background:#000;z-index:-1'
    mount.append(element)
    const events = new AbortController()
    const on = (type: string, run: () => void) =>
      element.addEventListener(type, run, { signal: events.signal })
    // The browser can return to the tab before the request resolves.
    let returned = false
    const back = () => {
      returned = true
      if (this.drawn === drawn) this.left(drawn, events)
    }
    on('leavepictureinpicture', back)
    try {
      await drawn.open(signal)
      const window = await this.present(element, signal)
      if (signal.aborted) await leave(element)
      signal.throwIfAborted()
      if (returned || !floating(element)) return
      const resize = () => {
        if (drawn.fit(window)) this.floor.wake()
      }
      window?.addEventListener('resize', resize, { signal: events.signal })
      this.drawn = drawn
      this.returned = back
      this.out = this.running = true
      this.leaving = false
      element.style.zIndex = ''
      on('pause', () => this.pressed(false))
      on('play', () => this.pressed(true))
      // Paused playback has no next frame to notice a missed leave event.
      const restored = () => {
        if (!floating(element)) back()
      }
      addEventListener('focus', restored, { signal: events.signal })
      document.addEventListener('visibilitychange', restored, { signal: events.signal })
      addEventListener('pagehide', this.exit)
      this.floor.display.elsewhere = true
      this.floor.floated(true)
      if (window) resize()
    } finally {
      if (this.drawn !== drawn) {
        events.abort()
        files.elsewhere = this.out
        drawn.close()
      }
    }
  }

  /** The window's own button acts on the element. */
  private pressed(play: boolean) {
    if (this.leaving || this.nudged || play === this.running) return
    this.running = play
    if (play) this.floor.play()
    else this.floor.pause()
  }

  private left(drawn: DrawnVideo, events: AbortController) {
    this.returned = this.drawn = undefined
    this.out = false
    this.floor.files.elsewhere = false
    this.floor.display.elsewhere = false
    removeEventListener('pagehide', this.exit)
    clearTimeout(this.nudged)
    this.nudged = 0
    events.abort()
    if (this.leaving) drawn.close()
    else {
      // Native Close can pause just after leaving. Back to Tab keeps playing.
      // Stop listening as soon as another source or window takes over.
      const { element } = drawn
      element.style.zIndex = '-1'
      const pause = () => this.pressed(false)
      element.addEventListener('pause', pause, { once: true })
      this.retire = () => {
        clearTimeout(timer)
        this.retire = undefined
        element.removeEventListener('pause', pause)
        drawn.close()
      }
      const timer = setTimeout(this.retire, 200)
    }
    this.watch(false)
    this.floor.floated(false)
  }

  // A paused tab can miss both the leave event and a change of focus.
  // Check ownership without rendering until the window actually goes away.
  private watch(paused: boolean) {
    if (paused === (this.idle !== undefined)) return
    clearInterval(this.idle)
    this.idle = undefined
    if (!paused) return
    this.idle = window.setInterval(() => {
      const video = this.streamed ?? this.drawn?.element
      if (video && !floating(video)) this.floor.wake()
    }, 500)
  }

  /** Bring the window up to date, once for each refresh of the player. */
  update() {
    const { video, files, active, audioOnly, look } = this.floor
    this.follow(video)
    if (this.open) this.watch(!active?.playing)
    const { drawn } = this
    if (!drawn || !this.out) return
    if (video || audioOnly || files.state === 'error') return void this.exit()
    const { element } = drawn
    // The browser can restore the tab without delivering the leave event.
    if (!floating(element)) return this.returned?.()
    const playing = active?.playing ?? false
    if (playing !== this.running) {
      this.running = playing
      if (playing) {
        clearTimeout(this.nudged)
        this.nudged = 0
        element.play().catch(() => {})
      } else element.pause()
    }
    drawn.style = look
    // Between two titles the last picture stays.
    if (!files.pictured) return
    // A filter draws in a task of its own right after the picture.
    queueMicrotask(() => {
      if (this.drawn !== drawn || !this.out) return
      if (drawn.update(files.presented) && !this.running) this.nudge(drawn)
    })
  }

  /** An element that is paused shows no new picture. Let it run until it has one. */
  private nudge(drawn: DrawnVideo) {
    const { element } = drawn
    clearTimeout(this.nudged)
    this.nudged = window.setTimeout(() => {
      this.nudged = 0
      if (!this.running) element.pause()
    }, 150)
    if (element.paused)
      element.play().then(
        () => {
          if (this.drawn === drawn) drawn.refresh()
        },
        () => {},
      )
  }

  /** A stream's own element can also float by a button of the browser. */
  private follow(video?: HTMLVideoElement) {
    const { captions } = this.floor
    const streamed = video && floating(video) ? video : undefined
    if (streamed !== this.streamed) {
      if (this.streamed) hideText(this.streamed)
      this.streamed = streamed
      this.shown = undefined
      // Assistive technology still reads them.
      captions.overlay.style.opacity = streamed ? '0' : ''
      this.floor.display.elsewhere = Boolean(streamed)
      if (streamed) addEventListener('pagehide', this.exit)
      else {
        removeEventListener('pagehide', this.exit)
        this.watch(false)
      }
      this.floor.floated(Boolean(streamed))
    }
    if (!streamed || this.shown === captions.active) return
    this.shown = captions.active
    mirrorText(streamed, this.shown)
  }

  readonly exit = async () => {
    this.retire?.()
    this.opening?.abort(new DOMException('Source closed.', 'AbortError'))
    this.opening = undefined
    const element = this.streamed ?? (this.out ? this.drawn?.element : undefined)
    if (!element) return
    this.leaving = true
    const gone = leave(element)
    // A stream's element belongs to a source that can be gone in a moment.
    if (this.streamed) this.follow()
    await gone
    if (this.drawn?.element === element && !floating(element)) this.returned?.()
  }
}

/** Whether a node is inside an element, also through the shadow trees between them. */
function contains(outer: Element, inner: Node): boolean {
  if (outer.contains(inner)) return true
  const root = inner.getRootNode()
  return root instanceof ShadowRoot && contains(outer, root.host)
}

function floating(video: HTMLVideoElement) {
  const root = video.getRootNode() as Document | ShadowRoot
  return root.pictureInPictureElement === video
}

async function leave(video: HTMLVideoElement) {
  if (floating(video)) await document.exitPictureInPicture()
}
