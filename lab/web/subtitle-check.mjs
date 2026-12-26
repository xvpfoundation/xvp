// Run the built demo unchanged in a fresh same-origin frame for each manifest.
import { randomUUID } from 'node:crypto'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { serveCaptions } from '../../packages/xvp-web/tests/cea-media.mjs'
import { serve } from '../shared/server.mjs'

async function check(id) {
  const embedded = id === 'ts' || id === 'fmp4'
  const protocol = embedded ? 'hls' : id
  const frame = document.createElement('iframe')
  frame.src = '/player?case=subtitles-' + id
  frame.title = id + ' subtitle check'
  document.body.append(frame)
  const deadline = performance.now() + 30000
  const player = () => frame.contentDocument?.querySelector('xvp-player')
  // The player keeps its picture and subtitles in a shadow root.
  const get = (selector) =>
    frame.contentDocument?.querySelector(selector) ?? player()?.shadowRoot?.querySelector(selector)
  const trackName = (option) => option?.text.split(' · ')[0]
  const label = () => trackName(get('#text-track')?.selectedOptions[0])
  const caption = () => get('[data-xvp-captions]')?.textContent.replace(/\s+/g, ' ').trim()
  async function wait(step, ready, stableMs = 0) {
    let since
    while (performance.now() < deadline) {
      if (get('#state')?.textContent === 'error') throw Error(get('#audio-warning').textContent)
      if (get('#track-error')?.textContent) throw Error(get('#track-error').textContent)
      if (ready()) {
        since ??= performance.now()
        if (performance.now() - since >= stableMs) return
      } else since = undefined
      await new Promise((resolve) => setTimeout(resolve, 50))
    }
    throw Error(
      step + ' timed out at ' + get('video')?.currentTime + 's, ' + label() + ', ' + caption(),
    )
  }
  try {
    await wait(
      'Open',
      () =>
        get('#demuxer')?.textContent === protocol.toUpperCase() + ' · Rust' &&
        get('#state')?.textContent === 'paused' &&
        player().duration > 0 &&
        (embedded || label() === 'English'),
    )
    const video = get('video')
    const dispatch = (control, event) => control.dispatchEvent(new Event(event, { bubbles: true }))
    player().muted = true
    const seek = (seconds) => {
      player().currentTime = seconds
    }
    const select = (name) => {
      const tracks = get('#text-track')
      tracks.selectedIndex = Array.from(tracks.options, trackName).indexOf(name)
      if (tracks.selectedIndex < 0) throw Error('Missing track ' + name)
      dispatch(tracks, 'change')
    }
    // The place that the player goes to is not evidence that the video reached the cue.
    const expect = (seconds, name, text) =>
      wait(
        name + ' at ' + seconds + 's',
        () =>
          video.isConnected &&
          video.muted &&
          video.paused &&
          !video.seeking &&
          video.readyState >= 2 &&
          Math.abs(video.currentTime - seconds) < 0.15 &&
          get('#state').textContent === 'paused' &&
          label() === name &&
          caption() === text &&
          (!text || get('[data-xvp-captions] span')?.getBoundingClientRect().height > 0),
        // A seek can temporarily clear the overlay before a stale cue returns.
        text ? 0 : 150,
      )
    if (embedded) {
      await wait(
        'Discover CC1 and SERVICE1',
        () =>
          Array.from(get('#text-track').options, trackName).join(',') === 'Off,English,French' &&
          label() === 'Off',
      )
      let previous
      for (const [seconds, name, text] of [
        [0.8, 'Off', ''],
        [0.8, 'English', 'Hello'],
        [2.2, 'English', 'Hello'],
        [2.2, 'French', 'Bonjour'],
        [3.2, 'French', ''],
        [3.2, 'English', ''],
        [3.8, 'English', 'Roll'],
        [4.5, 'English', ''], // Discontinuity at 4s without an explicit erase.
        [0.3, 'English', ''],
        [1, 'English', 'Hello'],
        [1, 'French', 'Bonjour'],
        [1, 'Off', ''],
      ]) {
        if (label() !== name) select(name)
        if (previous !== seconds) seek(seconds)
        await expect(seconds, name, text)
        previous = seconds
      }
      if (get('#retries').textContent !== '0') throw Error('Unexpected HLS retries')
      return 'pass'
    }
    const opening = 'Mum whistled three notes to call me home.'
    seek(2)
    await expect(2, 'English', opening)
    select('العربية')
    await expect(2, 'العربية', 'كانت أمي تصفّر بثلاث نغمات لتدعوني إلى البيت.')
    if (protocol === 'hls') {
      seek(36)
      await expect(36, 'العربية', 'كان هناك من يعرف النغمة الثالثة.')
      select('English')
      await expect(36, 'English', 'Someone out there knew the third.')
      seek(2)
      await expect(2, 'English', opening)
    }
    select('Off')
    await expect(2, 'Off', '')
    return 'pass'
  } catch (error) {
    return 'fail: ' + String(error.message).slice(0, 200)
  } finally {
    frame.remove()
  }
}

async function run(token) {
  const summary = document.querySelector('pre')
  const results = {}
  for (const id of ['hls', 'dash', 'ts', 'fmp4']) {
    summary.textContent += '\nChecking ' + id.toUpperCase() + '… '
    results[id] = await check(id)
    summary.textContent += results[id]
  }
  const response = await fetch('/installed', {
    method: 'POST',
    headers: { 'x-xvp-run': token },
    body: JSON.stringify(results),
    signal: AbortSignal.timeout(5000),
  }).catch(() => undefined)
  summary.textContent += response?.ok ? '\nComplete' : '\nCould not report results.'
}

const token = randomUUID()
const page = `<!doctype html><html lang="en"><meta charset="utf-8">
<title>XVP subtitle check</title><link rel="icon" href="data:,">
<style>body{background:#101820;color:white}iframe{border:0;width:100%;height:75vh}</style>
<pre>XVP · Keep this page visible</pre>
<script type="module">${check}\n(${run})(${JSON.stringify(token)})</script></html>`

async function installed(req, res) {
  if (req.method === 'GET')
    return res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' }).end(page)
  if (req.method !== 'POST') return res.writeHead(405).end()
  if (req.headers['x-xvp-run'] !== token) return res.writeHead(403).end()
  try {
    let payload = ''
    req.setEncoding('utf8')
    for await (const chunk of req) {
      payload += chunk
      if (payload.length > 1024) return res.writeHead(413).end()
    }
    const { hls, dash, ts, fmp4 } = JSON.parse(payload)
    const outcomes = [hls, dash, ts, fmp4]
    if (
      !outcomes.every(
        (value) => typeof value === 'string' && /^(pass|fail: .{1,200})$/s.test(value),
      )
    )
      return res.writeHead(400).end()
    const status = outcomes.every((value) => value === 'pass') ? 'pass' : 'fail'
    console.log(
      JSON.stringify({
        build: lab.build,
        agent: req.headers['user-agent'],
        status,
        hls,
        dash,
        ts,
        fmp4,
      }),
    )
    if (status !== 'pass') process.exitCode = 1
    res.once('finish', closeLab)
    res.writeHead(204).end()
  } catch {
    res.writeHead(400).end()
  }
}

function closeLab() {
  clearTimeout(timer)
  lab.server.close()
  lab.server.closeAllConnections()
}
// The fixture routes retain their media in memory after generation.
const captionRoutes = new Map()
const scratch = mkdtempSync(join(tmpdir(), 'xvp-subtitles-'))
try {
  serveCaptions(captionRoutes, scratch)
} finally {
  rmSync(scratch, { recursive: true, force: true })
}
const lab = await serve(0, { installed, captionRoutes })
const timer = setTimeout(() => {
  console.error('Subtitle check timed out for build', lab.build)
  process.exitCode = 1
  closeLab()
}, 180000)
console.log('Open', lab.base + '/installed', 'and keep the tab visible.')
