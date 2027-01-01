import { face, h, hide, icon } from './dom'
import type { IconName } from './icons'
import type { Words } from './words'

/** A button with the icons that it can show, the first one first. */
function press(id: string, faces: readonly IconName[], key?: string) {
  const [first, ...others] = faces.map(icon)
  for (const other of others) other.toggleAttribute('hidden', true)
  const button = h('button', { id, part: `button ${id}`, type: 'button', 'data-key': key })
  button.append(first!, ...others)
  return button
}

/** Every element of the interface. A page can style each one with its id as the part. */
export function createView() {
  const box = (id: string, ...children: (Node | string)[]) =>
    h('div', { id, part: id }, ...children)
  const slider = (id: string, step: string) =>
    h('input', { id, type: 'range', min: '0', max: '1', step, value: '0' })

  const screen = box('screen')
  // A picture of the page itself comes before the one of the attribute.
  const picture = h('img', { alt: '', hidden: true })
  const posters = h('slot', { name: 'poster' }, picture)
  const held = h('canvas', { hidden: true })
  const poster = h('div', { id: 'poster', part: 'poster' }, posters, held)
  const song = {
    stage: h('div', { id: 'audio-stage', part: 'song', hidden: true }),
    cover: h('img', { id: 'cover', part: 'cover', alt: '', hidden: true }),
    title: h('strong', { dir: 'auto' }),
    artist: h('span', { dir: 'auto' }),
    canvas: h('canvas', { 'aria-hidden': 'true', width: '1152', height: '256' }),
  }
  song.stage.append(song.cover, h('div', {}, song.title, song.artist), song.canvas)
  const awayText = h('span')
  const restore = h('button', { type: 'button' })
  const away = h('div', { id: 'away', part: 'away', hidden: true }, icon('pip'), awayText, restore)
  const surface = h('div', { id: 'surface' })
  const shade = h('div', { id: 'shade', part: 'shade' })

  const status = h('div', { id: 'status', role: 'status' })
  const retry = h('button', { id: 'retry', part: 'retry', type: 'button' })
  const notice = h(
    'div',
    { id: 'notice', part: 'notice' },
    h('div', { id: 'spinner', part: 'spinner', 'aria-hidden': 'true' }),
    status,
    retry,
  )
  const bump = h('div', { id: 'bump', part: 'bump', role: 'status', 'aria-hidden': 'true' })

  const start = press('start', ['play', 'replay'])
  const play = press('play', ['play', 'pause', 'replay'], 'K')
  const previous = press('previous', ['previous'], 'P')
  const next = press('next', ['next'], 'N')
  const back = press('back-ten', ['back'], 'J')
  const forward = press('forward-ten', ['forward'], 'L')
  const mute = press('mute', ['volume', 'muted'], 'M')
  const volume = slider('volume', '0.01')
  const cc = press('cc', ['captions'], 'C')
  const settings = press('settings', ['settings'])
  const pip = press('pip', ['pip'], 'I')
  const full = press('full', ['full', 'small'], 'F')

  const current = h('span', { id: 'current' }, '0:00')
  const duration = h('span', { id: 'duration' }, '0:00')
  const time = h(
    'button',
    { id: 'time', part: 'time', type: 'button' },
    current,
    h('i', {}, '/'),
    duration,
  )
  const live = h('button', { id: 'go-live', part: 'live', type: 'button', hidden: true }, h('i'))
  live.append(h('span'))
  const chapter = h('span', { id: 'chapter-now', part: 'chapter', 'aria-hidden': 'true' })
  chapter.dir = 'auto'
  const heading = h('p', { id: 'heading', part: 'heading', 'aria-hidden': 'true', dir: 'auto' })
  const skip = h('button', { id: 'skip-marker', part: 'skip', type: 'button', hidden: true })
  const unmute = h('button', { id: 'unmute', part: 'unmute', type: 'button', hidden: true })
  unmute.append(icon('muted'), h('span'))

  const loaded = h('div', { id: 'loaded', part: 'loaded' })
  const played = h('div', { id: 'played', part: 'played' })
  const marks = h('div', { id: 'marks', 'aria-hidden': 'true' })
  const track = h('div', { id: 'track', part: 'track' }, loaded, played, marks)
  const seek = slider('seek', 'any')
  const rail = h('div', { id: 'rail' }, h('i', { part: 'thumb' }))
  const peek = {
    box: h('div', { id: 'peek', part: 'preview', 'aria-hidden': 'true', hidden: true }),
    canvas: h('canvas', { hidden: true }),
    title: h('span', { dir: 'auto' }),
    time: h('b'),
  }
  peek.box.append(peek.canvas, peek.title, peek.time)
  const timeline = box('timeline', track, seek, rail, peek.box)

  const top = h('div', { id: 'top', class: 'bar' })
  const centre = h('div', { id: 'centre', class: 'bar' })
  const row = h('div', { class: 'row' })
  const bottom = h('div', { id: 'bottom', class: 'bar' })
  const controls = h('div', { id: 'controls', part: 'controls', role: 'group' })
  controls.append(top, centre, bottom)
  const slots = { top: h('slot', { name: 'top' }), controls: h('slot', { name: 'controls' }) }
  const gap = h('span', { class: 'gap' })

  const statistics = h('div', { id: 'metrics', part: 'statistics', hidden: true })
  const tip = h('div', { id: 'tip', part: 'tip', 'aria-hidden': 'true', hidden: true })
  const menu = h('div', { id: 'menu', part: 'menu', popover: 'auto' })
  settings.setAttribute('popovertarget', 'menu')
  settings.ariaHasPopup = 'menu'
  const shortcuts = h('dialog', { id: 'shortcuts', part: 'dialog' })
  const picker = h('input', { type: 'file', hidden: true, 'aria-hidden': 'true' })
  // Subtitles are text in many formats, and systems know few of their types.
  picker.accept =
    '.vtt,.srt,.ass,.ssa,.ttml,.dfxp,.xml,.sub,.sup,.smi,.sami,.scc,.sbv,.mpl,.mpl2,.txt,.jss,.aqt,.pjs,.psb,.rt,.dks,.mpsub'

  const stage = h('div', { id: 'stage', part: 'stage', tabindex: '-1' })
  stage.append(song.stage, screen, poster, surface, away, shade, notice, bump, start, controls)
  stage.append(skip, unmute, statistics, tip, menu, shortcuts, picker)
  return {
    stage,
    screen,
    poster,
    posters,
    picture,
    held,
    song,
    away,
    awayText,
    restore,
    surface,
    notice,
    status,
    retry,
    bump,
    start,
    controls,
    top,
    centre,
    bottom,
    row,
    gap,
    slots,
    heading,
    timeline,
    track,
    loaded,
    played,
    marks,
    seek,
    rail,
    peek,
    play,
    previous,
    next,
    back,
    forward,
    mute,
    volume,
    time,
    current,
    duration,
    live,
    chapter,
    cc,
    settings,
    pip,
    full,
    skip,
    unmute,
    statistics,
    tip,
    menu,
    shortcuts,
    picker,
  }
}
export type View = ReturnType<typeof createView>

/** Name what never changes with the state. */
export function translate(view: View, words: Words) {
  const { transport } = words
  view.stage.lang = transport.language
  view.stage.dir = words.rtl ? 'rtl' : 'ltr'
  view.controls.ariaLabel = transport.group
  view.seek.ariaLabel = transport.seek
  view.volume.ariaLabel = transport.volume
  view.awayText.textContent = words.say('floating')
  view.restore.textContent = transport.exitPip
  view.retry.textContent = words.say('retry')
  view.live.lastElementChild!.textContent = transport.live
  view.live.ariaLabel = transport.jumpLive
  view.unmute.lastElementChild!.textContent = transport.unmute
  face(view.previous, 'previous', words.say('previous'))
  face(view.next, 'next', words.say('next'))
  face(view.back, 'back', words.say('backTen'))
  face(view.forward, 'forward', words.say('forwardTen'))
  face(view.settings, 'settings', words.say('settings'))
}

/** Place the controls for a mouse or for a thumb. The order in the document is the order on
 * the screen, so that the keyboard and a screen reader go the same way as the eye. */
export function arrange(view: View, touch: boolean) {
  const { stage, top, centre, bottom, row, slots } = view
  const focused = (stage.getRootNode() as ShadowRoot).activeElement
  const { play, previous, next, back, forward, mute, volume, cc, settings, pip, full } = view
  const { heading, time, live, chapter, gap, timeline } = view
  stage.classList.toggle('touch', touch)
  hide(volume, touch)
  if (touch) {
    top.replaceChildren(heading, slots.top, cc, pip, mute, volume, settings)
    centre.replaceChildren(previous, back, play, forward, next)
    row.replaceChildren(time, live, chapter, gap, slots.controls, full)
    bottom.replaceChildren(row, timeline)
  } else {
    top.replaceChildren(heading, slots.top)
    centre.replaceChildren()
    row.replaceChildren(play, previous, next, back, forward, mute, volume, time, live, chapter, gap)
    row.append(slots.controls, cc, settings, pip, full)
    bottom.replaceChildren(timeline, row)
  }
  if (focused instanceof HTMLElement && stage.contains(focused))
    focused.focus({ preventScroll: true })
}

/** Give up the least important controls until the others have room. Captions go before mute,
 * because the menu has them too. */
export function squeeze(view: View) {
  const { row, top, centre, volume, chapter, forward, back, pip, mute, time, cc, settings } = view
  const candidates = [volume, chapter, forward, back, pip, time, cc, mute, settings]
  for (const control of candidates) control.classList.remove('crowded')
  const sizes = candidates.map((control) => control.offsetWidth)
  for (const bar of [row, top, centre]) {
    let missing = bar.scrollWidth - bar.clientWidth
    for (const [i, control] of candidates.entries()) {
      if (missing < 1) break
      if (!sizes[i] || control.parentElement !== bar) continue
      control.classList.add('crowded')
      missing -= sizes[i] + 2
    }
  }
}
