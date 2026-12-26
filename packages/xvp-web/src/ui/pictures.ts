import { readCues, type Cue } from './cues'
import type { Media } from './media'

const SIZE = 240
const KEPT = 80

type Picture = HTMLCanvasElement

function draw(
  image: CanvasImageSource,
  width: number,
  height: number,
  from = [0, 0, width, height],
) {
  const canvas = document.createElement('canvas')
  canvas.width = width
  canvas.height = height
  const [x, y, w, h] = from as [number, number, number, number]
  canvas.getContext('2d')!.drawImage(image, x, y, w, h, 0, 0, width, height)
  return canvas
}

/** Small pictures for the timeline: those that the page offers, or from the video itself.
 * One is prepared at a time, beside playback, and a newer position waits for it instead of
 * canceling it, so that a moving pointer still gets pictures. */
export class Pictures {
  private readonly made = new Map<number, Picture>()
  private readonly sheets = new Map<string, Promise<HTMLImageElement>>()
  private board: readonly Cue[] | undefined
  private base = ''
  private work = new AbortController()
  private busy = false
  private failures = 0
  private wanted?: number

  constructor(
    private readonly media: Media,
    private readonly show: (picture: Picture) => void,
  ) {}

  /** Another title is open, with a WebVTT file of its pictures perhaps. */
  reset(board?: string) {
    this.work.abort()
    const { signal } = (this.work = new AbortController())
    this.made.clear()
    this.sheets.clear()
    this.busy = false
    this.failures = 0
    this.board = this.wanted = undefined
    if (!board) return
    this.base = board
    this.board = []
    fetch(board, { signal })
      .then((answer) => (answer.ok ? answer.text() : ''))
      .then((text) => {
        if (!signal.aborted) this.board = readCues(text)
      })
      // Without them the video has pictures of its own.
      .catch(() => {
        if (!signal.aborted) this.board = undefined
      })
  }

  get available() {
    if (this.board?.length) return true
    const { media } = this
    return media.ready && !media.live && this.failures <= 2 && media.player!.canThumbnail
  }

  /** The picture for a time, if it is there already. If not, `show` gets it. */
  at(seconds: number) {
    if (!this.available) return undefined
    const key = this.board?.length
      ? this.board.findLastIndex((cue) => cue.start <= seconds)
      : this.slot(seconds)
    this.wanted = key
    const known = this.made.get(key)
    if (!known) void this.prepare()
    return known
  }
  /** Any picture stands in until the first one is there. */
  get none() {
    return !this.made.size
  }
  forget() {
    this.wanted = undefined
  }

  // Neighboring positions share a picture, so a sweep stays cheap.
  private slot(seconds: number) {
    const step = Math.max(0.5, this.media.duration / 160)
    return Math.round(seconds / step) * step
  }

  private async prepare() {
    if (this.busy || this.wanted === undefined || !this.available) return
    this.busy = true
    const key = this.wanted
    const { signal } = this.work
    const begun = performance.now()
    try {
      const picture = await (this.board?.length ? this.cut(key) : this.decode(key, signal))
      if (signal.aborted) return
      this.failures = 0
      this.made.set(key, picture)
      for (const oldest of this.made.keys()) {
        if (this.made.size <= KEPT) break
        this.made.delete(oldest)
      }
      // Until its own picture is there, a position shows its neighbor's.
      if (this.wanted !== undefined) this.show(this.made.get(this.wanted) ?? picture)
    } catch {
      if (!signal.aborted) this.failures++
    }
    // Playback comes first. Leave its decoder as much time as this took.
    const rest = this.media.wanted ? Math.min(400, performance.now() - begun) : 0
    if (rest && !this.board?.length) await new Promise((done) => setTimeout(done, rest))
    if (signal.aborted) return
    this.busy = false
    if (this.wanted !== undefined && !this.made.has(this.wanted)) void this.prepare()
  }

  private async decode(seconds: number, signal: AbortSignal) {
    const { media } = this
    const last = Math.max(0, media.duration - 0.05)
    const blob = await media.player!.thumbnail(Math.min(seconds, last), SIZE, signal)
    const image = await createImageBitmap(blob)
    const picture = draw(image, image.width, image.height)
    image.close()
    return picture
  }

  /** Cut a picture out of its sheet, such as `pictures.jpg#xywh=0,90,160,90`. */
  private async cut(index: number) {
    const url = new URL(this.board![index]?.text ?? '', this.base)
    const [x, y, width, height] = (/xywh=(?:pixel:)?([\d,]+)/.exec(url.hash)?.[1] ?? '')
      .split(',')
      .map(Number)
    url.hash = ''
    let sheet = this.sheets.get(url.href)
    if (!sheet) {
      const image = new Image()
      image.src = url.href
      sheet = image.decode().then(() => image)
      this.sheets.set(url.href, sheet)
    }
    const image = await sheet
    return width && height
      ? draw(image, width, height, [x!, y!, width, height])
      : draw(image, image.naturalWidth, image.naturalHeight)
  }
}
