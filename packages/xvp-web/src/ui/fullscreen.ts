type Orientation = ScreenOrientation & { lock?: (to: string) => Promise<void> }

/** Until the browser has painted what changed. */
const painted = () =>
  new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)))

/** The selector of one element, so that a style sheet can change it and nothing else. */
function selector(element: Element): string {
  const parent = element.parentElement
  if (!parent) return ':root'
  return `${selector(parent)}>:nth-child(${[...parent.children].indexOf(element) + 1})`
}

/** The bars of the page that touch the top or the bottom of the window, as a selector. */
function bars() {
  const found = [2, innerHeight - 2].map((y) => {
    let element = document.elementFromPoint(innerWidth / 2, y)
    while (element && !/fixed|sticky/.test(getComputedStyle(element).position))
      element = element.parentElement
    return element && selector(element)
  })
  return found.filter(Boolean).join()
}

/**
 * Styles for the page behind the player. Its colors change without a fade, and it does not scroll.
 * Only the root or the body scrolls a page. The other one would become a scroller of its own,
 * and bars that stick to the window would lose their place.
 */
function behind(others: string) {
  const { overflow } = getComputedStyle(document.documentElement)
  const all = [':root', 'body', others].filter(Boolean).join()
  return (color: string) =>
    `${overflow === 'visible' ? 'body' : ':root'}{overflow:hidden!important}` +
    ':root{overscroll-behavior:none!important}' +
    `${all}{transition:none!important;${color}}`
}

/** Fullscreen, or the whole page on an iPhone, which has none for page elements. */
export class Fullscreen {
  /** Whether the page gives its place instead. In a frame that would change nothing. */
  private readonly fills =
    !document.fullscreenEnabled &&
    window === window.top &&
    matchMedia('(pointer: coarse)').matches &&
    'showPopover' in HTMLElement.prototype
  private sheet?: CSSStyleSheet
  private behind?: ReturnType<typeof behind>
  /** Whether a turn of the device started it. A turn back ends it. */
  private turned = false
  private readonly life = new AbortController()

  constructor(
    private readonly element: HTMLElement,
    private readonly stage: HTMLElement,
    private readonly options: {
      /** Whether the picture is wider than it is high. */
      wide(): boolean
      /** Whether a turn of the device should fill the screen now. */
      follows(): boolean
      changed(): void
      failed(): void
    },
  ) {
    const { signal } = this.life
    // The page can fill the screen with the whole element. The event of the stage arrives there too.
    element.addEventListener(
      'fullscreenchange',
      () => {
        if (!this.on) this.turned = false
        options.changed()
      },
      { signal },
    )
    // A phone that turns to a wide picture wants to see it large.
    screen.orientation?.addEventListener?.('change', () => this.turn(), { signal })
  }

  get available() {
    return document.fullscreenEnabled || this.fills
  }
  /** Whether it fills the page instead of the screen. */
  get filled() {
    return Boolean(this.sheet)
  }
  private get large() {
    return this.stage.matches(':fullscreen') || this.element.matches(':fullscreen')
  }
  get on() {
    return this.filled || this.large
  }

  toggle() {
    return this.on ? this.leave() : this.enter()
  }
  async leave() {
    this.turned = false
    if (this.sheet) await this.shrink()
    else if (this.large) await this.element.ownerDocument.exitFullscreen().catch(() => {})
  }
  private async enter() {
    if (this.fills) return this.fill()
    try {
      await this.stage.requestFullscreen({ navigationUI: 'hide' })
    } catch {
      return this.options.failed()
    }
    const orientation = screen.orientation as Orientation | undefined
    if (this.options.wide() && !this.turned && matchMedia('(pointer: coarse)').matches)
      await orientation?.lock?.('landscape').catch(() => {})
  }

  private turn() {
    const wide = screen.orientation.type.startsWith('landscape')
    if (wide && !this.on && this.options.follows()) {
      this.turned = true
      void this.enter()
    } else if (!wide && this.on && this.turned) void this.leave()
  }

  /**
   * Safari paints the area around its own bars in the color of what touches it, and keeps that
   * color for as long as this is there. So bars of the page turn black just before the player
   * covers them, and something that disappears is the last to touch the edges.
   */
  private async fill() {
    const { stage } = this
    const sheet = (this.sheet = new CSSStyleSheet())
    const others = bars()
    this.behind = behind(others)
    sheet.replaceSync(this.behind('background:#000!important'))
    document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet]
    this.options.changed()
    if (others) await painted()
    if (this.sheet !== sheet) return
    stage.popover = 'manual'
    stage.showPopover()
    stage.classList.add('filled')
    this.options.changed()
  }
  private async shrink() {
    const { stage, sheet } = this
    this.sheet = undefined
    // The page gets its own colors back while the player still covers it.
    sheet?.replaceSync(this.behind!(''))
    const blank = document.createElement('div')
    blank.id = 'blank'
    blank.popover = 'manual'
    if (stage.isConnected) {
      stage.after(blank)
      blank.showPopover()
    }
    if (stage.popover) stage.hidePopover()
    stage.removeAttribute('popover')
    stage.classList.remove('filled')
    this.options.changed()
    if (stage.isConnected) await painted()
    blank.remove()
    document.adoptedStyleSheets = document.adoptedStyleSheets.filter((other) => other !== sheet)
    // The page has another layout after a turn of the device.
    if (!this.on) stage.scrollIntoView({ block: 'nearest', behavior: 'instant' })
  }

  close() {
    void this.leave()
    this.life.abort()
  }
}
