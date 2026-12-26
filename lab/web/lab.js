import { measure } from './browser-runner.js'

const $ = (selector) => document.querySelector(selector)
const table = $('#cases')
const tbody = table.tBodies[0]
const reportSource = $('#report-source')
let serverSource = 'chrome'
const labels = {
  pass: 'Passed',
  control: 'Expected fault',
  partial: 'Video only',
  unsupported: 'Unsupported',
  fail: 'Failed',
  manual: 'Manual',
  pending: 'Untested',
}
const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' })
const codecs = {
  h264: 'H.264',
  hevc: 'HEVC',
  h263: 'H.263',
  mpeg1video: 'MPEG-1',
  mpeg2video: 'MPEG-2',
  mpeg4: 'MPEG-4 Part 2',
  prores: 'ProRes',
  dnxhd: 'DNxHD / HR',
  qtrle: 'QuickTime RLE',
  flv1: 'Sorenson Spark',
  cinepak: 'Cinepak',
  truehd: 'TrueHD',
  wavpack: 'WavPack',
  pcm_s16le: 'PCM 16 LE',
  pcm_s16be: 'PCM 16 BE',
  pcm_s24le: 'PCM 24 LE',
  pcm_s24be: 'PCM 24 BE',
  ac3: 'AC-3',
  eac3: 'E-AC-3',
  none: 'None',
  vorbis: 'Vorbis',
  opus: 'Opus',
}
const label = (value) => codecs[value] ?? value.toUpperCase()
const ms = (value) => (value == null ? '—' : value + ' ms')
const el = (tag, text) => {
  const node = document.createElement(tag)
  if (text != null) node.textContent = text
  return node
}
const rows = new Map()
let category = ''
let runScope
let matrixView = false
let activeRun
let localReportURL
let revision = 0
const selected = () =>
  [...tbody.rows]
    .filter((row) => !row.hidden)
    .map((row) => rows.get(row.cells[0].dataset.value).item)
function inCategory(item) {
  switch (category) {
    case '':
      return true
    case 'run':
      return runScope?.has(item.id)
    case 'codecs':
      return item.group === 'Matrix' || item.group === 'Extended'
    case 'live':
      return item.live
    default:
      return item.group === category
  }
}

function sort(button, requestedDirection) {
  const th = button.closest('th')
  const direction =
    requestedDirection ??
    (th.getAttribute('aria-sort') === 'ascending' ? 'descending' : 'ascending')
  for (const header of table.tHead.rows[0].cells) header.removeAttribute('aria-sort')
  th.setAttribute('aria-sort', direction)
  const numeric = th.dataset.type === 'number'
  const entries = Array.from(tbody.rows, (row) => ({
    row,
    value: row.cells[th.cellIndex].dataset.value,
  }))
  entries.sort((a, b) => {
    if (!a.value || !b.value) return Number(!a.value) - Number(!b.value)
    return (
      (direction === 'ascending' ? 1 : -1) *
      (numeric ? a.value - b.value : collator.compare(a.value, b.value))
    )
  })
  for (const { row } of entries) {
    if (tbody.moveBefore) tbody.moveBefore(row, null)
    else tbody.append(row)
  }
  $('#order').value = th.cellIndex + '-' + direction
  $('#notice').textContent = 'Sorted by ' + button.textContent + ', ' + direction
}
function headers() {
  const order = $('#order')
  order.onchange = () => {
    $('.scroll').scrollTop = 0
    if (!order.value) {
      table.querySelector('[aria-sort]')?.removeAttribute('aria-sort')
      for (const { row } of rows.values()) tbody.append(row)
      $('#notice').textContent = 'Default test order restored'
      return
    }
    const [index, direction] = order.value.split('-')
    sort(table.tHead.rows[0].cells[index].querySelector('button'), direction)
  }
  for (const th of [...table.tHead.rows[0].cells].slice(0, -1)) {
    for (const direction of ['ascending', 'descending']) {
      const option = new Option(
        th.textContent + (direction === 'ascending' ? ' ↑' : ' ↓'),
        th.cellIndex + '-' + direction,
      )
      option.ariaLabel = th.textContent + ', ' + direction
      order.add(option)
    }
    th.setAttribute('aria-label', th.textContent)
    const button = el('button', th.textContent)
    button.type = 'button'
    button.setAttribute('aria-description', 'Sortable')
    button.setAttribute('command', '--sort')
    button.setAttribute('commandfor', table.id)
    const icon = el('span')
    icon.setAttribute('aria-hidden', 'true')
    button.append(icon)
    th.replaceChildren(button)
    if (!('commandForElement' in HTMLButtonElement.prototype)) button.onclick = () => sort(button)
  }
  table.addEventListener('command', (event) => {
    if (event.command === '--sort') sort(event.source)
  })
}

const dialog = $('dialog')
dialog.onclose = () => $('#preview').replaceChildren()
$('#close').onclick = () => dialog.close()
function preview(item) {
  const frame = el('iframe')
  frame.title = 'XVP • ' + item.id
  $('#case-name').textContent = item.id
  const current = rows.get(item.id)
  $('#reason').textContent = [
    label(item.container),
    label(item.video),
    label(item.audio),
    current.reason,
  ].join(' · ')
  const sequence = selected().filter((test) => test.expect !== 'manual')
  const index = sequence.indexOf(item)
  for (const [id, delta] of [
    ['preview-prev', -1],
    ['preview-next', 1],
  ]) {
    const target = sequence[index + delta]
    const button = $('#' + id)
    button.disabled = !target
    button.onclick = () => {
      if (target) preview(target)
    }
  }
  frame.allow = 'fullscreen; picture-in-picture; autoplay'
  frame.src = '/player?case=' + encodeURIComponent(item.id)
  $('#open-full').href = frame.src
  $('#preview').replaceChildren(frame)
  if (!dialog.open) dialog.showModal()
}
async function copy(item, button) {
  const url = new URL(item.path, location.href).href
  try {
    await navigator.clipboard.writeText(url)
    button.textContent = 'Copied'
    $('#notice').textContent = 'Copied ' + item.id + ' URL'
    setTimeout(() => (button.textContent = 'Copy URL'), 1500)
  } catch {
    window.prompt('Copy the local URL', url)
  }
}
function populate(cases) {
  for (const [selector, key] of [
    ['#format', 'container'],
    ['#group', 'group'],
    ['#video', 'video'],
    ['#audio', 'audio'],
  ]) {
    for (const name of [...new Set(cases.map((item) => item[key]))].sort())
      $(selector).add(new Option(key === 'group' ? name : label(name), name))
  }
  for (const [value, name] of Object.entries(labels)) $('#status').add(new Option(name, value))
  for (const item of cases) {
    const row = tbody.insertRow()
    const name = el('th', item.id)
    name.scope = 'row'
    name.dataset.value = item.id
    name.append(el('small', label(item.container) + ' · ' + item.group))
    row.append(name)
    for (const value of [item.video, item.audio]) {
      const cell = row.insertCell()
      cell.textContent = cell.dataset.value = label(value)
    }
    row.insertCell().className = 'result'
    row.insertCell()
    row.insertCell()
    row.insertCell()
    const actions = row.insertCell()
    const manual = item.expect === 'manual'
    const open = el('button', manual ? 'Download' : 'Open')
    open.setAttribute('aria-label', open.textContent + ' ' + item.id)
    open.onclick = () => {
      if (!manual) return preview(item)
      const link = el('a')
      link.href = item.path
      link.download = item.path.split('/').at(-1)
      link.click()
    }
    const button = el('button', 'Copy URL')
    button.setAttribute('aria-label', 'Copy URL for ' + item.id)
    button.onclick = () => copy(item, button)
    const run = el('button', 'Run')
    run.ariaLabel = 'Run ' + item.id
    run.className = 'run-case'
    run.onclick = () => configure([item])
    actions.append(open, button)
    if (!manual) actions.append(run)
    for (const cell of [...row.cells].slice(1))
      cell.dataset.label = table.tHead.rows[0].cells[cell.cellIndex].textContent
    rows.set(item.id, { item, row })
  }
}
function filter() {
  let count = 0
  // Keep decoder labels together so "WASM video" does not match every mpeg2video ID.
  const query = $('#query').value.toLowerCase().replace(/\s+/g, ' ')
  const search = query.match(/wasm (?:audio|video)\b|\S+/g) ?? []
  const group = $('#group').value,
    video = $('#video').value,
    audio = $('#audio').value,
    format = $('#format').value,
    status = $('#status').value
  for (const { row, item, reason } of rows.values()) {
    const haystack = [
      item.id,
      item.group,
      item.container,
      item.video,
      item.audio,
      label(item.video),
      label(item.audio),
      reason,
    ]
      .join(' ')
      .toLowerCase()
    row.hidden = Boolean(
      (matrixView && !runScope.has(item.id)) ||
      !inCategory(item) ||
      (group && item.group !== group) ||
      (format && item.container !== format) ||
      (video && item.video !== video) ||
      (audio && item.audio !== audio) ||
      (status && row.dataset.status !== status) ||
      !search.every((term) => haystack.includes(term)),
    )
    if (!row.hidden) count++
  }
  for (const tab of $('#quick').children) tab.ariaPressed = String(tab.dataset.set === category)
  $('#configure').disabled = Boolean(activeRun) || !count
  $('#matches').textContent = count + ' of ' + (matrixView ? runScope.size : rows.size) + ' cases'
  $('#empty').hidden = count > 0
}
function summarize(report) {
  const runs = report?.results ?? []
  const counts = {}
  matrixView =
    report?.mode !== 'interactive' && serverSource.startsWith('matrix-') && Boolean(data?.matrix)
  runScope = matrixView ? new Set(data.matrix) : report?.selection && new Set(report.selection)
  const videoCodecs = new Set()
  const audioCodecs = new Set()
  // Show the worst outcome across repeats. Never hide a flaky case behind its last success.
  const outcomes = new Map()
  const priority = { pass: 0, manual: 0, control: 0, partial: 1, unsupported: 2, fail: 3 }
  for (const run of runs) {
    const last = outcomes.get(run.id)
    if (!last || priority[run.status] >= priority[last.status]) outcomes.set(run.id, run)
  }
  for (const entry of rows.values()) {
    const { item, row } = entry
    const result = outcomes.get(item.id)
    const status = result?.status ?? (item.expect === 'manual' ? 'manual' : 'pending')
    if (!runScope || runScope.has(item.id)) counts[status] = (counts[status] ?? 0) + 1
    // Count only primary tracks of verified finite files. Additional tracks,
    // declared stream defaults and unsuccessful repeats do not establish support.
    if (status === 'pass' && item.streams) {
      if (item.video !== 'none') videoCodecs.add(item.video)
      if (item.audio !== 'none') audioCodecs.add(item.audio)
    }
    row.dataset.status = status
    entry.reason =
      result?.reason ?? (status === 'manual' ? 'Player integration pending' : 'No run yet')
    if (result?.decoder) entry.reason += ' · ' + result.decoder
    row.cells[3].title = entry.reason
    row.cells[3].dataset.value = row.cells[3].textContent = labels[status]
    if (result?.decoder) row.cells[3].append(el('small', result.decoder))
    for (const [index, key] of [
      [4, 'readyMs'],
      [5, 'seekMs'],
      [6, 'drops'],
    ]) {
      const value = result?.[key]
      row.cells[index].dataset.value = value ?? ''
      row.cells[index].textContent = index === 6 ? (value ?? '—') : ms(value)
    }
  }
  const p95 = (key) => {
    const values = runs
      .filter((r) => r.status === 'pass' && r[key] != null)
      .map((r) => r[key])
      .sort((a, b) => a - b)
    return ms(values[Math.ceil(values.length * 0.95) - 1])
  }
  $('#coverage').hidden = videoCodecs.size === 0 && audioCodecs.size === 0
  $('#coverage').textContent =
    'Passing files cover ' +
    videoCodecs.size +
    ' video codecs and ' +
    audioCodecs.size +
    ' audio codecs.'
  $('#summary').replaceChildren()
  for (const [name, value] of [
    [runScope ? 'Selected tests' : 'Test cases', runScope?.size ?? rows.size],
    ['Playback passed', counts.pass ?? 0],
    ['Ready · p95', p95('readyMs')],
    ['Seek · p95', p95('seekMs')],
  ]) {
    const metric = el('div')
    metric.append(el('dt', name), el('dd', value))
    $('#summary').append(metric)
  }
  $('#bar').replaceChildren()
  $('#counts').replaceChildren()
  for (const [status, name] of Object.entries(labels)) {
    const count = counts[status] ?? 0
    if (!count) continue
    const block = el('span')
    block.dataset.status = status
    block.style.flex = count
    $('#bar').append(block)
    const button = el('button')
    button.dataset.status = status
    button.append(name, el('b', count))
    button.onclick = () => {
      $('#status').value = status
      filter()
    }
    $('#counts').append(button)
  }
  $('#download').hidden = !report || Boolean(activeRun)
  $('#environment').textContent =
    report?.mode === 'interactive'
      ? [
          'This browser',
          report.software ? 'WASM files' : 'Automatic',
          report.results.length + ' / ' + report.total + ' checks',
          report.build,
        ].join('   ·   ')
      : report
        ? [
            report.browser + ' ' + report.version.split('.')[0],
            matrixView ? 'WASM matrix' : report.jobs === 1 ? '1 worker' : report.jobs + ' workers',
            report.finished
              ? new Date(report.finished).toLocaleString()
              : runs.length + ' / ' + report.total + ' results',
            report.build,
          ].join('   ·   ')
        : matrixView
          ? 'No matrix report for this browser and build. Run with --codec-matrix or test the selection here.'
          : 'No full report for this browser and build. Refresh after starting a full run.'
  const active = table.querySelector('[aria-sort]')
  if (active) sort(active.querySelector('button'), active.getAttribute('aria-sort'))
  filter()
}
// A CLI run publishes a partial report after every check. Follow it while
// visible, without polling finished reports or overwriting interactive runs.
let followTimer
let following = false
let lastChange = 0
let lastProgress
document.addEventListener('visibilitychange', () => {
  if (document.hidden) clearTimeout(followTimer)
  else if (following) void refresh(true)
})
async function refresh(automatic = false) {
  clearTimeout(followTimer)
  const current = ++revision
  try {
    const url =
      serverSource === 'chrome'
        ? '/report.json'
        : '/report.json?source=' + encodeURIComponent(serverSource)
    $('#download').href = url
    const response = await fetch(url)
    if (!response.ok) throw Error()
    const report = await response.json()
    if (revision !== current) return
    const progress = report && [report.started, report.results.length, report.finished].join('/')
    if (!automatic || lastProgress !== progress) {
      summarize(report)
      lastProgress = progress
      lastChange = performance.now()
    }
    // A stopped process can leave its last partial report on disk.
    following = Boolean(report) && !report.finished && performance.now() - lastChange < 60000
    if (following && !document.hidden) followTimer = setTimeout(() => refresh(true), 3000)
  } catch {
    if (revision !== current) return
    following = false
    if (!automatic) summarize(null)
    $('#environment').textContent = 'Report unavailable. Check the lab server and refresh.'
  }
}
async function catalogue() {
  try {
    const response = await fetch('/api/cases')
    if (!response.ok) throw Error()
    return await response.json()
  } catch {
    $('#environment').textContent = 'Test library unavailable. Check the local media server.'
    $('#refresh').disabled = false
    $('#refresh').textContent = 'Retry'
    $('#refresh').onclick = () => location.reload()
    for (const node of document.querySelectorAll('.filters, .group-line, .scroll, .note'))
      node.hidden = true
  }
}
const data = await catalogue()
const { cases, key, build } = data ?? { cases: [] }
headers()
populate(cases)
$('.filters').oninput = filter
if (data) {
  reportSource.value = serverSource
  reportSource.disabled = $('#refresh').disabled = false
  const loadServerReport = () => {
    if (activeRun) return
    if (localReportURL) URL.revokeObjectURL(localReportURL)
    localReportURL = undefined
    if (category === 'run') category = ''
    $('#run-panel').hidden = true
    $('#download').hidden = true
    $('#environment').textContent = 'Loading report…'
    reportSource.value = serverSource
    $('#refresh').textContent = 'Refresh'
    void refresh()
  }
  $('#refresh').onclick = loadServerReport
  reportSource.onchange = () => {
    const changedScope =
      serverSource.startsWith('matrix-') !== reportSource.value.startsWith('matrix-')
    serverSource = reportSource.value
    if (changedScope) {
      clearFilters('')
      $('#software').value = serverSource.startsWith('matrix-') ? 'wasm' : 'auto'
    }
    loadServerReport()
  }
}
for (const button of $('#quick').children)
  button.onclick = () => {
    category = button.dataset.set
    $('#group').value = ''
    filter()
  }
$('#group').onchange = () => {
  category = ''
  filter()
}
$('#show-selection').onclick = () => {
  clearFilters('run')
  $('.scroll').scrollIntoView({ block: 'nearest' })
}
$('#reset').onclick = () => clearFilters('')
$('#clear').onclick = () => {
  clearFilters('')
  $('#query').focus()
}
function clearFilters(set) {
  category = set
  for (const control of document.querySelectorAll('.filters input,.filters select'))
    control.value = ''
  filter()
}
if (data) await refresh()

const settings = $('#settings')
let selection = []
function configure(items) {
  if (activeRun || !items.length) return
  selection = items
  $('#scope').textContent =
    items.length === 1 ? items[0].id : items.length + ' matching tests in table order'
  $('#software').disabled = !items.some((item) => item.protocol === 'file')
  $('#strict-label').hidden = items.length !== 1 || !items[0].cadenceFps
  $('#strict').checked = false
  settings.showModal()
}

$('#configure').onclick = () => configure(selected())
$('#cancel').onclick = () => settings.close()
$('#stop').onclick = () => activeRun?.abort()
settings.querySelector('form').onsubmit = (e) => {
  e.preventDefault()
  settings.close()
  void runTests(selection)
}

async function runTests(items) {
  if (activeRun) return
  revision++
  following = false
  clearTimeout(followTimer)
  activeRun = new AbortController()
  const { signal } = activeRun
  const repeat = Number($('#repeat').value)
  const software = !$('#software').disabled && $('#software').value === 'wasm'
  const cadence = $('#strict').checked
  const report = {
    key,
    build,
    mode: 'interactive',
    selection: items.map((item) => item.id),
    software,
    cadence,
    repeat,
    started: new Date().toISOString(),
    total: items.length * repeat,
    results: [],
  }
  const progress = $('#progress')
  progress.max = report.total
  progress.value = 0
  $('#show-selection').hidden = true
  $('#run-panel').hidden = $('#stop').hidden = false
  reportSource.value = 'interactive'
  reportSource.disabled = $('#refresh').disabled = true
  $('#run-title').textContent = 'Running tests'
  document.body.classList.add('testing')
  $('#status').value = ''
  $('#run-panel').scrollIntoView({ block: 'nearest' })
  if (localReportURL) URL.revokeObjectURL(localReportURL)
  summarize(report)
  try {
    for (let i = 1; i <= repeat; i++) {
      for (const item of items) {
        $('#run-note').textContent =
          report.results.length + 1 + ' of ' + report.total + ' · ' + item.id
        const result = await measure({ ...item, cadence }, $('#runner'), signal, software)
        if (signal.aborted) return
        report.results.push({ id: item.id, iteration: i, ...result })
        progress.value = report.results.length
        summarize(report)
      }
    }
  } finally {
    activeRun = undefined
    report.finished = new Date().toISOString()
    report.stopped = signal.aborted
    $('#run-title').textContent = signal.aborted ? 'Run stopped' : 'Run complete'
    $('#run-note').textContent =
      report.results.length +
      ' of ' +
      report.total +
      ' checks completed. Export JSON to keep these results.'
    $('#show-selection').hidden = report.results.length === 0
    $('#stop').hidden = true
    reportSource.disabled = $('#refresh').disabled = false
    $('#refresh').textContent = 'Load server report'
    document.body.classList.remove('testing')
    localReportURL = URL.createObjectURL(
      new Blob([JSON.stringify(report, null, 2)], { type: 'application/json' }),
    )
    $('#download').href = localReportURL
    summarize(report)
  }
}
