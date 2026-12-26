import { version } from '../../package.json'
import { h, hide, icon, write } from './dom'
import type { Media } from './media'
import type { View } from './view'
import type { InterfaceWord, Words } from './words'

/** Numbers for whoever wants to know how the player is doing. */
export class Statistics {
  private readonly fields = new Map<InterfaceWord, { name: HTMLElement; value: HTMLElement }>()
  private due = 0

  constructor(
    private readonly view: View,
    private readonly media: Media,
    private readonly words: () => Words,
    private readonly changed: () => void,
  ) {}

  get shown() {
    return !this.view.statistics.hidden
  }
  toggle() {
    if (!this.shown) this.build()
    hide(this.view.statistics, this.shown)
    this.due = 0
    this.update()
    this.changed()
  }

  private build() {
    const words = this.words()
    const close = h('button', { type: 'button', part: 'button', 'aria-label': words.say('close') })
    close.append(icon('close'))
    close.addEventListener('click', () => this.toggle())
    const list = h('dl', {}, h('dt', {}, 'XVP'), h('dd', {}, version))
    this.fields.clear()
    for (const word of [
      'format',
      'reader',
      'decoder',
      'shown',
      'dropped',
      'ahead',
      'behind',
      'stalls',
    ] as const) {
      const field = { name: h('dt', {}, words.say(word)), value: h('dd') }
      this.fields.set(word, field)
      list.append(field.name, field.value)
    }
    this.view.statistics.replaceChildren(list, close)
  }

  update(now = performance.now()) {
    if (!this.shown || now < this.due) return
    this.due = now + 500
    const { media } = this
    const { player, position } = media
    const { summary, reader, decoder, presented, dropped, liveOffset, audioOnly, contentFps } =
      media.now ?? {}
    const words = this.words()
    const time = (seconds?: number) =>
      seconds === undefined
        ? undefined
        : words.say('seconds', { count: Math.max(0, Math.round(seconds * 10) / 10) })
    const loaded = player?.buffered.find(
      ({ start, end }) => start <= position + 0.1 && end > position,
    )
    const pictures =
      presented && contentFps ? `${presented} · ${Math.round(contentFps)} fps` : presented
    const values: Partial<Record<InterfaceWord, string | number>> = {
      format: summary,
      reader,
      decoder,
      shown: audioOnly ? undefined : pictures,
      dropped: audioOnly ? undefined : dropped,
      ahead: time(loaded && loaded.end - position),
      behind: media.live ? time(liveOffset) : undefined,
      stalls: player?.qualityReport()?.stalls,
    }
    for (const [word, { name, value }] of this.fields) {
      const text = String(values[word] ?? '')
      write(value, text)
      hide(name, !text)
      hide(value, !text)
    }
  }
}
