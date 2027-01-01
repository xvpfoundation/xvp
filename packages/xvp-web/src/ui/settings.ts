import type {
  DynamicRange,
  EqualizerPreset,
  Rendition,
  RepeatMode,
  TrackKind,
  VideoStyle,
} from '../sdk'
import { clock } from './clock'
import type { IconName } from './icons'
import { heights, type Media } from './media'
import type { Page, Row } from './menu'
import type { SettingsItem } from './player'
import { noted, shortNames, type Subtitles } from './subtitles'
import type { Words } from './words'

const SPEEDS = [0.25, 0.5, 0.75, 1, 1.25, 1.5, 2, 2.5, 3]
const ZOOMS = [1, 1.25, 1.5, 2, 3]
const EQUALIZERS = ['flat', 'voice', 'bass', 'treble'] as const
const FITS = ['contain', 'cover', 'fill'] as const
const ASPECTS = { '4:3': 4 / 3, '16:9': 16 / 9, '21:9': 21 / 9 }
/** Speech comes forward, and nothing wakes the neighbors. */
const NIGHT: DynamicRange = { thresholdDb: -30, ratio: 4, releaseMs: 250 }
const ORIGINAL = {
  fit: 'contain' as NonNullable<VideoStyle['fit']>,
  aspectRatio: undefined as number | undefined,
  rotation: 0,
  mirror: false,
  zoom: 1,
  brightness: 1,
  contrast: 1,
  saturation: 1,
}

/** What people call a track, without its format. */
const nameOf = ({ label, language }: Rendition) => label.split(' · ')[0] + '\n' + language

const within = (value: number, low: number, high: number) =>
  Math.round(Math.min(high, Math.max(low, value)) * 100) / 100

export interface Deeds {
  /** What the page adds to the menu, or takes away. */
  edit(items: SettingsItem[]): SettingsItem[]
  chapters(): readonly { readonly start: number; readonly title: string }[]
  readonly statistics: { readonly shown: boolean; toggle(): void }
  /** Explain the keys, where there are any. */
  shortcuts?: () => void
  /** Save the picture on the screen as a file. */
  save(): void
  tell(message: string): void
  changed(): void
}

/** What the viewer can change, and the pages of the menu that show it. */
export class Settings {
  repeat: RepeatMode = 'off'
  private voices = false
  private night = false
  private equalizer: EqualizerPreset = 'flat'
  private delay = 0
  private style = { ...ORIGINAL }
  /** The sound track that the viewer chose, for this and the next titles. */
  private track?: Rendition

  constructor(
    private readonly media: Media,
    private readonly subtitles: Subtitles,
    private readonly words: () => Words,
    private readonly act: Deeds,
  ) {}

  get speed() {
    return this.media.speed
  }
  set speed(rate: number) {
    this.media.speed = rate
  }

  /** Another title has its turn. What belongs to one title alone starts anew. */
  reset() {
    this.delay = 0
    this.style = { ...ORIGINAL }
  }
  /** The title is open. Give it what the viewer chose, also in another size. */
  begin() {
    this.setSpeed(this.speed)
    this.setRepeat(this.repeat)
    this.restyle()
    const track = this.liked()
    if (track && !track.selected) void this.select('audio', track.index)
    else this.tune()
  }
  /** The track of this title that is like the chosen one: the same, or the same language. */
  private liked() {
    const { track, media } = this
    if (!track) return undefined
    const tracks = media.player!.tracks.list.filter(({ kind }) => kind === 'audio')
    const same = tracks.filter((one) => nameOf(one) === nameOf(track))
    const { index, language } = track
    return (
      same.find((one) => one.index === index) ??
      same[0] ??
      tracks.find((one) => language && language !== 'und' && one.language === language)
    )
  }

  setSpeed(rate: number) {
    this.speed = rate
    const { player, ready } = this.media
    if (player && ready && this.paced) player.playbackRate = this.speed
    this.act.changed()
  }
  faster(steps: -1 | 1) {
    const next =
      steps > 0
        ? SPEEDS.find((rate) => rate > this.speed)
        : SPEEDS.findLast((rate) => rate < this.speed)
    if (next) this.setSpeed(next)
  }
  setRepeat(mode: RepeatMode) {
    this.repeat = mode
    const { player, ready, live, duration, titles } = this.media
    if (!player) return
    if (titles.length > 1) player.queue.repeat = mode
    else if (ready && !live && duration > 0)
      player.setLoop(mode === 'off' ? null : { start: 0, end: duration })
  }
  /** Fill the player with the picture, or show all of it. */
  spread(on: boolean) {
    this.style.fit = on ? 'cover' : 'contain'
    this.restyle()
  }

  /** A camera without a past has only one speed. */
  private get paced() {
    return this.media.ready && Boolean(this.media.range)
  }
  /** Whether XVP decodes the sound, and can change it. */
  private get channels() {
    const { player, now, ready } = this.media
    return (ready && now!.managed && player!.info?.channels) || 0
  }
  /** Give the sound what differs from the original. Every change costs a moment. */
  private tune() {
    if (!this.channels) return
    const { sound } = this.media.player!
    if (this.voices && this.channels === 2) sound.setDialogueBoost(6)
    if (this.night) sound.setDynamicRange(NIGHT)
    if (this.equalizer !== 'flat') sound.setEqualizer(this.equalizer)
    if (this.delay) sound.setDelay(this.delay)
  }
  private restyle() {
    const { player, ready, audioOnly } = this.media
    if (player && ready && !audioOnly) player.picture.setStyle(this.style as VideoStyle)
  }

  private async select(kind: TrackKind, index: number | null) {
    const { player, turn } = this.media
    try {
      await player!.tracks.select(kind, index)
    } catch (error) {
      if (turn === this.media.turn && (error as Error).name !== 'AbortError')
        this.act.tell(this.words().say('noTrack'))
    }
    // Another track starts without the changes to the one before it.
    if (turn === this.media.turn && kind === 'audio') this.tune()
    this.act.changed()
  }

  /** The first page of the menu. */
  root(): Page {
    const words = this.words()
    const { media, subtitles, act } = this
    const chapters = act.chapters()
    const rows: (Row | false | undefined)[] = [
      this.playlist(),
      this.quality(),
      this.paced && {
        id: 'speed',
        symbol: 'speed',
        label: words.transport.speed,
        value: words.speed(this.speed),
        items: () => this.speeds(),
      },
      this.sound(),
      media.ready && {
        id: 'subtitles',
        symbol: 'captions',
        label: words.say('subtitles'),
        value: subtitles.label,
        items: () => subtitles.rows(),
      },
      chapters.length > 1 && {
        id: 'chapters',
        symbol: 'chapters',
        label: words.say('chapters'),
        items: () =>
          chapters.map(({ title, start }) => ({
            label: title,
            value: clock(start),
            run: () => media.seek(start),
          })),
      },
      { id: 'more', symbol: 'more', label: words.say('more'), items: () => this.more() },
    ]
    return { title: words.say('settings'), rows: act.edit(rows.filter((row) => !!row)) }
  }

  private playlist(): Row | undefined {
    const { media } = this
    const { titles } = media
    if (titles.length < 2) return undefined
    const words = this.words()
    return {
      id: 'playlist',
      symbol: 'list',
      label: words.say('playlist'),
      value: words.say('place', { at: media.index + 1, count: titles.length }),
      items: () =>
        titles.map((label, index) => ({
          label,
          checked: index === media.index,
          run: () => media.goTo(index),
        })),
    }
  }

  /** The sizes that the page offers, the levels of a stream, or the angles of a file. */
  private quality(): Row | undefined {
    const { media } = this
    const words = this.words()
    const auto = words.say('auto')
    const row = { id: 'quality', symbol: 'quality' as const, label: words.say('quality') }
    const sizes = media.items.length === 1 ? heights(media.item) : []
    if (sizes.length) {
      const name = (height: number) => height + 'p' + (height === 2160 ? ' 4K' : '')
      const { height, playing } = media
      return {
        ...row,
        value: height ? name(height) : playing ? auto + ' · ' + name(playing) : auto,
        items: () => [
          { label: auto, checked: !media.height, run: () => media.resize() },
          ...sizes.map((size) => ({
            label: name(size),
            checked: size === media.height,
            run: () => media.resize(size),
          })),
        ],
      }
    }
    if (!media.ready) return undefined
    const tracks = media.player!.tracks.list.filter(({ kind }) => kind === 'video')
    if (tracks.length < 2) return undefined
    const name = ({ label, bandwidth, videoRange }: Rendition) =>
      (label || Math.round(bandwidth / 1000) + ' kbps') +
      (videoRange && videoRange !== 'SDR' ? ' · HDR' : '')
    const choose = (track: Rendition, checked = false) => ({
      label: name(track),
      checked,
      run: () => void this.select('video', track.index),
    })
    const playing = tracks.find((track) => track.selected)
    if (!media.now!.reader)
      return {
        ...row,
        label: words.say('angle'),
        value: playing && name(playing),
        items: () => tracks.map((track) => choose(track, track.selected)),
      }
    const pinned = tracks.find((track) => track.pinned)
    return {
      ...row,
      value: pinned ? name(pinned) : playing ? auto + ' · ' + name(playing) : auto,
      items: () => [
        { label: auto, checked: !pinned, run: () => void this.select('video', null) },
        ...tracks
          .toSorted((a, b) => b.bandwidth - a.bandwidth)
          .map((track) => choose(track, track.pinned)),
      ],
    }
  }

  private speeds(): Row[] {
    const words = this.words()
    return [
      {
        symbol: 'speed',
        label: words.transport.speed,
        value: words.speed(this.speed),
        step: (by) => this.setSpeed(within(this.speed + by * 0.05, 0.25, 3)),
      },
      ...SPEEDS.map((rate) => ({
        label: words.speed(rate),
        checked: rate === this.speed,
        run: () => this.setSpeed(rate),
      })),
    ]
  }

  private sound(): Row | undefined {
    const { media } = this
    if (!media.ready) return undefined
    const words = this.words()
    const list = () => {
      const tracks = media.player!.tracks.list.filter(({ kind }) => kind === 'audio')
      const names = shortNames(
        tracks.map((track) => track.label || Math.round(track.bandwidth / 1000) + ' kbps'),
      )
      const heard = tracks.find((track) => track.pinned) ?? tracks.find((track) => track.selected)
      return tracks.map((track, i) => ({
        label: noted(names[i]!, track, words),
        checked: track === heard,
        run: () => {
          this.track = track
          void this.select('audio', track.index)
        },
      }))
    }
    const several = list().length > 1
    if (!several && !this.channels) return undefined
    return {
      id: 'sound',
      symbol: 'sound',
      label: words.say('sound'),
      value: several ? list().find((track) => track.checked)?.label : undefined,
      items: () => [...(several ? list() : []), ...this.changes(several)],
    }
  }
  /** What XVP can do to the sound that it decodes. */
  private changes(apart: boolean): Row[] {
    if (!this.channels) return []
    const words = this.words()
    const { sound } = this.media.player!
    const rows: (Row | false)[] = [
      this.channels === 2 && {
        symbol: 'voice',
        label: words.say('voices'),
        checked: this.voices,
        toggle: true,
        run: () => {
          this.voices = !this.voices
          sound.setDialogueBoost(this.voices ? 6 : null)
        },
      },
      {
        symbol: 'night',
        label: words.say('night'),
        checked: this.night,
        toggle: true,
        run: () => {
          this.night = !this.night
          sound.setDynamicRange(this.night ? NIGHT : null)
        },
      },
      {
        symbol: 'activity',
        label: words.say('equalizer'),
        value: words.say(this.equalizer),
        items: () =>
          EQUALIZERS.map((preset) => ({
            label: words.say(preset),
            checked: preset === this.equalizer,
            run: () => {
              this.equalizer = preset
              sound.setEqualizer(preset)
            },
          })),
      },
      {
        symbol: 'clock',
        label: words.say('soundDelay'),
        value: words.offset(this.delay),
        step: (by) => {
          this.delay = within(this.delay + by * 0.05, -0.2, 0.2)
          sound.setDelay(this.delay)
        },
      },
    ]
    const offered = rows.filter((row) => !!row)
    if (apart) offered[0]!.apart = true
    return offered
  }

  private more(): Row[] {
    const words = this.words()
    const { media, act } = this
    const seen = media.ready && !media.audioOnly
    const rows: (Row | false)[] = [
      this.loop(),
      seen && {
        id: 'picture',
        symbol: 'picture',
        label: words.say('picture'),
        items: () => this.picture(),
      },
      seen && { id: 'save', symbol: 'save', label: words.say('save'), run: () => act.save() },
      {
        id: 'statistics',
        symbol: 'activity',
        label: words.say('statistics'),
        checked: act.statistics.shown,
        toggle: true,
        run: () => act.statistics.toggle(),
      },
      Boolean(act.shortcuts) &&
        matchMedia('(any-pointer: fine)').matches && {
          id: 'shortcuts',
          symbol: 'keyboard',
          label: words.say('shortcuts'),
          run: act.shortcuts,
        },
    ]
    return rows.filter((row) => !!row)
  }

  private loop(): Row | false {
    const { media } = this
    if (media.live) return false
    const words = this.words()
    const row = { id: 'loop', symbol: 'loop' as const, label: words.say('loop') }
    if (media.titles.length < 2)
      return {
        ...row,
        checked: this.repeat !== 'off',
        toggle: true,
        run: () => this.setRepeat(this.repeat === 'off' ? 'one' : 'off'),
      }
    const names = {
      off: words.say('flat'),
      one: words.say('thisTitle'),
      all: words.say('allTitles'),
    }
    return {
      ...row,
      value: names[this.repeat],
      items: () =>
        (Object.keys(names) as RepeatMode[]).map((mode) => ({
          label: names[mode],
          checked: mode === this.repeat,
          run: () => this.setRepeat(mode),
        })),
    }
  }

  private picture(): Row[] {
    const words = this.words()
    const { style } = this
    const change = (part: Partial<typeof ORIGINAL>) => {
      Object.assign(style, part)
      this.restyle()
    }
    const share = (name: 'brightness' | 'contrast' | 'saturation', symbol: IconName): Row => ({
      symbol,
      label: words.say(name),
      value: words.percent(style[name]),
      step: (by) => change({ [name]: within(style[name] + by * 0.1, 0, 2) }),
    })
    const shapes = Object.entries(ASPECTS)
    const original = words.say('original')
    return [
      {
        symbol: 'fit',
        label: words.say('fit'),
        value: words.say(style.fit),
        items: () =>
          FITS.map((fit) => ({
            label: words.say(fit),
            checked: fit === style.fit,
            // A stretched picture has no shape of its own.
            run: () => change(fit === 'fill' ? { fit, aspectRatio: undefined } : { fit }),
          })),
      },
      {
        symbol: 'shape',
        label: words.say('aspect'),
        value: shapes.find(([, ratio]) => ratio === style.aspectRatio)?.[0] ?? original,
        items: () =>
          [[original, undefined] as const, ...shapes].map(([label, aspectRatio]) => ({
            label,
            checked: aspectRatio === style.aspectRatio,
            run: () =>
              change({
                aspectRatio,
                fit: aspectRatio && style.fit === 'fill' ? 'contain' : style.fit,
              }),
          })),
      },
      {
        symbol: 'zoom',
        label: words.say('zoom'),
        value: words.percent(style.zoom),
        step: (by) => change({ zoom: ZOOMS[ZOOMS.indexOf(style.zoom) + by] ?? style.zoom }),
      },
      {
        symbol: 'turn',
        label: words.say('rotation'),
        value: style.rotation + '°',
        step: (by) => change({ rotation: (style.rotation + by * 90 + 360) % 360 }),
      },
      {
        symbol: 'mirror',
        label: words.say('mirror'),
        checked: style.mirror,
        toggle: true,
        run: () => change({ mirror: !style.mirror }),
      },
      share('brightness', 'sun'),
      share('contrast', 'contrast'),
      share('saturation', 'drop'),
      { symbol: 'replay', label: words.say('reset'), apart: true, run: () => change(ORIGINAL) },
    ]
  }
}
