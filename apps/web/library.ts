import {
  createElement,
  Radio,
  FileVideo,
  Captions,
  Clapperboard,
  Star,
  Network,
  TriangleAlert,
  ListMusic,
  AudioLines,
  Gauge,
} from 'lucide'
import { detectProtocol, readPlaylist } from 'xvp-web'
import type { Choice, StreamProtocol } from './choice'

type Fixture = {
  id: string
  path: string
  group: string
  video: string
  audio: string
  container: string
  protocol: 'file' | 'auto' | StreamProtocol
  live?: boolean
}

const titles: Record<string, string> = {
  'live-hls': 'Live HLS',
  'live-dash': 'Live DASH · DVR',
  'dash-ladder': 'Adaptive DASH',
  'live-multi-audio': 'Live TS · 5 audio tracks',
  'live-ts-wasm': 'Live MPEG-TS · WASM',
  'live-join': 'Live TS · joined between keyframes',
  'live-join-wasm': 'Live TS · joined between keyframes · WASM',
  'hls-adaptive': 'Adaptive HLS',
  'subtitles-hls': 'Night Signal · HLS captions',
  'subtitles-dash': 'Night Signal · DASH captions',
  'live-ts': 'Live MPEG-TS',
  'live-mpeg2-ac3': 'MPEG-2 broadcast',
  'hls-fmp4': 'HLS with fMP4',
  'hls-ts': 'HLS with TS',
  dash: 'MPEG-DASH',
  '1080p60': '1080p · 60 fps',
  uhd: '4K UHD',
  'audio-tracks': 'Multiple audio tracks',
  'captions-subrip': 'SubRip subtitles',
  'captions-ass': 'ASS subtitles',
  'captions-webvtt': 'WebVTT subtitles',
  'captions-mov_text': 'MP4 subtitles',
  playlist: 'Channel playlist',
  'variable-fps': 'Variable frame rate',
  stall: 'Connection stall',
  disconnect: 'Dropped connection',
  smpte2084: 'HDR · PQ',
  'arib-std-b67': 'HDR · HLG',
}
const first = [
  'live-hls',
  'hls-adaptive',
  'dash',
  'live-ts',
  'live-dash',
  '1080p60',
  'uhd',
  'audio-tracks',
  'audio-flac',
  'captions-subrip',
  'playlist',
  'variable-fps',
  'stall',
]
const priority = new Map(first.map((id, index) => [id, index]))
const rank = (id: string) => priority.get(id) ?? first.length
const codecNames: Record<string, string> = {
  h264: 'H.264',
  h263: 'H.263',
  mpeg2video: 'MPEG-2',
  mpeg4: 'MPEG-4',
  none: 'Silent',
  ac3: 'AC-3',
  eac3: 'E-AC-3',
  opus: 'Opus',
  vorbis: 'Vorbis',
}
const codec = (value: string) => codecNames[value] ?? value.toUpperCase()
const normalize = (s: string) => s.toLowerCase().replace(/[._-]/g, '')
const byId = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T

function symbol(item: Fixture, stream: boolean) {
  if (item.group === 'Network') return Network
  if (item.group === 'Controls') return TriangleAlert
  if (item.id === 'playlist') return ListMusic
  if (stream) return Radio
  if (item.id.startsWith('captions')) return Captions
  if (item.id.startsWith('audio')) return AudioLines
  if (item.id === '1080p60') return Gauge
  if (item.id === 'uhd') return Clapperboard
  return FileVideo
}

function describe(item: Fixture) {
  const stream = item.group === 'Streaming' || item.live
  const matrix = item.group === 'Matrix' || item.group === 'Extended'
  const codecs = codec(item.video) + ' · ' + codec(item.audio)
  const title =
    item.video === 'none'
      ? codec(item.audio) + ' · ' + codec(item.container)
      : (titles[item.id] ??
        (matrix
          ? codec(item.container) + ' · ' + codec(item.video)
          : item.id.replaceAll('-', ' ').replace(/^./, (c) => c.toUpperCase())))
  const detail =
    item.video === 'none'
      ? item.id === 'audio-cover'
        ? 'Audio with cover art'
        : 'Audio only'
      : matrix
        ? codec(item.audio) + ' · ' + item.group
        : codec(item.container) + ' · ' + codecs
  const icon = symbol(item, Boolean(stream))
  return {
    title,
    detail,
    icon,
    stream,
    terms: normalize(
      [title, detail, item.id, item.group, item.protocol, item.video, item.audio].join(' '),
    ),
  }
}

const storage = 'xvp.savedFixtures'
function readSaved(): Set<string> {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(storage) ?? '[]')
    if (Array.isArray(saved)) return new Set(saved.filter((id) => typeof id === 'string'))
  } catch {
    /* Storage is optional in private windows. */
  }
  return new Set()
}

/** Only catalogue IDs can be deep-linked. Never persist a viewer's file or URL. */
export function setupLibrary(open: (choice: Choice) => void) {
  const local = ['127.0.0.1', 'localhost'].includes(location.hostname)
  const embedded = window !== window.top
  const base =
    location.pathname === '/player'
      ? location.origin
      : local && location.port === '5173'
        ? 'http://127.0.0.1:5185'
        : undefined
  let pending: AbortController | undefined
  let active: string | undefined
  let generation = 0
  const library = byId('library')
  const rows = byId('library-rows')
  const message = byId('library-message')
  const note = byId('library-note')
  const query = byId<HTMLInputElement>('case-search')
  const prev = byId<HTMLButtonElement>('prev-case')
  const next = byId<HTMLButtonElement>('next-case')
  const filters = ['container', 'group', 'video', 'audio'].map((key, i) => ({
    key: key as 'container' | 'group' | 'video' | 'audio',
    select: byId<HTMLSelectElement>('case-' + ['format', 'group', 'video', 'audio'][i]),
  }))
  const tabs = [...document.querySelectorAll<HTMLButtonElement>('#library-tabs button')]
  const saved = readSaved()
  let scope = 'all'
  let all: ReturnType<typeof makeRow>[] = []
  let matches: typeof all = []
  const initial = new URLSearchParams(location.search).get('case')
  function notify(text = '') {
    message.hidden = !text
    message.textContent = text
  }
  function mark() {
    for (const entry of all)
      entry.button.setAttribute('aria-current', String(entry.item.id === active))
    const index = matches.findIndex((entry) => entry.item.id === active)
    prev.disabled = index < 1
    next.disabled = index >= matches.length - 1
  }
  function cancel(keepSelection = false) {
    generation++
    pending?.abort()
    pending = undefined
    if (!keepSelection) {
      active = undefined
      mark()
    }
  }
  async function choose(item: Fixture, title: string) {
    cancel(true)
    const request = (pending = new AbortController())
    const { signal } = request
    notify()
    try {
      const url = new URL(item.path, base)
      if (url.origin !== base) throw new Error('Invalid local media path.')
      const mode = item.protocol === 'auto' ? detectProtocol(url) : item.protocol
      const entries = mode === 'playlist' ? await readPlaylist(url, { signal }) : undefined
      signal.throwIfAborted()
      active = item.id
      mark()
      if (!embedded && matchMedia('(max-width:999px)').matches) {
        byId('player').scrollIntoView({ block: 'start' })
      }
      const entry = entries?.[0]
      const protocol = mode === 'file' || mode === 'playlist' ? undefined : mode
      open({
        source: entry?.url ?? url,
        protocol: entry ? entry.protocol : protocol,
        entries,
        title,
        english: /^\/media\/subtitles\.(m3u8|mpd)$/.test(url.pathname),
      })
    } catch {
      if (!signal.aborted) notify('Could not open this test. Check the lab server.')
    } finally {
      if (pending === request) pending = undefined
    }
  }
  function makeRow(item: Fixture) {
    const { title, detail, icon, stream, terms } = describe(item)
    const root = document.createElement('div')
    root.className = 'fixture'
    root.dataset.group = item.group
    const button = document.createElement('button')
    button.className = 'source'
    button.title = item.id
    button.onclick = () => void choose(item, title)
    const glyph = document.createElement('span')
    glyph.append(createElement(icon, { 'aria-hidden': 'true' }))
    const copy = document.createElement('span')
    const name = document.createElement('strong')
    name.textContent = title
    const info = document.createElement('small')
    info.textContent = detail
    copy.append(name, info)
    button.append(glyph, copy)
    if (item.live) {
      const live = document.createElement('b')
      live.textContent = 'LIVE'
      button.append(live)
    }
    const save = document.createElement('button')
    save.title = 'Save ' + item.id
    save.ariaLabel = save.title
    save.ariaPressed = String(saved.has(item.id))
    save.append(createElement(Star, { 'aria-hidden': 'true' }))
    save.onclick = () => {
      if (!saved.delete(item.id)) saved.add(item.id)
      save.ariaPressed = String(saved.has(item.id))
      if (scope === 'saved') {
        const index = matches.findIndex((entry) => entry.item === item)
        filter()
        const neighbor = matches[index] ?? matches[index - 1]
        if (neighbor) neighbor.save.focus()
        else query.focus()
      }
      try {
        localStorage.setItem(storage, JSON.stringify([...saved]))
      } catch {
        note.textContent = 'Saved for this session'
      }
    }
    root.append(button, save)
    return { item, button, save, root, stream, terms }
  }
  function filter() {
    const terms = normalize(query.value.trim()).split(/\s+/)
    matches = all.filter(
      ({ item, stream, terms: text }) =>
        (scope === 'all' ||
          (scope === 'saved' ? saved.has(item.id) : scope === (stream ? 'stream' : 'file'))) &&
        filters.every(({ select, key }) => !select.value || item[key] === select.value) &&
        terms.every((term) => text.includes(term)),
    )
    for (const tab of tabs) tab.ariaPressed = String(tab.dataset.scope === scope)
    rows.replaceChildren(...matches.map((entry) => entry.root))
    rows.scrollTop = 0
    note.textContent = matches.length + ' of ' + all.length + ' tests'
    byId('filter-toggle').classList.toggle(
      'filtered',
      filters.some((f) => f.select.value),
    )
    notify(
      matches.length
        ? ''
        : scope === 'saved' && !saved.size
          ? 'Star a test to keep it here.'
          : 'No matching tests. Try resetting the filters.',
    )
    mark()
  }
  function step(delta: number) {
    const entry = matches[matches.findIndex((row) => row.item.id === active) + delta]
    entry?.button.click()
    if (matchMedia('(min-width:1000px)').matches) entry?.root.scrollIntoView({ block: 'nearest' })
  }
  async function connect() {
    if (embedded) document.body.classList.add('embedded')
    if (!base || (embedded && !initial)) return
    const version = generation
    const link = byId<HTMLAnchorElement>('lab-link')
    link.href = base + '/'
    link.hidden = false
    library.hidden = embedded
    prev.disabled = next.disabled = true
    notify('Loading test library…')
    try {
      const response = await fetch(base + '/api/cases', { signal: AbortSignal.timeout(4500) })
      if (!response.ok) throw new Error()
      const { cases, demos } = (await response.json()) as { cases: Fixture[]; demos?: Fixture[] }
      cases.sort((a, b) => rank(a.id) - rank(b.id))
      if (!embedded) {
        byId('case-count').textContent = String(cases.length)
        for (const { select, key } of filters) {
          select.length = 1
          for (const value of [...new Set(cases.map((item) => item[key]))].sort())
            select.add(new Option(key === 'group' ? value : codec(value), value))
          select.onchange = filter
        }
        all = cases.map(makeRow)
        filter()
      }
      const requested =
        cases.find((item) => item.id === initial) ?? demos?.find((item) => item.id === initial)
      if (initial && !requested) notify('Unknown test. Choose an entry from the library.')
      if (requested && version === generation) {
        await choose(requested, describe(requested).title)
        if (matchMedia('(min-width:1000px)').matches)
          rows.querySelector('[aria-current=true]')?.scrollIntoView({ block: 'nearest' })
      }
    } catch {
      notify('Test library unavailable. Start the local lab with npm run lab.')
      byId('case-reset').textContent = 'Reconnect'
    }
  }
  byId('case-reset').onclick = () => {
    if (!all.length) {
      byId('case-reset').textContent = 'Reset filters'
      void connect()
      return
    }
    scope = 'all'
    query.value = ''
    for (const { select } of filters) select.value = ''
    filter()
  }
  for (const tab of tabs)
    tab.onclick = () => {
      scope = tab.dataset.scope!
      filter()
    }
  query.oninput = filter
  prev.onclick = () => step(-1)
  next.onclick = () => step(1)
  byId('filter-toggle').onclick = () => {
    const panel = byId('library-filters')
    panel.hidden = !panel.hidden
    byId('filter-toggle').ariaExpanded = String(!panel.hidden)
  }
  return { connect, cancel }
}
