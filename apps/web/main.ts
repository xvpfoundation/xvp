import {
  Activity,
  ChevronDown,
  ChevronUp,
  Copy,
  FolderOpen,
  Info,
  Link2,
  ListFilter,
  RefreshCw,
  RotateCcw,
  Scale,
  Search,
  ShieldCheck,
  Star,
  Wrench,
  X,
  createIcons,
} from 'lucide'
import { sdkVersion, setSoundFont, type Playback, type XvpPlayer } from 'xvp-web'
import 'xvp-web/player'
import { setupAbout } from './about'
import type { Choice } from './choice'
import { setupLibrary } from './library'
import { setupTracks } from './tracks'
import { setupURLDialog } from './url-dialog'

createIcons({
  icons: {
    Activity,
    ChevronDown,
    ChevronUp,
    Copy,
    FolderOpen,
    Info,
    Link2,
    ListFilter,
    RefreshCw,
    RotateCcw,
    Scale,
    Search,
    ShieldCheck,
    Star,
    Wrench,
    X,
  },
  attrs: { 'aria-hidden': 'true' },
})

const element = <T extends HTMLElement = HTMLElement>(id: string) =>
  document.getElementById(id) as T
const button = (id: string) => element<HTMLButtonElement>(id)
const player = document.querySelector('xvp-player')!
const file = element<HTMLInputElement>('file')
const textTypes =
  '.vtt,.srt,.ass,.ssa,.ttml,.dfxp,.xml,.sub,.sup,.smi,.sami,.scc,.sbv,.mpl,.mpl2,.txt,.jss,.aqt,.pjs,.psb,.rt,.dks,.mpsub'.split(
    ',',
  )
file.accept += ',' + textTypes.join(',')
const picker = element<HTMLSelectElement>('entry')
const decodeMode = element<HTMLSelectElement>('decode-mode')
const counters = element('counters')
const stats = button('stats')
const copy = button('copy-stats')
const instantReplay = button('instant-replay')

const film: Choice = {
  source: new URL('/night-signal.mp4', location.href),
  title: 'Night Signal',
  english: true,
}
let choice = film
let xvp: XvpPlayer | undefined
let tracks: ReturnType<typeof setupTracks> | undefined
/** When it was asked for, until it is there. */
let asked: number | undefined
/** What to say while a file plays with new instruments. */
let instruments = ''
/** Why it does not play, in the words of the SDK. */
let problem = ''
/** The names of a song, from its tags. */
let song = { title: '', artist: '', album: '' }
let shown = ''
let due = 0

const language = new URLSearchParams(location.search).get('lang')
if (language) player.lang = language

/** Open something. It stays paused, unless the last source played. */
function load(next: Choice, resume?: { seconds: number; playing: boolean }) {
  const { source, title, protocol, adaptive, entries } = next
  library.cancel(Boolean(title) && next !== film)
  if (entries !== choice.entries) {
    element('playlist').hidden = !entries?.length
    picker.replaceChildren(...(entries ?? []).map(({ label }, i) => new Option(label, String(i))))
  }
  choice = next
  asked = performance.now()
  instruments = problem = shown = ''
  song = { title: '', artist: '', album: '' }

  // A browser plays a local MP4 file by itself, and nothing else here.
  const plain =
    source instanceof File && !protocol && ['video/mp4', 'audio/mp4'].includes(source.type)
  const browser = decodeMode.querySelector<HTMLOptionElement>('[value=browser]')!
  browser.disabled = !plain
  if (!plain && decodeMode.value === 'browser') decodeMode.value = 'auto'
  decodeMode.disabled = Boolean(protocol)

  element('load-time').textContent = '—'
  tracks?.reset(Boolean(next.english))
  player.open({
    source,
    title,
    subtitles: next.subtitles?.map((text, i) => ({ source: text, default: !i })),
    options: {
      protocol: protocol ?? 'file',
      adaptive: protocol && adaptive,
      output: decodeMode.value === 'browser' ? 'browser' : undefined,
      software: (!protocol && decodeMode.value === 'software') || undefined,
      startTime: resume?.seconds || undefined,
    },
  })
  if (resume?.playing) player.play()
  rename()
  // The SDK hears of it a moment later.
  if (xvp) render({ ...xvp.playback, opening: true })
}
/** Open the same thing again. */
const reload = (resume?: Parameters<typeof load>[1]) => load(choice, resume)

function choose(files: File[]) {
  const subtitles = files.filter(({ name }) =>
    textTypes.includes(name.slice(name.lastIndexOf('.')).toLowerCase()),
  )
  const media = files.find((item) => !subtitles.includes(item))
  if (media) {
    if (/\.sf2$/i.test(media.name)) return void instrumentsForMidi(media)
    return load({ source: media, subtitles })
  }
  for (const source of subtitles.reverse()) player.addSubtitles({ source })
}

/** A SoundFont holds the instruments for MIDI files. */
async function instrumentsForMidi(media: File) {
  try {
    await setSoundFont(media)
  } catch (error) {
    instruments = (error as Error).message
    return player.showMessage(instruments)
  }
  const { source } = choice
  if (source instanceof File && /\.(midi?|rmi|kar)$/i.test(source.name)) reload()
  instruments = 'MIDI files now play with ' + media.name + '.'
  shown = ''
  if (xvp) render(xvp.playback)
}

const about = () => element('decoder').textContent
setupAbout(sdkVersion, about)
const library = setupLibrary(load)
const urlDialog = setupURLDialog(load)

button('open').onclick = () => file.click()
file.onchange = () => {
  const files = [...(file.files ?? [])]
  file.value = ''
  choose(files)
}
document.ondragover = (event) => {
  if (!event.dataTransfer?.types.includes('Files')) return
  event.preventDefault()
  element('drop').hidden = false
}
document.ondragleave = (event) => {
  if (!event.relatedTarget) element('drop').hidden = true
}
document.ondrop = (event) => {
  event.preventDefault()
  element('drop').hidden = true
  choose([...(event.dataTransfer?.files ?? [])])
}
document.onkeydown = (event) => {
  const { target, code } = event
  if (event.defaultPrevented || event.repeat || event.ctrlKey || event.metaKey || event.altKey)
    return
  if (document.querySelector('dialog[open]')) return
  if (target instanceof Element && target.closest('input, select')) return
  if (code === 'KeyO') file.click()
  else if (code === 'KeyU') urlDialog.showModal()
  else return
  event.preventDefault()
}

button('sample').onclick = () => load(film)
button('reload').onclick = () => reload()
picker.onchange = () => {
  const { entries, adaptive } = choice
  const entry = entries?.[picker.selectedIndex]
  if (entry) load({ source: entry.url, protocol: entry.protocol, entries, adaptive })
}
decodeMode.onchange = () => {
  // Another decoder of the browser itself goes on where the last one was.
  const { disabled } = decodeMode.querySelector<HTMLOptionElement>('[value=browser]')!
  reload(disabled ? undefined : { seconds: player.currentTime, playing: !player.paused })
}
instantReplay.onclick = () => xvp!.instantReplay(5)
stats.onclick = () => {
  counters.hidden = !counters.hidden
  stats.ariaExpanded = String(!counters.hidden)
  renderNow()
}
let feedback: number | undefined
copy.onclick = async () => {
  renderNow()
  const ids = ['transport', 'demuxer', 'decoder', 'state', 'frames', 'drops', 'retries']
  const report = Object.fromEntries([...ids, 'load-time'].map((id) => [id, element(id).innerText]))
  const label = element('copy-label')
  try {
    await navigator.clipboard.writeText(JSON.stringify(report, null, 2))
    label.textContent = 'Copied'
  } catch {
    label.textContent = 'Copy failed'
  }
  clearTimeout(feedback)
  feedback = window.setTimeout(() => (label.textContent = 'Copy stats'), 1800)
}

function write(id: string, text: string) {
  const node = element(id)
  if (node.textContent !== text) node.textContent = text
}

/** The name of the source, without the query of an address. It can hold a password. */
function rename() {
  const { source, title } = choice
  const own = source instanceof File ? source.name : source.host
  const name = title ?? (own.startsWith(song.title) ? own : song.title)
  write('name', name)
  element('name').title = name
  document.title = name + ' · XVP'
}

/** Show the numbers of this moment. */
function renderNow() {
  due = 0
  if (xvp) render(xvp.playback)
}
function render(now: Playback) {
  const { reader, decoder, managed, live } = now
  const { state } = player
  const failed = state === 'error'
  // A seek can load for a moment, and changes nothing about the source.
  const ready = !failed && !now.opening && now.state !== 'idle'
  const next = [state, reader, decoder, managed, live, now.summary, now.message, now.retries]
  const same = next.join('\n') === shown
  const time = performance.now()
  if (same && state === 'playing' && time < due) return
  shown = next.join('\n')
  due = time + 250

  for (const [id, count] of [
    ['frames', now.presented],
    ['drops', now.dropped],
  ] as const) {
    write(id, String(count))
    write(id === 'frames' ? 'frame-summary' : 'drop-summary', String(count))
  }
  const { liveWindow, localHistory: history } = now
  instantReplay.hidden = !liveWindow
  instantReplay.disabled = !history || history.end - history.start < 5
  tracks?.update(now, ready)
  if (same) return

  const alone = decoder === 'Browser file'
  write('state', state)
  write('retries', String(now.retries))
  write('transport', managed ? 'Rust · WASM' : 'Browser')
  write('demuxer', reader ?? 'FFmpeg · WASM')
  write('decoder', alone ? 'Browser' : decoder)
  write('decoder-summary', alone ? 'Browser' : decoder)
  const output = alone ? 'Browser MP4' : reader === 'Native HLS' ? reader : 'Media Source'
  write('engine', managed ? 'WASM active' : output)
  write('format', ready ? [song.artist, song.album, now.summary].filter(Boolean).join(' · ') : '')
  // A file can play without its sound, and says so.
  write('audio-warning', problem || (ready && !reader && now.message) || instruments)
  if (asked && (state === 'paused' || state === 'playing')) {
    write('load-time', Math.round(time - asked) + ' ms')
    asked = undefined
  }
  button('sample').hidden = choice === film && !failed
  if (ready || failed) document.querySelector('.opening')?.classList.remove('opening')
}

player.addEventListener('error', ({ detail }) => {
  problem = detail.message
  if (xvp) render(xvp.playback)
})
player.addEventListener('retry', () => (problem = ''))
player.addEventListener('titlechange', ({ detail }) => {
  if (!xvp?.playback.audioOnly) return
  song = detail
  shown = ''
  rename()
  render(xvp.playback)
})
void player.ready.then(
  (loaded) => {
    xvp = loaded
    tracks = setupTracks(xvp)
    tracks.reset(Boolean(choice.english))
    stats.disabled = copy.disabled = false
    element('engine').classList.add('ready')
    xvp.subscribe(render)
  },
  (error) => {
    if (player.isConnected) player.showMessage(error.message)
  },
)
// The host can have chosen a file while the scripts loaded.
const early = [...(file.files ?? [])]
file.value = ''
if (early.length) choose(early)
else load(film)
void library.connect()
