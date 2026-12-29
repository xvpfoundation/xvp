import { address } from './dom'
import { nameOf, type Media } from './media'
import type { PlayerText } from './player'
import type { Row } from './menu'
import type { View } from './view'
import type { InterfaceWord, Words } from './words'

/** Subtitles that a viewer can choose: a track of the source, or a file beside it. */
type Choice = {
  label: string
  language: string
  index?: number
  file?: PlayerText
  /** For everybody, such as the words of an alien. */
  forced?: boolean
}

const SIZES = [0.75, 1, 1.25, 1.5, 2]
const SHADES = { solid: 1, strong: 0.8, light: 0.45, none: 0 }
const COLORS = {
  white: '255,255,255',
  yellow: '255,228,92',
  black: '0,0,0',
  red: '255,0,0',
  green: '0,255,0',
  blue: '0,0,255',
  cyan: '0,255,255',
  magenta: '255,0,255',
}
const FONTS = {
  sans: 'var(--xvp-font, system-ui, sans-serif)',
  serif: 'serif',
  mono: 'monospace',
  casual: 'cursive',
}
const EDGES = ['off', 'shadow', 'outline'] as const
const MAX_BYTES = 32 * 1024 * 1024

/** How the viewer likes to read. */
export interface Look {
  size: number
  color?: keyof typeof COLORS
  backColor: keyof typeof COLORS
  background: keyof typeof SHADES
  font: keyof typeof FONTS
  edge: (typeof EDGES)[number]
  authored: boolean
  /** Whether a screen reader reads each line as it appears. */
  aloud: boolean
}
export const plain: Look = {
  size: 1,
  color: undefined,
  backColor: 'black',
  background: 'strong',
  font: 'sans',
  edge: 'off',
  authored: true,
  aloud: false,
}

/** A name that people know, such as "Deutsch" for `de`. */
export function languageName(tag: string | undefined) {
  if (!tag || tag === 'und') return ''
  try {
    return new Intl.DisplayNames([tag], { type: 'language', fallback: 'none' }).of(tag) ?? ''
  } catch {
    return ''
  }
}

/** Track names without their formats, unless only those tell two tracks apart. */
export function shortNames(labels: readonly string[]) {
  const first = labels.map((label) => label.split(' · ')[0]!)
  return labels.map((label, i) => {
    if (first.filter((name) => name === first[i]).length < 2) return first[i]!
    return labels.filter((other) => other === label).length < 2 ? label : `${label} (${i + 1})`
  })
}

/** The name of a track with what is special about it, unless the name says so. */
export function noted(
  name: string,
  track: { description?: boolean; machineGenerated?: boolean; translation?: boolean },
  words: Words,
) {
  const notes = [
    track.description && words.say('description'),
    track.machineGenerated && words.say('generated'),
    track.translation && words.say('translation'),
  ].filter((note) => note && !name.toLowerCase().includes(note.toLowerCase()))
  return name + (notes.length ? ` (${notes.join(words.rtl ? '، ' : ', ')})` : '')
}

/** Whether a file of the page is in this language. The SDK knows it for the tracks. */
const speaks = (language: string, tag: string) => {
  const [mine] = language.toLowerCase().split('-')
  const [theirs] = tag.toLowerCase().split('-')
  return Boolean(mine) && mine === theirs
}

/** The subtitles of the open title: which there are, which show, and how they look. */
export class Subtitles {
  look = { ...plain }
  private delay = 0
  /** Files of the page, and those that the viewer adds. */
  private files: PlayerText[] = []
  /** Null if somebody turned all of them off. */
  private chosen?: Choice | null
  /** The ones to turn back on. */
  private last?: Choice
  private secondFile?: Choice
  private lastPair?: { first: Choice; second: Choice }
  /** What the viewer decided for this and the next titles: a language, or only the ones for
   * everybody. */
  wish?: string | null
  private asked = 0
  private reading?: AbortController

  constructor(
    private readonly view: View,
    private readonly media: Media,
    private readonly words: () => Words,
    private readonly tell: (message: string) => void,
    private readonly changed: () => void,
  ) {
    view.picker.addEventListener('change', () => {
      const [file] = view.picker.files ?? []
      view.picker.value = ''
      if (file) void this.add({ source: file })
    })
  }

  get list(): Choice[] {
    const { player, ready } = this.media
    const tracks = ready ? player!.subtitles.list : []
    const names = shortNames(tracks.map((track) => track.label))
    return [
      ...tracks.map((track, i) => ({
        label: noted(names[i]!, track, this.words()),
        language: track.language,
        index: track.index,
        forced: track.forced,
      })),
      ...this.files.map((file) => ({
        label: file.label || languageName(file.language) || (file.language ?? nameOf(file)) || '—',
        language: file.language ?? '',
        file,
      })),
    ]
  }
  /** The subtitles on the screen. */
  get current() {
    const { player, ready } = this.media
    if (this.chosen?.file) return this.chosen
    const index = ready ? player!.subtitles.selected : null
    return index === null ? undefined : this.list.find((choice) => choice.index === index)
  }
  private get second() {
    const index = this.media.player?.subtitles.second
    return index == null ? this.secondFile : this.list.find((choice) => choice.index === index)
  }
  /** Whether they are on. The ones for everybody only count if there are no others. */
  get on() {
    const { current, list } = this
    return (
      current !== undefined &&
      (!current.forced || !!this.second || list.every(({ forced }) => forced))
    )
  }
  get label() {
    return this.current?.label ?? this.words().say('off')
  }

  /** Another title has its turn, with these files beside it. */
  offer(files: readonly PlayerText[]) {
    this.reading?.abort()
    this.asked++
    this.files = [...files]
    this.chosen = this.last = undefined
    this.secondFile = this.lastPair = undefined
    this.delay = 0
  }
  /** The title is open. Show what the page or the viewer wants. */
  begin() {
    this.style()
    const { list, wish, chosen } = this
    if (chosen === null) return void this.select(undefined)
    // The same title in another size goes on with the same subtitles.
    const same = list.find(({ index, file }) => index === chosen?.index && file === chosen?.file)
    if (chosen && same) return void this.select(same, this.second)
    const choice =
      (wish && this.suited([wish])) ||
      (wish !== null && list.find(({ file }) => file?.default)) ||
      this.track(navigator.languages, true)
    if (choice) void this.select(choice)
  }

  /** Turn them off, or the last ones back on. The ones for everybody stay. */
  async toggle() {
    const { list, current, lastPair } = this
    const always = this.track(navigator.languages, true)
    if (this.on && current) {
      const second = this.second
      this.lastPair = second && { first: current, second }
      if (current.forced && second && !second.forced) return this.chooseSecond()
      return this.choose(always?.index === current.index ? undefined : always)
    }
    const last = lastPair?.first ?? this.last
    const same = list.find(({ index, file }) => last && index === last.index && file === last.file)
    const other = list.find(({ forced }) => !forced)
    this.lastPair = undefined
    if (lastPair && current?.forced && current.index === lastPair.first.index)
      return this.chooseSecond(lastPair.second)
    return this.choose(
      same ?? this.suited(navigator.languages) ?? other ?? always ?? list[0],
      lastPair?.second,
    )
  }
  /** The first of these languages that there is, in the source or in a file beside it. */
  private suited(languages: readonly string[]) {
    const found = (tag: string) =>
      this.track([tag]) ?? this.list.find(({ language, file }) => file && speaks(language, tag))
    return languages.map(found).find(Boolean)
  }
  private track(languages: readonly string[], forced = false) {
    const { player, ready } = this.media
    const track = ready ? player!.subtitles.preferred(languages, forced) : undefined
    return track && this.list.find(({ index }) => index === track.index)
  }
  private async choose(choice: Choice | undefined, second?: Choice) {
    this.wish = choice && !choice.forced ? choice.language || undefined : null
    await this.select(choice, second)
  }

  private async select(choice: Choice | undefined, second?: Choice) {
    this.reading?.abort()
    const asked = ++this.asked
    const { player, ready } = this.media
    if (!player || !ready) {
      this.chosen = choice ?? null
      return
    }
    const { subtitles } = player
    this.last = [choice, this.current].find((one) => one && !one.forced) ?? this.last
    try {
      if (choice?.file) {
        const text = await this.read(choice.file)
        if (asked !== this.asked) return
        subtitles.load(text, undefined, choice.language || undefined)
        subtitles.select(null)
      } else {
        subtitles.load(null)
        subtitles.selectSecond(null)
        subtitles.select(choice?.index ?? null)
      }
      this.chosen = choice ?? null
      this.secondFile = undefined
      if (
        second &&
        this.secondChoices().some((one) => one.index === second.index && one.file === second.file)
      )
        return this.chooseSecond(second)
    } catch {
      if (asked !== this.asked) return
      this.files = this.files.filter((file) => file !== choice?.file)
      this.tell(this.words().say('unreadable'))
    }
    this.changed()
  }
  private async read({ source }: PlayerText) {
    if (!address(source)) {
      if (source.size > MAX_BYTES) throw new RangeError('Subtitles exceed 32 MiB.')
      return source.arrayBuffer()
    }
    this.reading = new AbortController()
    const answer = await fetch(source, { signal: this.reading.signal })
    if (!answer.ok || !answer.body) throw new Error('No subtitles there.')
    // A server can omit the length or give the size before decompression.
    let bytes = 0
    const limited = new TransformStream<Uint8Array, Uint8Array>({
      transform(chunk, controller) {
        bytes += chunk.byteLength
        if (bytes > MAX_BYTES) throw new RangeError('Subtitles exceed 32 MiB.')
        controller.enqueue(chunk)
      },
    })
    return new Response(answer.body.pipeThrough(limited)).arrayBuffer()
  }

  /** Show another file. */
  async add(text: PlayerText) {
    const file = text.source
    const existing = this.files.find(
      ({ source }) =>
        source === file ||
        (file instanceof File &&
          source instanceof File &&
          source.name === file.name &&
          source.size === file.size &&
          source.lastModified === file.lastModified),
    )
    if (existing) text = existing
    else this.files.push(text)
    await this.choose(this.list.find((choice) => choice.file === text))
  }

  restore(saved: Partial<Look>) {
    const { size, color, backColor, background, font, edge, authored, aloud } = saved
    if (size && SIZES.includes(size)) this.look.size = size
    if (typeof color === 'string' && Object.hasOwn(COLORS, color)) this.look.color = color
    if (typeof backColor === 'string' && Object.hasOwn(COLORS, backColor))
      this.look.backColor = backColor
    if (typeof background === 'string' && Object.hasOwn(SHADES, background))
      this.look.background = background
    if (typeof font === 'string' && Object.hasOwn(FONTS, font)) this.look.font = font
    if (edge && EDGES.includes(edge)) this.look.edge = edge
    if (typeof authored === 'boolean') this.look.authored = authored
    if (typeof aloud === 'boolean') this.look.aloud = aloud
  }

  style() {
    const { player } = this.media
    const { color, backColor, background, font, edge, authored, aloud } = this.look
    const shade = SHADES[background]
    // Readable on a phone, and not huge on a television.
    const size = `calc(clamp(15px, 2.55cqw, 42px) * ${this.look.size})`
    this.view.screen.style.setProperty('--caption', size)
    player?.subtitles.setStyle({
      size,
      color: color && `rgb(${COLORS[color]})`,
      background:
        backColor === 'black' && background === 'strong'
          ? undefined
          : `rgba(${COLORS[backColor]},${shade})`,
      font: FONTS[font],
      edge,
      authored,
      announce: aloud,
    })
  }
  private restyle(change: Partial<Look>) {
    Object.assign(this.look, change)
    this.style()
    this.changed()
    // Preview the choice in a gap. The next cue replaces this sample.
    if (!Object.hasOwn(change, 'aloud') || change.size) this.preview()
  }

  private preview() {
    const overlay = this.view.screen.querySelector('[data-xvp-captions]')
    if (
      !overlay ||
      this.media.player?.playback.activeCues.length ||
      overlay.querySelector('canvas')
    )
      return
    overlay.querySelector('[data-xvp-sample]')?.remove()
    const sample = overlay.appendChild(document.createElement('span'))
    sample.dataset.xvpSample = ''
    sample.setAttribute('aria-hidden', 'true')
    sample.style.cssText = 'background:var(--caption-background);padding-inline:.25em'
    sample.textContent = this.words().say('subtitles')
    setTimeout(() => sample.remove(), 2000)
  }

  private secondChoices() {
    const subtitles = this.media.ready && this.media.player?.subtitles
    if (!subtitles || !subtitles.canLoadSecond) return []
    const { availableSecond } = subtitles
    const source = this.current?.file?.source
    return this.list.filter(({ index, file }) => {
      if (!file) return availableSecond.some((track) => track.index === index)
      const other = file.source
      if (
        other === source ||
        (address(other) && address(source) && String(other) === String(source))
      )
        return false
      return !/\.sup(?:[?#]|$)/i.test(other instanceof File ? other.name : String(other))
    })
  }

  private async chooseSecond(choice?: Choice) {
    this.reading?.abort()
    const asked = ++this.asked
    const subtitles = this.media.player?.subtitles
    if (!subtitles) return
    try {
      if (choice?.file) {
        const text = await this.read(choice.file)
        if (asked !== this.asked) return
        subtitles.loadSecond(text, undefined, choice.language || undefined)
      } else subtitles.selectSecond(choice?.index ?? null)
      this.secondFile = choice?.file ? choice : undefined
    } catch {
      if (asked !== this.asked) return
      this.tell(this.words().say('unreadable'))
    }
    this.changed()
  }

  private secondLanguage(): Row[] {
    const choices = this.secondChoices()
    if (!choices.length) return []
    const off = this.words().say('off')
    const { second } = this
    const selected = choices.find((one) => one.index === second?.index && one.file === second?.file)
    const row = (choice?: Choice): Row => ({
      label: choice?.label ?? off,
      checked: choice === selected,
      run: () => void this.chooseSecond(choice),
    })
    return [
      {
        label: this.words().say('secondLanguage'),
        value: selected?.label ?? off,
        items: () => [row(), ...choices.map(row)],
      },
    ]
  }

  /** The page of the settings menu. */
  rows(): Row[] {
    const words = this.words()
    const { current, look } = this
    const same = (choice: Choice) =>
      choice.index === current?.index && choice.file === current?.file && Boolean(current)
    const off = {
      label: words.say('off'),
      checked: !current,
      run: () => void this.choose(undefined),
    }
    const choice = <K extends InterfaceWord>(
      name: string,
      options: readonly K[],
      now: K,
      set: (to: K) => void,
    ) =>
      options.map((option) => ({
        label: words.say(option),
        checked: option === now,
        run: () => set(option),
        id: name,
      }))
    const colors = Object.keys(COLORS) as (keyof typeof COLORS)[]
    const shades = Object.keys(SHADES) as (keyof typeof SHADES)[]
    const fonts = Object.keys(FONTS) as (keyof typeof FONTS)[]
    return [
      off,
      ...this.list.map((one) => ({
        label: one.label,
        checked: same(one),
        run: () => void this.choose(one),
      })),
      ...this.secondLanguage(),
      {
        symbol: 'add',
        label: words.say('addSubtitles'),
        apart: true,
        run: () => this.view.picker.click(),
      },
      {
        symbol: 'letters',
        label: words.say('size'),
        value: words.percent(look.size),
        step: (by) => {
          const next = SIZES[SIZES.indexOf(look.size) + by]
          if (next) this.restyle({ size: next })
        },
      },
      ...(this.media.player?.subtitles.hasStyles
        ? [
            {
              label: words.say('authored'),
              checked: look.authored,
              toggle: true,
              run: () => this.restyle({ authored: !look.authored }),
            },
          ]
        : []),
      {
        symbol: 'drop',
        label: words.say('color'),
        value: words.say(look.color ?? 'white'),
        items: () =>
          choice('color', colors, look.color ?? 'white', (color) => this.restyle({ color })),
      },
      {
        symbol: 'drop',
        label: words.say('backColor'),
        value: words.say(look.backColor),
        items: () =>
          choice('backColor', colors, look.backColor, (backColor) => this.restyle({ backColor })),
      },
      {
        symbol: 'contrast',
        label: words.say('background'),
        value: words.say(look.background),
        items: () =>
          choice('background', shades, look.background, (background) =>
            this.restyle({ background }),
          ),
      },
      {
        symbol: 'letters',
        label: words.say('font'),
        value: words.say(look.font),
        items: () => choice('font', fonts, look.font, (font) => this.restyle({ font })),
      },
      {
        label: words.say('edge'),
        value: words.say(look.edge),
        items: () => choice('edge', EDGES, look.edge, (edge) => this.restyle({ edge })),
      },
      {
        label: words.say('reset'),
        run: () => this.restyle({ ...plain, aloud: look.aloud }),
      },
      ...(current
        ? [
            {
              symbol: 'clock' as const,
              label: words.say('delay'),
              value: words.offset(this.delay),
              step: (by: -1 | 1) => {
                this.delay = Math.round((this.delay + by * 0.1) * 10) / 10
                this.media.player?.subtitles.setDelay(this.delay)
              },
            },
          ]
        : []),
      {
        symbol: 'speech',
        label: words.say('aloud'),
        checked: look.aloud,
        toggle: true,
        run: () => this.restyle({ aloud: !look.aloud }),
      },
    ]
  }
}
