/* global current, token */
import { instrument, probe } from '/probe.mjs'
instrument()
// The player remembers its volume. Every run starts from the same one.
localStorage.removeItem('xvp-player')

const byId = (id) => document.getElementById(id)
const silent = () => {
  const { muted, volume } = byId('player')
  return muted || volume === 0
}
const bar = document.createElement('div')
bar.style.cssText =
  'position:fixed;inset:auto 0 0;z-index:10000;display:flex;align-items:center;gap:16px;padding:12px var(--gutter,5%);background:var(--bg,#0b0b0e);color:var(--text,#faf9fc);border-top:1px solid var(--border,#2a2a31);font:0.9375rem var(--font-ui,system-ui)'
const button = document.createElement('button')
button.className = 'primary'
button.disabled = true
button.textContent = 'Start checks'
function ready() {
  if (byId('state')?.textContent === 'error') {
    status.textContent = 'Sample startup failed. Reload to resume.'
  } else if (window.meter && byId('state')?.textContent === 'paused') {
    button.disabled = false
  } else requestAnimationFrame(ready)
}
requestAnimationFrame(ready)
const status = document.createElement('output')
status.textContent = current.total + ' checks · Silent output · Keep this tab visible'
bar.append(button, status)
document.body.append(bar)

let running = false
let failed = current.failed
let visibilityChanges = 0
document.addEventListener('visibilitychange', () => visibilityChanges++)
let reset = current.index !== 0
async function sampleReady(reopen) {
  if (reopen) {
    byId('url-dialog').close()
    // Reset the unscored sample the same way it opens on a fresh page.
    // probe() applies the forced decoder again for each measured file.
    byId('decode-mode').value = 'auto'
    byId('sample').click()
  }
  const deadline = performance.now() + 10000
  while (byId('state').textContent !== 'paused' || byId('name').textContent !== 'Night Signal') {
    if (performance.now() > deadline) throw Error('Sample startup failed. Reload to resume.')
    await new Promise(requestAnimationFrame)
  }
}

button.onclick = async () => {
  if (running) {
    running = false
    button.disabled = true
    button.textContent = 'Stopping…'
    return
  }
  running = true
  button.textContent = 'Stop after case'
  try {
    // Unlock the shared file graph on a real gesture. The persistent player
    // also exercises teardown, cancellation and reset between unrelated files.
    await window.meter.context.resume()
    if (byId('stats').getAttribute('aria-expanded') !== 'true') byId('stats').click()
    while (current.item && running) {
      if (document.hidden) throw Error('Tab hidden. Return here and resume.')
      // A muted player makes silence indistinguishable from decoder failure.
      // Keep the experiment's zero-gain sink and the user's controls separate.
      if (silent()) throw Error('Player muted. Reload to resume with silent lab output.')
      const { item, index, total, software } = current
      status.textContent =
        index + 1 + ' / ' + total + ' · ' + item.id + ' · ' + failed + ' failed · Silent output'
      await sampleReady(reset)
      reset = true
      if (document.hidden) throw Error('Tab hidden. Return here and resume.')
      const previous = visibilityChanges
      const result = await probe({ ...item, software })
      // The app pauses itself in the background. Even if the tab is visible
      // again now, the probe may have toggled playback in the wrong direction.
      if (previous !== visibilityChanges || document.hidden)
        throw Error('Tab visibility changed. Resume to repeat this case.')
      if (silent()) throw Error('Player muted. Reload to resume with silent lab output.')
      if (!running && index + 1 < total) await sampleReady(true)
      const response = await fetch('/installed', {
        method: 'POST',
        headers: { 'X-XVP-Run': token, 'Content-Type': 'application/json' },
        body: JSON.stringify({ index, result }),
        signal: AbortSignal.timeout(5000),
      })
      if (!response.ok) throw Error('Report failed. Reload to resume.')
      if (result.status !== 'pass' && result.status !== 'control') failed++
      current = await response.json()
    }
    if (!current.item) {
      button.hidden = true
      location.replace('/installed')
    } else {
      status.textContent =
        current.index + ' / ' + current.total + ' completed · ' + failed + ' failed'
    }
  } catch (error) {
    status.textContent = error.message
  } finally {
    running = false
    button.disabled = false
    button.textContent = 'Resume'
  }
}
