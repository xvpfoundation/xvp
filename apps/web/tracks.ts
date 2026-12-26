import type { Playback, XvpPlayer } from 'xvp-web'
import { clock } from './clock'

const element = <T extends HTMLElement = HTMLElement>(id: string) =>
  document.getElementById(id) as T
const select = (id: string) => element<HTMLSelectElement>(id)

/** The tracks and chapters as the SDK lists them, with codecs and bit rates, and tools that only
 * a test needs. Viewers have the menu of the player. */
export function setupTracks(xvp: XvpPlayer) {
  const { subtitles } = xvp
  const fields = element('track-fields')
  const panel = element('tool-panel')
  const toggle = element<HTMLButtonElement>('tools')
  const error = element('track-error')
  const steps = element('frame-steps')
  const audio = select('audio-track')
  const video = select('video-track')
  const text = select('text-track')
  const chapters = select('chapter')

  /** Counts sources, so that a late answer about the last one changes nothing. */
  let generation = 0
  let english = false
  /** The sample shows how a film looks, so its subtitles go without their format. */
  let sample = false
  /** What the selectors show. */
  let listed = ''
  let subtitleError = ''

  toggle.onclick = () => {
    panel.hidden = !panel.hidden
    toggle.ariaExpanded = String(!panel.hidden)
  }
  element('step-back').onclick = () => xvp.stepFrame(-1)
  element('step-next').onclick = () => xvp.stepFrame(1)

  for (const [kind, control] of [
    ['video', video],
    ['audio', audio],
  ] as const) {
    control.onchange = async () => {
      const id = generation
      error.textContent = ''
      control.ariaBusy = 'true'
      try {
        await xvp.tracks.select(kind, control.value === '' ? null : Number(control.value))
      } catch (reason) {
        const replaced = reason instanceof DOMException && reason.name === 'AbortError'
        if (id === generation && !replaced) error.textContent = 'Cannot switch to that track.'
      }
      if (id !== generation) return
      control.ariaBusy = 'false'
      listed = ''
    }
  }
  text.onchange = () => {
    error.textContent = ''
    subtitles.select(text.value === '' ? null : Number(text.value))
  }
  chapters.onchange = () => {
    if (chapters.value) xvp.seek(Number(chapters.value))
    chapters.value = ''
  }

  const start = element<HTMLInputElement>('repeat-start')
  const end = element<HTMLInputElement>('repeat-end')
  const loop = element('repeat-section')
  function showLoop(on: boolean) {
    loop.ariaPressed = String(on)
    loop.textContent = on ? 'Stop loop' : 'Loop section'
  }
  function stopLoop() {
    if (loop.ariaPressed === 'true') xvp.setLoop(null)
    showLoop(false)
  }
  start.oninput = end.oninput = stopLoop
  loop.onclick = () => {
    if (loop.ariaPressed === 'true') return stopLoop()
    error.textContent = ''
    const open = end.value === '' && !end.validity.badInput
    try {
      xvp.setLoop({
        start: start.valueAsNumber,
        end: open ? xvp.duration : end.valueAsNumber,
      })
      showLoop(true)
    } catch (reason) {
      if (!(reason instanceof RangeError)) throw reason
      error.textContent = reason.message
    }
  }

  /** Show the choices, unless there is only one. A picker that is open keeps its options. */
  function fill(control: HTMLSelectElement, options: HTMLOptionElement[]) {
    control.parentElement!.hidden = options.length < 2
    const { options: present } = control
    const same =
      present.length === options.length &&
      options.every(({ value, text: label }, i) => {
        return value === present[i]!.value && label === present[i]!.text
      })
    if (!same) {
      present.length = 0
      control.append(...options)
      return
    }
    const chosen = Math.max(
      0,
      options.findIndex(({ selected }) => selected),
    )
    if (options.length && control.selectedIndex !== chosen) control.selectedIndex = chosen
  }

  function list(now: Playback, ready: boolean) {
    const file = !now.reader
    const tracks = ready ? xvp.tracks.list : []
    const texts = ready ? subtitles.list : []
    const marks = ready ? xvp.chapters : []
    const { selected } = subtitles
    const next = JSON.stringify([
      [ready, file, now.live, now.duration, selected],
      tracks.map((track) => [track.index, track.label, file ? track.selected : track.pinned]),
      texts.map((track) => [track.index, track.label]),
      marks.length,
    ])
    if (next === listed) return
    listed = next
    const options = (kind: 'audio' | 'video') =>
      tracks
        .filter((track) => track.kind === kind)
        .map(({ index, label, bandwidth, videoRange, description, pinned, selected: on }) => {
          const name = [
            label || Math.round(bandwidth / 1000) + ' kbps',
            videoRange,
            kind === 'audio' && description && 'Audio description',
          ]
          return new Option(
            name.filter(Boolean).join(' · '),
            String(index),
            false,
            file ? on : Boolean(pinned),
          )
        })
    const automatic = (label: string, choices: HTMLOptionElement[]) =>
      file || !choices.length ? choices : [new Option(label, ''), ...choices]
    fill(audio, automatic('Default', options('audio')))
    fill(video, automatic('Auto', options('video')))
    element('video-label').textContent = file ? 'Camera angle' : 'Video quality'
    fill(text, [
      new Option('Off', ''),
      ...texts.map(({ index, label, instreamId }) => {
        const name = [sample ? label.split(' · ')[0] : label, instreamId]
        return new Option(
          name.filter(Boolean).join(' · '),
          String(index),
          false,
          index === selected,
        )
      }),
    ])
    fill(chapters, [
      new Option('Jump to…', ''),
      ...marks.map(
        (mark) => new Option(clock(mark.start) + ' · ' + mark.title, String(mark.start)),
      ),
    ])
    fields.hidden = !fields.querySelector('label:not([hidden])')
    steps.hidden = !ready || !file || now.audioOnly
    element('section-repeat').hidden = now.live || !now.duration
    toggle.disabled = !ready
  }

  return {
    /** Another source opens. */
    reset(film: boolean) {
      generation++
      english = sample = film
      listed = error.textContent = subtitleError = ''
      audio.ariaBusy = video.ariaBusy = 'false'
      start.value = '0'
      end.value = ''
      panel.hidden = true
      toggle.ariaExpanded = 'false'
      showLoop(false)
    },
    update(now: Playback, ready: boolean) {
      if (english && ready) {
        english = false
        const track = subtitles.list.find(({ language }) => language.startsWith('en'))
        if (track) subtitles.select(track.index)
      }
      list(now, ready)
      if (now.subtitleError !== subtitleError) error.textContent = now.subtitleError
      subtitleError = now.subtitleError
    },
  }
}
